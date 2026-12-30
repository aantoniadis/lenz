//! dbt files in an open folder: Go to Definition, Peek, usages, documentation and completion of what a model's
//! `ref`, `source` and macro calls name, answered from the project's files ([`crate::dbt`]) for every dbt version,
//! without running dbt. A file is dbt's when a folder above it, inside the opened one, holds `dbt_project.yml`.
use super::*;
use crate::dbt::{self, Cache, Mention, Syntax, Wanted};
use std::collections::HashMap;

#[path = "dbt/run.rs"]
pub(super) mod run;

/// Text read around the caret: a name's whole tag is inside it, but for a tag of thousands of characters.
const WINDOW: usize = 4096;
const PROVIDER: &str = "the dbt project's files";
const PLACE_CARET: &str = "place the caret on a ref(), a source() or a macro's name";

/// The names a completion offers.
#[derive(Debug)]
pub struct Names(Vec<dbt::Item>);

#[derive(Debug)]
pub enum Reply {
    /// The name leads nowhere: why.
    Nothing(String),
    Documentation(Option<String>),
    Names(Names),
    /// What dbt was asked for behind the editor is there.
    Done(Box<Result<(run::Order, run::Done), String>>),
}

/// A completion waiting for its names.
pub(super) struct Wait { request: u64, tab: TabId, source: SemanticSource, caret: usize, word: usize, trigger: CompletionTrigger }

#[derive(Default)]
pub(super) struct Work {
    cache: Arc<std::sync::Mutex<Cache>>,
    seq: Arc<AtomicU64>,
    waiting: Option<Wait>,
    pub(super) runs: run::Runs,
}

/// The file in one tab, as dbt work reads it.
struct File { root: PathBuf, within: PathBuf, syntax: Syntax, snapshot: Arc<crate::text::TextSnapshot> }

/// The project read by a worker: its folders, and the open files' text.
struct Reading { root: PathBuf, within: PathBuf, drafts: Vec<Arc<crate::text::TextSnapshot>>, cache: Arc<std::sync::Mutex<Cache>> }

impl Reading {
    fn project(&self, current: &dyn Fn() -> bool) -> Option<dbt::Project> {
        let mut open = HashMap::new();
        for draft in self.drafts.iter().filter(|d| !d.is_large()) {
            if !current() { return None; }
            open.insert(draft.source().to_owned(), draft.copy_range(0..draft.len_bytes())?);
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        dbt::Project::read(&self.root, &self.within, &open, &mut cache, current)
    }
}

/// `text` about `at` in `snapshot`, and where it starts there.
fn window(snapshot: &crate::text::TextSnapshot, at: usize) -> Option<(String, usize)> {
    let from = snapshot.floor_char_boundary(at.saturating_sub(WINDOW));
    let to = snapshot.floor_char_boundary(at.saturating_add(WINDOW).min(snapshot.len_bytes()));
    Some((snapshot.copy_range(from..to)?, from))
}

fn mention(file: &File, at: usize) -> Option<(Mention, std::ops::Range<usize>)> {
    let (text, base) = window(&file.snapshot, at)?;
    dbt::mention_at(&text, at.checked_sub(base)?, file.syntax).map(|(m, r)| (m, base + r.start..base + r.end))
}

/// The name of a `ref` or `source` at `at` in line `text`, which is a link although it is in a string.
pub(super) fn linked(text: &str, at: usize, language: Option<Language>) -> Option<std::ops::Range<usize>> {
    dbt::mention_at(text, at, syntax(language)?).map(|(_, name)| name).filter(|name| name.contains(&at))
}

fn syntax(language: Option<Language>) -> Option<Syntax> {
    match language { Some(Language::Sql) => Some(Syntax::Sql), Some(Language::Yaml) => Some(Syntax::Yaml), _ => None }
}

impl State {
    /// The dbt project holding `path`: the nearest folder with a `dbt_project.yml`, or the one that installed it as a package.
    fn dbt_root(&self, path: &Path) -> Option<PathBuf> {
        let project = self.project.as_ref().filter(|_| self.host.is_none())?;
        let relative = project.relative(path)?;
        let mut found = None;
        let mut folder = relative.as_ref();
        let mut packaged = false;
        while !folder.is_empty() {
            let (above, name) = folder.rsplit_once('/').unwrap_or(("", folder));
            // The first step up only leaves the file's own name.
            packaged |= folder.len() < relative.len() && name == "dbt_packages";
            folder = above;
            let file = if folder.is_empty() { dbt::PROJECT_FILE.to_owned() } else { format!("{folder}/{}", dbt::PROJECT_FILE) };
            if (found.is_none() || packaged) && project.has_file(&file) { found = Some(folder); }
        }
        found.map(|folder| if folder.is_empty() { project.root().to_owned() } else { project.root().join(folder) })
    }

    fn dbt_file(&self, tab: TabId) -> Option<File> {
        let view = self.view(tab).filter(|v| v.tab().read_only_side().is_none())?;
        let snapshot = view.snapshot();
        let syntax = syntax(snapshot.language()).filter(|_| !snapshot.is_large())?;
        Some(File { root: self.dbt_root(snapshot.source())?, within: self.project.as_ref()?.root().to_owned(), syntax, snapshot: snapshot.clone() })
    }

    /// Whether Lenz answers about the name at the caret itself: anywhere in a dbt project's SQL, which has no language
    /// server; in YAML, whose server answers the rest, on a `ref` or `source`.
    pub(super) fn dbt_answers(&self) -> bool {
        let Some((file, at)) = self.active.and_then(|tab| self.dbt_file(tab)).zip(self.selection()) else { return false };
        file.syntax == Syntax::Sql || mention(&file, at.range().start).is_some()
    }

    /// Whether the caret is where Lenz suggests dbt's names.
    pub(super) fn dbt_completes(&self) -> bool {
        let Some((file, at)) = self.active.and_then(|tab| self.dbt_file(tab)).zip(self.selection()) else { return false };
        window(&file.snapshot, at.head).is_some_and(|(text, base)| dbt::completing(&text, at.head - base, file.syntax).is_some())
    }
}

impl Session {
    fn dbt_reading(&self, file: &File) -> Reading { self.dbt_reading_of(&file.root, &file.within) }

    fn dbt_reading_of(&self, root: &Path, within: &Path) -> Reading {
        let drafts = self.state.sources.buffers.iter().filter(|(id, e)| !self.state.saved_buffer(**id) && e.pinned()).filter_map(|(_, e)| e.snapshot.clone())
            .filter(|s| s.source().starts_with(root)).collect();
        Reading { root: root.to_owned(), within: within.to_owned(), drafts, cache: self.dbt.cache.clone() }
    }

    /// The files below `root` that a tab holds, which count as it holds them.
    fn dbt_shown(&self, root: &Path) -> Vec<Arc<crate::text::TextSnapshot>> {
        self.state.sources.buffers.values().filter_map(|e| e.snapshot.as_ref())
            .filter(|s| s.source().starts_with(root) && Self::target_source(&self.state, s.source()).is_some_and(|t| Arc::ptr_eq(t, s))).cloned().collect()
    }

    /// `ask` about `offset` in a dbt file; `None`: not one, or a question its language server answers.
    pub(super) fn dbt_ask(&mut self, tab: TabId, offset: usize, ask: Ask) -> Option<Effect> {
        if !matches!(ask, Ask::Definition | Ask::Peek | Ask::Usages) { return None; }
        let file = self.state.dbt_file(tab)?;
        let Some((mention, _)) = mention(&file, offset) else {
            if file.syntax == Syntax::Yaml { return None; }
            self.state.messages.push(format!("{}: {PLACE_CARET}", ask.label()));
            return Some(Effect { repaint: true, ..Effect::default() });
        };
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.semantic_wait.remove(&semantics::Lane::Foreground);
        self.forget_semantic_messages();
        let project = self.state.project.as_ref().map_or(0, |p| p.generation());
        self.state.asking = Some(Asking { request, ask, at: Some((file.snapshot.source().to_owned(), offset, file.snapshot.key().version)), source: Some(SemanticSource::new(&file.snapshot)),
            project, remaining: 1, since: self.state.semantics.now(), retrieving: None, root: None, local: true });
        let reading = self.dbt_reading(&file);
        // A target open in a tab is read as the tab holds it, else from disk.
        let shown = self.dbt_shown(&file.root);
        let versions = self.versions.clone();
        let fence = crate::analysis::ResultFence { slot: crate::analysis::ResultSlot::Index, project, request, stage: crate::analysis::ResultStage::Targets, result_set: None, node: None, source: None };
        let source = file.snapshot.source().to_owned();
        let submitted = self.analysis.request_result(fence.clone(), Priority::Visible, || move |lease| {
            let current = || lease.wanted();
            let nothing = |why: String| { lease.send(Completion::Dbt { request, reply: Reply::Nothing(why) }); };
            let Some(project) = reading.project(&current) else {
                if current() { nothing("this folder's dbt_project.yml cannot be read".into()); }
                return;
            };
            let targets = if ask == Ask::Usages { project.usages(&mention, &source, &current) } else { Some(project.definition(&mention, &source).into_iter().collect()) };
            let Some(targets) = targets else { return };
            if targets.is_empty() { nothing(missing(&mention, ask, &project)); return; }
            let paths: std::collections::HashSet<&Path> = targets.iter().map(|t| t.path.as_path()).collect();
            let open: HashMap<PathBuf, Arc<Document>> = shown.iter().filter(|s| paths.contains(s.source()))
                .filter_map(|s| Some((s.source().to_owned(), Arc::new(s.materialize_while(current)?)))).collect();
            let read = |path: &Path| {
                if !lease.wanted() { return Err("request was cancelled".into()); }
                match read(path) {
                    Ok((stamp, bytes)) => Ok((stamp, Arc::new(decode_read(path.to_owned(), versions.fetch_add(1, Ordering::Relaxed) + 1, &bytes)))),
                    Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                    Err(ReadError::Failed(e)) => Err(e),
                }
            };
            let locations = targets.iter().map(|t| serde_json::json!({ "uri": semantics::lsp::file_uri(&t.path),
                "range": { "start": { "line": t.place.line, "character": t.place.start }, "end": { "line": t.place.line, "character": t.place.end } } })).collect();
            let limit = if ask == Ask::Usages { semantics::USAGE_LIMIT } else { semantics::TARGET_LIMIT };
            let mut targets = semantics::targets_while(&serde_json::Value::Array(locations), limit, semantics::lsp::Encoding::Utf8, PROVIDER, 0, &open, &read, &current);
            targets.limited |= ask == Ask::Usages && project.limited;
            semantics::capture_target_digests(targets.found.iter_mut());
            lease.send(Completion::Targets { request, session: 0, provider: PROVIDER, origin: "dbt project".into(), indexing: false, targets });
        });
        if submitted.is_err() { return Some(self.result_failed(&fence, "analysis capacity is full".into())); }
        Some(Effect { repaint: true, ..Effect::default() })
    }

    /// Documentation of the name at `at` in a dbt file; `None`: its language server's to answer.
    pub(super) fn dbt_document(&mut self, tab: TabId, at: usize, trigger: DocTrigger) -> Option<Effect> {
        let file = self.state.dbt_file(tab)?;
        let Some((mention, name)) = mention(&file, at) else {
            if file.syntax == Syntax::Yaml { return None; }
            if trigger != DocTrigger::Caret { return Some(Effect::default()); }
            self.state.messages.push(format!("Quick documentation: {PLACE_CARET}"));
            return Some(Effect { repaint: true, ..Effect::default() });
        };
        if self.state.documentation().is_some_and(|d| d.tab == tab && d.at == name) { return Some(Effect::default()); }
        self.cancel_documentation();
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.doc_latest.store(request, Ordering::Release);
        self.semantic_wait.remove(&semantics::Lane::Hover);
        self.pending_doc = Some(DocumentationRequest { request, tab, source: SemanticSource::new(&file.snapshot), at: name, trigger, title: DOCUMENTATION });
        let (reading, latest, tx, source) = (self.dbt_reading(&file), self.doc_latest.clone(), self.tx.clone(), file.snapshot.source().to_owned());
        self.jobs.submit(Priority::Visible, move || {
            let current = || latest.load(Ordering::Acquire) == request;
            let text = reading.project(&current).and_then(|p| p.documentation(&mention, &source));
            if current() { let _ = tx.send_blocking(Completion::Dbt { request, reply: Reply::Documentation(text) }); }
        });
        Some(Effect::default())
    }

    /// Completion inside a dbt file's Jinja, or a `ref` or `source` in its YAML; `None` elsewhere.
    pub(super) fn dbt_completion(&mut self, trigger: CompletionTrigger) -> Option<Effect> {
        let tab = self.state.active?;
        let file = self.state.dbt_file(tab)?;
        let caret = self.state.selection().filter(|s| s.anchor == s.head)?.head;
        let (text, base) = window(&file.snapshot, caret)?;
        let (word, wanted) = dbt::completing(&text, caret - base, file.syntax)?;
        if self.text_action_disabled(CommandId::Completion).is_some() { return Some(Effect::default()); }
        self.cancel_completion();
        let open = self.state.completion.take().is_some();
        // Typing offers a function's name once it is begun, a string's from its quote on.
        if wanted == Wanted::Nothing || (trigger == CompletionTrigger::Typing && wanted == Wanted::Macros(None) && base + word == caret) {
            if trigger == CompletionTrigger::Manual { self.state.messages.push("Code completion: dbt suggests names in ref(), source() and macro calls".into()); }
            return Some(Effect { repaint: open || trigger == CompletionTrigger::Manual, ..Effect::default() });
        }
        let request = self.dbt.seq.fetch_add(1, Ordering::Relaxed) + 1;
        self.dbt.waiting = Some(Wait { request, tab, source: SemanticSource::new(&file.snapshot), caret, word: base + word, trigger });
        let (reading, latest, tx, source) = (self.dbt_reading(&file), self.dbt.seq.clone(), self.tx.clone(), file.snapshot.source().to_owned());
        self.jobs.submit(Priority::Visible, move || {
            let current = || latest.load(Ordering::Relaxed) == request;
            let names = reading.project(&current).map(|p| p.suggestions(&wanted, &source)).unwrap_or_default();
            if current() { let _ = tx.send_blocking(Completion::Dbt { request, reply: Reply::Names(Names(names)) }); }
        });
        Some(Effect { repaint: open, ..Effect::default() })
    }

    /// Stop waiting for names (a late answer is then dropped).
    pub(super) fn cancel_dbt_completion(&mut self) {
        if self.dbt.waiting.take().is_some() { self.dbt.seq.fetch_add(1, Ordering::Relaxed); }
    }

    pub(super) fn dbt_reply(&mut self, request: u64, reply: Reply) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match reply {
            Reply::Done(done) => self.dbt_done(request, *done),
            Reply::Nothing(why) => {
                let Some(asking) = self.state.asking.as_ref().filter(|a| a.request == request) else { return Effect::default() };
                self.state.messages.push(format!("{}: {why}", asking.ask.label()));
                self.answered(request)
            }
            Reply::Documentation(text) => {
                let Some(pending) = self.pending_doc.as_ref().filter(|p| p.request == request) else { return Effect::default() };
                let (tab, trigger) = (pending.tab, pending.trigger);
                let snapshot = self.state.view(tab).map(|v| v.snapshot().clone()).filter(|s| pending.source.matches(s));
                match (snapshot, text) {
                    (Some(snapshot), Some(text)) => self.render_documentation(snapshot, None, request, text),
                    (snapshot, _) => {
                        self.cancel_documentation();
                        if trigger != DocTrigger::Caret || snapshot.is_none() { return Effect::default(); }
                        self.state.messages.push("Quick documentation: this dbt project's files do not have that name".into());
                        repaint
                    }
                }
            }
            Reply::Names(Names(names)) => {
                let Some(wait) = self.dbt.waiting.take_if(|w| w.request == request) else { return Effect::default() };
                let Some(snapshot) = self.state.view(wait.tab).map(|v| v.snapshot().clone()).filter(|s| wait.source.matches(s)) else { return Effect::default() };
                let here = self.state.active == Some(wait.tab) && self.state.selection().is_some_and(|s| s.anchor == wait.caret && s.head == wait.caret);
                if !here { return Effect::default(); }
                let items = names.into_iter().map(|n| {
                    let mut item = Suggestion::local(n.name.clone(), Some(n.detail), &n.name, wait.word..wait.caret, &n.name, false);
                    item.documentation = n.documentation;
                    item
                }).collect();
                self.state.completion = Suggestions::local(wait.tab, wait.trigger, &snapshot, (wait.word, wait.caret), items);
                self.describe_selected();
                if self.state.completion.is_some() { return repaint; }
                if wait.trigger != CompletionTrigger::Manual { return Effect::default(); }
                self.state.messages.push("Code completion: no name in this dbt project matches".into());
                repaint
            }
        }
    }
}

/// Why `mention` has no answer.
fn missing(mention: &Mention, ask: Ask, project: &dbt::Project) -> String {
    let name = mention.label();
    let limit = if project.limited { " (not every file was read: the project has too many)" } else { "" };
    if ask == Ask::Usages { return format!("nothing in this dbt project names {name}{limit}"); }
    match mention {
        Mention::Ref { .. } => format!("no model, seed or snapshot named {name} in this dbt project{limit}"),
        Mention::Source { .. } => format!("no source {name} in this dbt project's YAML{limit}"),
        Mention::Macro { .. } => format!("no macro {name} in this project or its installed packages (run dbt deps if a package is missing; dbt's own are not files here){limit}"),
    }
}
