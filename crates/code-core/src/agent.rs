//! What an agent's read-only tools see of the project: a [`Workspace`] captured on the UI thread (the folder, its
//! files, the declaration index, the open documents' text and their latest problems), answering on a worker.
//! Nothing here writes; every path stays inside the project folder.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

use lenz_agent::result::{Lines, Snapshot};
use lenz_agent::tools::{self, Answer, Backend, BlameLine, Cancel, Commit, Diagnostic, Location, Place, Request};
use lenz_content::highlight;

use crate::index::Indexed;
use crate::semantics::Question;
use crate::text::TextSnapshot;

pub mod chat;
pub mod context;
mod evidence;
pub mod lineage;
mod markers;
pub mod recording;
pub(crate) mod cases;
pub mod sketch;
mod sites;
pub mod wait;

/// Locations an answer collects before it stops looking (rendering shows fewer).
const MAX_LOCATIONS: usize = 200;
/// Files a search reads between checks for cancellation.
const SEARCH_CHUNK: usize = 64;
/// The largest file read from disk for an agent.
const MAX_FILE_BYTES: u64 = 8 << 20;
/// Commits `log` lists.
const LOG_COMMITS: usize = 20;

/// How long an agent waits for a language server's answer.
pub const ANSWER_WAIT: Duration = Duration::from_secs(30);

pub(crate) fn late() -> String { "The language server did not answer in time; use search and read instead".into() }

/// A question for a language server, as the session asks it.
#[derive(Clone, Debug)]
pub enum AgentQuestion {
    /// About line `line` (0-based) of `path`, at a column given in bytes and in UTF-16 units.
    At { path: PathBuf, language: highlight::Language, line: u32, columns: (u32, u32), question: Question },
    /// About an item server session `session` gave (its callers, callees, supertypes or subtypes).
    Item { session: u64, item: Value, question: Question },
}

/// The server's answer, and which server session gave it.
#[derive(Clone, Debug)]
pub struct AgentReply {
    pub value: Value,
    pub session: u64,
}

/// A question on its way to the session, with where its answer goes.
pub struct AgentAsk {
    pub question: AgentQuestion,
    pub reply: mpsc::Sender<Result<AgentReply, String>>,
}

pub(crate) struct Pending {
    pub request: u64,
    pub since: Instant,
    pub reply: mpsc::Sender<Result<AgentReply, String>>,
}

/// The session's agent questions: at most one asked, the rest waiting their turn.
#[derive(Default)]
pub(crate) struct Asks {
    pub queue: std::collections::VecDeque<AgentAsk>,
    pub current: Option<Pending>,
    pub next: u64,
}

/// Language-server questions, answered on the UI thread: see [`Bridge`].
pub trait Semantic: Send + Sync {
    fn ask(&self, question: AgentQuestion, cancel: &Cancel) -> Result<AgentReply, String>;
}

/// Asks the session's language servers from a worker: each question goes through the session's completion channel
/// and the worker waits for its answer, giving up when cancelled or after [`ANSWER_WAIT`].
pub struct Bridge {
    tx: async_channel::Sender<crate::session::Completion>,
}

impl Bridge {
    pub(crate) fn new(tx: async_channel::Sender<crate::session::Completion>) -> Self { Self { tx } }
}

impl Semantic for Bridge {
    fn ask(&self, question: AgentQuestion, cancel: &Cancel) -> Result<AgentReply, String> {
        let (reply, answer) = mpsc::channel();
        self.tx.send_blocking(crate::session::Completion::AgentAsk(AgentAsk { question, reply })).map_err(|_| "Lenz is closing".to_string())?;
        let deadline = Instant::now() + ANSWER_WAIT;
        loop {
            if cancel.is_cancelled() { return Err(cancelled()); }
            match answer.recv_timeout(Duration::from_millis(50)) {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(late()),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(late()),
            }
        }
    }
}

/// The project as the session saw it when a run started.
pub struct Workspace {
    root: PathBuf,
    files: Arc<[Arc<str>]>,
    index: Vec<(Arc<str>, Arc<[Indexed]>)>,
    open: HashMap<Arc<str>, Arc<TextSnapshot>>,
    problems: HashMap<Arc<str>, Vec<Diagnostic>>,
    semantic: Option<Arc<dyn Semantic>>,
}

impl Workspace {
    pub fn new(root: PathBuf, files: Arc<[Arc<str>]>, index: Vec<(Arc<str>, Arc<[Indexed]>)>) -> Self {
        Self { root, files, index, open: HashMap::new(), problems: HashMap::new(), semantic: None }
    }
    /// An open document's text, which the agent reads instead of the file on disk.
    pub fn with_open(mut self, file: Arc<str>, text: Arc<TextSnapshot>) -> Self { self.open.insert(file, text); self }
    pub fn with_problems(mut self, file: Arc<str>, problems: Vec<Diagnostic>) -> Self { self.problems.insert(file, problems); self }
    pub fn with_semantic(mut self, semantic: Arc<dyn Semantic>) -> Self { self.semantic = Some(semantic); self }
    pub fn root(&self) -> &Path { &self.root }
    pub fn files(&self) -> &[Arc<str>] { &self.files }

    /// The text of `file`, open or on disk.
    pub(crate) fn text_of(&self, file: &str) -> Result<Arc<str>, String> {
        if let Some(open) = self.open.get(file) {
            return open.copy_range(0..open.len_bytes()).map(Arc::from).ok_or_else(|| format!("{file} cannot be read"));
        }
        let path = tools::project_path(&self.root, file)?;
        let meta = std::fs::metadata(&path).map_err(|_| format!("{file} does not exist; list files with search or symbols"))?;
        if meta.is_dir() { return Err(format!("{file} is a folder; give a file inside it")); }
        if meta.len() > MAX_FILE_BYTES { return Err(format!("{file} is too large to read ({} MB)", meta.len() >> 20)); }
        let bytes = std::fs::read(&path).map_err(|e| format!("{file} cannot be read: {e}"))?;
        if bytes.iter().take(8192).any(|b| *b == 0) && !bytes.starts_with(b"\xFF\xFE") && !bytes.starts_with(b"\xFE\xFF") {
            return Err(format!("{file} is a binary file"));
        }
        Ok(match String::from_utf8(bytes) {
            Ok(text) => text.into(),
            Err(e) => lenz_content::encoding::decode(e.as_bytes(), None).text.into(),
        })
    }

    fn read(&self, file: &str, lines: Lines) -> Result<Answer, String> {
        let text = self.text_of(file)?;
        let total = text.lines().count().max(1) as u32;
        if lines.start > total { return Err(format!("{file} has {total} lines; line {} is past its end", lines.start)); }
        let end = lines.end.min(total);
        let shown = text.lines().skip(lines.start.saturating_sub(1) as usize).take((end + 1).saturating_sub(lines.start) as usize).map(str::to_owned).collect();
        Ok(Answer::Text { file: file.to_owned(), start: lines.start.max(1), lines: shown })
    }

    fn symbols(&self, query: &str, cancel: &Cancel) -> Result<Answer, String> {
        let cancel = cancel.clone();
        let (ranked, _) = crate::index::rank(&self.index, query, move || !cancel.is_cancelled()).ok_or_else(cancelled)?;
        Ok(Answer::Locations(ranked.into_iter().take(MAX_LOCATIONS).map(|(file, item)| Location {
            file: file.to_string(), line: item.line + 1, text: item.decl.name.to_string(), note: Some(item.decl.kind.label().to_owned()),
        }).collect()))
    }

    /// Whole-word matches of `text` (or a regular expression), open documents as they are shown.
    fn search(&self, text: &str, regex: bool, word: bool, folder: Option<&str>, cancel: &Cancel) -> Result<Vec<Location>, String> {
        if text.is_empty() { return Err("Give the text to find".into()); }
        if let Some(folder) = folder { tools::project_path(&self.root, folder)?; }
        let folder = folder.map(|f| f.trim_end_matches('/')).filter(|f| !f.is_empty() && *f != ".");
        let within = |f: &str| folder.is_none_or(|d| f.strip_prefix(d).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')));
        if let Some(folder) = folder && !self.files.iter().any(|f| within(f)) && !self.open.keys().any(|f| within(f)) {
            return Err(format!("{folder} is not a file or folder of this project"));
        }
        // Lowercase text matches any case; any capital asks for exactly that case.
        let options = lenz_content::find::FindOptions { case: text.chars().any(char::is_uppercase), word, regex };
        let query = lenz_content::find::Query { text: text.to_owned(), options };
        let mut found = Vec::new();
        let mut error = None;
        for (file, snapshot) in self.open.iter().filter(|(f, _)| within(f)) {
            if cancel.is_cancelled() { return Err(cancelled()); }
            let Some(text) = snapshot.copy_range(0..snapshot.len_bytes()) else { continue };
            let result = crate::search::search_text(&query, file, &text);
            if let Some(e) = result.error { return Err(e); }
            found.extend(result.hits);
        }
        let disk: Vec<Arc<str>> = self.files.iter().filter(|f| within(f) && !self.open.contains_key(*f)).cloned().collect();
        let latest = AtomicU64::new(0);
        for chunk in disk.chunks(SEARCH_CHUNK) {
            if cancel.is_cancelled() { return Err(cancelled()); }
            if found.len() >= MAX_LOCATIONS { break; }
            crate::search::search_files(&self.root, chunk, &query, 0, &latest, &mut |batch| {
                if batch.error.is_some() { error = batch.error; return false; }
                found.extend(batch.hits);
                !cancel.is_cancelled()
            });
            if let Some(e) = error.take() { return Err(e); }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
        Ok(found.into_iter().take(MAX_LOCATIONS).map(|h| Location { file: h.path.to_string(), line: h.line as u32 + 1, text: h.text.into(), note: None }).collect())
    }

    /// What `folder` (the project's own when none) holds: its files, then its folders with how many files each has.
    fn list(&self, folder: Option<&str>) -> Result<Answer, String> {
        let folder = folder.unwrap_or_default().trim_end_matches('/');
        let folder = if folder == "." { "" } else { folder };
        if !folder.is_empty() { tools::project_path(&self.root, folder)?; }
        let files = chat::Reference::folder_files(folder, &self.files);
        if files.is_empty() && !folder.is_empty() { return Err(format!("{folder} is not a folder of this project")); }
        let skip = if folder.is_empty() { 0 } else { folder.len() + 1 };
        let (mut held, mut folders) = (Vec::new(), BTreeMap::<&str, usize>::new());
        for file in files {
            match file.get(skip..).and_then(|rest| file.get(..skip + rest.find('/')?)) { Some(folder) => *folders.entry(folder).or_default() += 1, None => held.push(file.to_owned()) }
        }
        held.sort();
        held.extend(folders.into_iter().map(|(folder, n)| format!("{folder}/ ({})", chat::files(n))));
        Ok(Answer::Files(held))
    }

    fn diagnostics(&self, file: &str) -> Result<Answer, String> {
        tools::project_path(&self.root, file)?;
        Ok(Answer::Diagnostics(self.problems.get(file).cloned().unwrap_or_default()))
    }

    fn tests(&self, file: &str, cancel: &Cancel) -> Result<Answer, String> {
        let text = self.text_of(file)?;
        let first = text.lines().next().unwrap_or_default();
        let language = highlight::detect(Path::new(file), first).ok_or_else(|| format!("Lenz does not know {file}'s language"))?;
        if !highlight::has_tests(language) { return Err(format!("Lenz lists tests in Ruby files only so far; read {file} instead")); }
        let cancel = cancel.clone();
        let want = highlight::Want { folds: false, declarations: false, tests: true };
        let syntax = highlight::parse_with(language, text, want, move || !cancel.is_cancelled()).ok_or_else(cancelled)?;
        let items = syntax.tests.map(|t| t.items).unwrap_or_default();
        Ok(Answer::Locations(items.into_iter().take(MAX_LOCATIONS).map(|t| Location {
            file: file.to_owned(), line: t.first_line + 1, text: t.name,
            note: Some(match t.kind { highlight::TestKind::Group => "group", highlight::TestKind::Example => "test" }.into()),
        }).collect()))
    }

    fn go_to_test(&self, file: &str) -> Result<Answer, String> {
        tools::project_path(&self.root, file)?;
        let found = crate::relevant::counterparts(file, self.files.iter().map(|f| &**f))?;
        Ok(Answer::Files(found.candidates))
    }

    /// The repository holding `file`, and its path there.
    fn repository(&self, file: &str) -> Result<(PathBuf, String), String> {
        let path = tools::project_path(&self.root, file)?;
        if !path.is_file() { return Err(format!("{file} does not exist")); }
        lenz_content::blame::repository(&path)
    }

    fn blame(&self, file: &str, lines: Lines, cancel: &Cancel) -> Result<Answer, String> {
        let (root, path) = self.repository(file)?;
        if !lenz_content::blame::in_head(&root, &path) { return Err(format!("{file} is not committed yet")); }
        let mut args = vec!["blame".to_owned(), "--incremental".to_owned(), "-L".to_owned(), format!("{},{}", lines.start, lines.end)];
        args.extend(lenz_content::blame::ignore_revs_args(&root)?);
        args.extend(["--".to_owned(), path]);
        let mut found = Vec::new();
        let current = || !cancel.is_cancelled();
        lenz_content::blame::run_blame(&root, &args, None, &current, |hunk| {
            for line in hunk.lines.clone() {
                let c = &hunk.commit;
                found.push(BlameLine { line: line as u32 + 1, commit: short(&c.sha), author: c.author.clone(), date: lenz_content::blame::date(c.author_time), summary: c.summary.clone() });
            }
        })?;
        if cancel.is_cancelled() { return Err(cancelled()); }
        found.sort_by_key(|b| b.line);
        Ok(Answer::Blame(found))
    }

    fn log(&self, file: &str, lines: Lines) -> Result<Answer, String> {
        let (root, path) = self.repository(file)?;
        if !lenz_content::blame::in_head(&root, &path) { return Err(format!("{file} is not committed yet")); }
        let range = format!("-L{},{}:{path}", lines.start, lines.end);
        let count = format!("-n{LOG_COMMITS}");
        let out = lenz_content::git::run(&root, &["log", "--no-patch", "--format=%H%x1f%an%x1f%at%x1f%s", &count, &range])?;
        Ok(Answer::Log(String::from_utf8_lossy(&out).lines().filter_map(|line| {
            let mut parts = line.splitn(4, '\x1f');
            let (sha, author, time, summary) = (parts.next()?, parts.next()?, parts.next()?, parts.next().unwrap_or_default());
            Some(Commit { commit: short(sha), author: author.to_owned(), date: lenz_content::blame::date(time.parse().ok()?), summary: summary.to_owned() })
        }).collect()))
    }

    /// Builds language-server questions about the symbol written at `place`.
    fn question_at(&self, place: &Place) -> Result<impl Fn(Question) -> AgentQuestion + use<>, String> {
        let text = self.text_of(&place.file)?;
        let line = text.lines().nth(place.line.saturating_sub(1) as usize).filter(|_| place.line > 0)
            .ok_or_else(|| format!("{} has no line {}", place.file, place.line))?;
        let name = short_symbol(&place.symbol);
        let byte = word_in(line, name).ok_or_else(|| format!("`{name}` is not on line {} of {}; read the line and give the symbol as written there", place.line, place.file))?;
        let utf16 = line.get(..byte).map_or(0, |before| before.encode_utf16().count());
        let path = tools::project_path(&self.root, &place.file)?;
        let language = highlight::detect(&path, text.lines().next().unwrap_or_default()).ok_or_else(|| format!("Lenz does not know {}'s language", place.file))?;
        let line = place.line - 1;
        Ok(move |question| AgentQuestion::At { path: path.clone(), language, line, columns: (byte as u32, utf16 as u32), question })
    }

    /// A language server's answer about `place`.
    fn semantic(&self, semantic: &dyn Semantic, request: &Request, place: &Place, cancel: &Cancel) -> Result<Answer, String> {
        let at = self.question_at(place)?;
        let name = short_symbol(&place.symbol);
        let mut lines = LineCache::default();
        Ok(match request {
            Request::Definition(_) => Answer::Locations(self.locations(&semantic.ask(at(Question::Definition), cancel)?.value, &mut lines)),
            Request::References(_) => Answer::Locations(self.locations(&semantic.ask(at(Question::Usages), cancel)?.value, &mut lines)),
            Request::Hover(_) => Answer::Hover(hover_text(&semantic.ask(at(Question::Hover), cancel)?.value)),
            Request::Calls { incoming, .. } | Request::Types { supertypes: incoming, .. } => {
                let calls = matches!(request, Request::Calls { .. });
                let prepared = semantic.ask(at(if calls { Question::PrepareCallHierarchy } else { Question::PrepareTypeHierarchy }), cancel)?;
                let Some(item) = first_item(&prepared.value) else {
                    return Err(format!("No {} hierarchy starts at `{name}` on line {}", if calls { "call" } else { "type" }, place.line));
                };
                let question = match (calls, *incoming) {
                    (true, true) => Question::IncomingCalls, (true, false) => Question::OutgoingCalls,
                    (false, true) => Question::Supertypes, (false, false) => Question::Subtypes,
                };
                let found = semantic.ask(AgentQuestion::Item { session: prepared.session, item, question }, cancel)?;
                Answer::Locations(self.items(&found.value, question, &mut lines))
            }
            _ => return Err("not a language-server question".into()),
        })
    }

    /// Locations (or location links) a server answered, as project places with their lines.
    fn locations(&self, value: &Value, lines: &mut LineCache) -> Vec<Location> {
        let all: Vec<&Value> = match value { Value::Array(items) => items.iter().collect(), Value::Null => Vec::new(), one => vec![one] };
        all.into_iter().filter_map(|l| {
            let uri = l["uri"].as_str().or_else(|| l["targetUri"].as_str())?;
            let range = if l["range"].is_object() { &l["range"] } else { &l["targetSelectionRange"] };
            self.place(uri, range, None, lines)
        }).take(MAX_LOCATIONS).collect()
    }

    /// Hierarchy answers: callers where they call, callees and types where they are declared.
    fn items(&self, value: &Value, question: Question, lines: &mut LineCache) -> Vec<Location> {
        value.as_array().into_iter().flatten().filter_map(|entry| {
            let (item, range) = match question {
                Question::IncomingCalls => (&entry["from"], entry["fromRanges"].get(0).unwrap_or(&entry["from"]["selectionRange"])),
                Question::OutgoingCalls => (&entry["to"], &entry["to"]["selectionRange"]),
                _ => (entry, &entry["selectionRange"]),
            };
            let note = item["name"].as_str().map(|n| if question == Question::IncomingCalls { format!("in {n}") } else { n.to_owned() });
            self.place(item["uri"].as_str()?, range, note, lines)
        }).take(MAX_LOCATIONS).collect()
    }

    fn place(&self, uri: &str, range: &Value, note: Option<String>, lines: &mut LineCache) -> Option<Location> {
        let line = u32::try_from(range["start"]["line"].as_u64()?).ok()?;
        let Some(file) = self.relative(uri) else {
            let path = crate::semantics::lsp::uri_path(uri)?;
            return Some(Location { file: path.display().to_string(), line: line + 1, text: String::new(), note: Some(note.map_or("outside the project".into(), |n| format!("{n}, outside the project"))) });
        };
        let text = lines.line(self, &file, line);
        Some(Location { file, line: line + 1, text, note })
    }

    /// A server's file URI as a project path, when it is inside the project.
    fn relative(&self, uri: &str) -> Option<String> {
        let path = crate::semantics::lsp::uri_path(uri)?;
        let real = std::fs::canonicalize(&path).unwrap_or(path);
        let rel = real.strip_prefix(&self.root).ok()?;
        Some(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
    }

    /// Without a language server: declarations named `symbol`, found by Lenz's index.
    fn definition_by_name(&self, place: &Place) -> Answer {
        let name = short_symbol(&place.symbol);
        Answer::Locations(self.index.iter().flat_map(|(file, items)| items.iter().filter(|i| &*i.decl.name == name).map(move |i| Location {
            file: file.to_string(), line: i.line + 1, text: i.decl.name.to_string(), note: Some(format!("{} with this name", i.decl.kind.label())),
        })).take(MAX_LOCATIONS).collect())
    }
}

/// Files' text, read once per answer.
#[derive(Default)]
struct LineCache(HashMap<String, Option<Arc<str>>>);

impl LineCache {
    fn line(&mut self, ws: &Workspace, file: &str, line: u32) -> String {
        let text = self.0.entry(file.to_owned()).or_insert_with(|| ws.text_of(file).ok());
        text.as_deref().and_then(|t| t.lines().nth(line as usize)).map(|l| l.trim().to_owned()).unwrap_or_default()
    }
}

/// Where `name` stands as a whole word in `line` (else anywhere in it), in bytes.
fn word_in(line: &str, name: &str) -> Option<usize> {
    if name.is_empty() { return None; }
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).map(|(at, _)| at).find(|&at| {
        !line.get(..at).and_then(|b| b.chars().next_back()).is_some_and(part) && !line.get(at + name.len()..).and_then(|a| a.chars().next()).is_some_and(part)
    }).or_else(|| line.find(name))
}

/// A hover's text: plain strings, marked strings and markup, joined.
fn hover_text(value: &Value) -> String {
    fn part(v: &Value) -> Option<String> {
        match v { Value::String(s) => Some(s.clone()), Value::Object(_) => v["value"].as_str().map(str::to_owned), _ => None }
    }
    match &value["contents"] {
        Value::Array(parts) => parts.iter().filter_map(part).collect::<Vec<_>>().join("\n\n"),
        other => part(other).unwrap_or_default(),
    }
}

fn first_item(value: &Value) -> Option<Value> { value.as_array()?.first().cloned() }

fn short(sha: &str) -> String { sha.chars().take(10).collect() }
fn cancelled() -> String { "Cancelled".into() }

/// `Cart::add` and `cart.add` name `add`.
fn short_symbol(symbol: &str) -> &str {
    let cut = ["::", ".", "#", "->"].iter().filter_map(|sep| symbol.rfind(sep).map(|at| at + sep.len())).max().unwrap_or(0);
    symbol.get(cut..).filter(|s| !s.is_empty()).unwrap_or(symbol)
}

impl Backend for Workspace {
    fn answer(&self, request: &Request, cancel: &Cancel) -> Result<Answer, String> {
        if cancel.is_cancelled() { return Err(cancelled()); }
        match request {
            Request::Symbols { query } => self.symbols(query, cancel),
            Request::Read { file, lines } => self.read(file, *lines),
            Request::Search { text, folder, .. } if text.is_empty() => self.list(folder.as_deref()),
            Request::Search { text, regex, folder } => self.search(text, *regex, false, folder.as_deref(), cancel).map(Answer::Locations),
            Request::Diagnostics { file } => self.diagnostics(file),
            Request::Tests { file } => self.tests(file, cancel),
            Request::GoToTest { file } => self.go_to_test(file),
            Request::Blame { file, lines } => self.blame(file, *lines, cancel),
            Request::Log { file, lines } => self.log(file, *lines),
            Request::CallSites(place) => { tools::project_path(&self.root, &place.file)?; self.call_sites(place, cancel) }
            Request::WriteSites(place) => { tools::project_path(&self.root, &place.file)?; self.write_sites(place, cancel) }
            Request::Sources { path, name } => self.sources(path.as_deref(), name.as_deref(), cancel),
            Request::Links(key) => self.links(key, cancel),
            Request::Definition(place) | Request::References(place) | Request::Calls { place, .. } | Request::Types { place, .. } | Request::Hover(place) => {
                tools::project_path(&self.root, &place.file)?;
                if let Some(semantic) = &self.semantic {
                    match self.semantic(semantic.as_ref(), request, place, cancel) {
                        Ok(answer) => return Ok(answer),
                        Err(e) if !matches!(request, Request::Definition(_) | Request::References(_)) => return Err(e),
                        Err(_) => {}
                    }
                }
                match request {
                    Request::Definition(place) => Ok(self.definition_by_name(place)),
                    Request::References(place) => self.search(short_symbol(&place.symbol), false, true, None, cancel).map(|found| {
                        Answer::Locations(found.into_iter().map(|l| Location { note: Some("text match".into()), ..l }).collect())
                    }),
                    _ => Err("No language server answers this here (none runs for this language, or the project is not trusted); \
                              use definition, references, search and read instead".into()),
                }
            }
        }
    }
}

impl Snapshot for Workspace {
    fn text(&self, file: &str) -> Option<Arc<str>> { self.text_of(file).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_agent::tools::Answer;

    pub(super) fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let names: Vec<Arc<str>> = files.iter().map(|(n, _)| Arc::from(*n)).collect();
        let mut index = crate::index::DeclIndex::new(crate::index::INDEX_BYTES);
        index.enqueue(names.iter().cloned(), true);
        for name in index.next_chunk() { index.add(name.clone(), crate::index::index_file(&root, &name, || true)); }
        let ws = Workspace::new(root, names.into(), index.snapshot());
        (dir, ws)
    }

    pub(super) fn ask(ws: &Workspace, request: Request) -> Result<Answer, String> { ws.answer(&request, &Cancel::default()) }
    fn files(answer: Result<Answer, String>) -> Vec<(String, u32)> {
        match answer.unwrap() { Answer::Locations(l) => l.into_iter().map(|l| (l.file, l.line)).collect(), other => panic!("{other:?}") }
    }
    fn lines(start: u32, end: u32) -> Lines { Lines { start, end } }

    const CART: &str = "class Cart\n  def add(item, qty)\n    @items << item * qty\n  end\nend\n";

    #[test]
    fn reads_ranges_from_disk_and_from_open_documents() {
        let (_d, ws) = project(&[("app/cart.rb", CART)]);
        assert_eq!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(2, 3) }).unwrap(),
            Answer::Text { file: "app/cart.rb".into(), start: 2, lines: vec!["  def add(item, qty)".into(), "    @items << item * qty".into()] });
        // Past the end: clamped; starting past it: refused with the length.
        assert!(matches!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(5, 90) }), Ok(Answer::Text { lines, .. }) if lines == vec!["end".to_string()]));
        assert!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(40, 41) }).unwrap_err().contains("5 lines"));
        let doc = crate::document::Document::decode(std::path::PathBuf::from("app/cart.rb"), 0, b"edited\n");
        let ws = ws.with_open("app/cart.rb".into(), Arc::new(TextSnapshot::from_document(crate::text::BufferId(1), &doc)));
        assert!(matches!(ask(&ws, Request::Read { file: "app/cart.rb".into(), lines: lines(1, 1) }), Ok(Answer::Text { lines, .. }) if lines == vec!["edited".to_string()]));
        assert_eq!(ws.text("app/cart.rb").as_deref(), Some("edited\n"));
    }

    #[test]
    fn refuses_paths_outside_the_project() {
        let (dir, ws) = project(&[("a.rb", CART)]);
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "key").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        for file in ["../x.rb", "/etc/passwd", "link/secret.txt"] {
            let err = ask(&ws, Request::Read { file: file.into(), lines: lines(1, 1) }).unwrap_err();
            assert!(err.contains("not a path inside the project"), "{file}: {err}");
        }
        assert!(ask(&ws, Request::Search { text: "key".into(), regex: false, folder: Some("../".into()) }).is_err());
        assert!(ask(&ws, Request::Diagnostics { file: "../a.rb".into() }).is_err());
        assert!(ws.text("../a.rb").is_none());
    }

    #[test]
    fn symbols_come_from_the_index() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("app/order.rb", "class Order\nend\n")]);
        let found = files(ask(&ws, Request::Symbols { query: "Cart".into() }));
        assert_eq!(found.first(), Some(&("app/cart.rb".to_string(), 1)));
        assert!(matches!(ask(&ws, Request::Symbols { query: "add".into() }), Ok(Answer::Locations(l)) if l.iter().any(|l| l.line == 2 && l.note.as_deref() == Some("method"))));
    }

    #[test]
    fn search_reads_files_and_folders_and_matches_case_smartly() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("lib/qty.rb", "QTY = 1\n"), ("notes.txt", "qty here\n")]);
        assert_eq!(files(ask(&ws, Request::Search { text: "qty".into(), regex: false, folder: None })),
            vec![("app/cart.rb".into(), 2), ("app/cart.rb".into(), 3), ("lib/qty.rb".into(), 1), ("notes.txt".into(), 1)]);
        assert_eq!(files(ask(&ws, Request::Search { text: "QTY".into(), regex: false, folder: None })), vec![("lib/qty.rb".into(), 1)]);
        assert_eq!(files(ask(&ws, Request::Search { text: "qty".into(), regex: false, folder: Some("app".into()) })).len(), 2);
        assert_eq!(files(ask(&ws, Request::Search { text: "qty".into(), regex: false, folder: Some("app/cart.rb".into()) })).len(), 2, "one file");
        assert!(ask(&ws, Request::Search { text: "qty".into(), regex: false, folder: Some("app/car".into()) }).unwrap_err().contains("app/car"), "not \"no places\"");
        assert_eq!(files(ask(&ws, Request::Search { text: r"@\w+".into(), regex: true, folder: None })), vec![("app/cart.rb".into(), 3)]);
        assert!(ask(&ws, Request::Search { text: "(".into(), regex: true, folder: None }).is_err());
    }

    #[test]
    fn an_empty_search_lists_what_a_folder_holds() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("app/models/a.rb", ""), ("app/models/deep/b.rb", ""), ("app/views/c.erb", ""), ("apple.rb", "")]);
        let list = |folder: Option<&str>| ask(&ws, Request::Search { text: String::new(), regex: false, folder: folder.map(str::to_owned) });
        let held = |names: &[&str]| Ok(Answer::Files(names.iter().map(|n| (*n).to_owned()).collect()));
        assert_eq!(list(Some("app")), held(&["app/cart.rb", "app/models/ (2 files)", "app/views/ (1 file)"]));
        for root in [None, Some("."), Some("")] { assert_eq!(list(root), held(&["apple.rb", "app/ (4 files)"])); }
        assert_eq!(list(Some("ap")), Err("ap is not a folder of this project".into()));
        assert!(list(Some("../")).is_err());
    }

    #[test]
    fn without_a_language_server_definition_and_references_go_by_name() {
        let (_d, ws) = project(&[("app/cart.rb", CART), ("app/use.rb", "cart.add(1, 2)\nadder = 1\n")]);
        let place = Place { file: "app/use.rb".into(), line: 1, symbol: "cart.add".into() };
        let found = ask(&ws, Request::Definition(place.clone())).unwrap();
        assert!(matches!(&found, Answer::Locations(l) if l.len() == 1 && l[0].file == "app/cart.rb" && l[0].line == 2), "{found:?}");
        // Whole words only: `adder` is not a reference to `add`.
        assert_eq!(files(ask(&ws, Request::References(place.clone()))), vec![("app/cart.rb".into(), 2), ("app/use.rb".into(), 1)]);
        assert!(ask(&ws, Request::Hover(place)).unwrap_err().contains("No language server"));
    }

    #[test]
    fn tests_and_counterparts() {
        let spec = "describe Cart do\n  it 'adds' do\n  end\nend\n";
        let (_d, ws) = project(&[("app/models/cart.rb", CART), ("spec/models/cart_spec.rb", spec), ("src/cart.ts", "export {}\n")]);
        let found = ask(&ws, Request::Tests { file: "spec/models/cart_spec.rb".into() }).unwrap();
        assert!(matches!(&found, Answer::Locations(l) if l.len() == 2 && l[1].line == 2 && l[1].note.as_deref() == Some("test")), "{found:?}");
        assert!(ask(&ws, Request::Tests { file: "src/cart.ts".into() }).unwrap_err().contains("Ruby files only"));
        assert_eq!(ask(&ws, Request::GoToTest { file: "app/models/cart.rb".into() }).unwrap(), Answer::Files(vec!["spec/models/cart_spec.rb".into()]));
    }

    #[test]
    fn problems_are_those_captured() {
        let (_d, ws) = project(&[("a.rb", CART)]);
        let ws = ws.with_problems("a.rb".into(), vec![Diagnostic { line: 2, severity: "error".into(), message: "bad".into() }]);
        assert!(matches!(ask(&ws, Request::Diagnostics { file: "a.rb".into() }), Ok(Answer::Diagnostics(d)) if d.len() == 1));
        assert_eq!(ask(&ws, Request::Diagnostics { file: "b.rb".into() }).unwrap(), Answer::Diagnostics(Vec::new()));
    }

    #[test]
    fn blame_and_log_cover_the_range() {
        use lenz_content::git::testing::git_at;
        let (d, ws) = project(&[("a.rb", "one\ntwo\n")]);
        git_at(d.path(), &["init", "-q"], None);
        git_at(d.path(), &["add", "."], None);
        git_at(d.path(), &["commit", "-qm", "first", "--date=1767323045 +0000"], None);
        std::fs::write(d.path().join("a.rb"), "one\nTWO\n").unwrap();
        git_at(d.path(), &["commit", "-qam", "second", "--date=1770087845 +0000"], None);
        let Answer::Blame(blame) = ask(&ws, Request::Blame { file: "a.rb".into(), lines: lines(2, 2) }).unwrap() else { panic!() };
        assert_eq!(blame.iter().map(|b| (b.line, b.author.as_str(), b.summary.as_str())).collect::<Vec<_>>(), vec![(2, "t", "second")]);
        let Answer::Log(log) = ask(&ws, Request::Log { file: "a.rb".into(), lines: lines(1, 1) }).unwrap() else { panic!() };
        assert_eq!(log.iter().map(|c| c.summary.as_str()).collect::<Vec<_>>(), vec!["first"]);
        let Answer::Log(log) = ask(&ws, Request::Log { file: "a.rb".into(), lines: lines(1, 2) }).unwrap() else { panic!() };
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].date, lenz_content::blame::date(1_770_087_845));
        std::fs::write(d.path().join("new.rb"), "x\n").unwrap();
        assert!(ask(&ws, Request::Blame { file: "new.rb".into(), lines: lines(1, 1) }).unwrap_err().contains("not committed"));
    }

    #[test]
    fn a_cancelled_call_starts_nothing() {
        let (_d, ws) = project(&[("a.rb", CART)]);
        let cancel = Cancel::default();
        cancel.cancel();
        for request in [Request::Search { text: "a".into(), regex: false, folder: None }, Request::Symbols { query: "C".into() }, Request::Read { file: "a.rb".into(), lines: lines(1, 1) }] {
            assert_eq!(ws.answer(&request, &cancel), Err("Cancelled".into()));
        }
    }

    /// Answers each question from a list, recording what was asked.
    pub(super) struct Fake(pub(super) std::sync::Mutex<Vec<(Question, Value)>>, pub(super) std::sync::Mutex<Vec<AgentQuestion>>);
    impl Semantic for Fake {
        fn ask(&self, question: AgentQuestion, _: &Cancel) -> Result<AgentReply, String> {
            let q = match &question { AgentQuestion::At { question, .. } | AgentQuestion::Item { question, .. } => *question };
            self.1.lock().unwrap().push(question);
            let mut answers = self.0.lock().unwrap();
            let at = answers.iter().position(|(a, _)| *a == q).ok_or("not asked for")?;
            Ok(AgentReply { value: answers.remove(at).1, session: 7 })
        }
    }

    #[test]
    fn server_answers_become_project_places() {
        let (d, ws) = project(&[("src/a.ts", "const qty = 1;\nuse(qty);\n"), ("src/b.ts", "export class B {}\nclass C extends B {}\n")]);
        let root = std::fs::canonicalize(d.path()).unwrap();
        let uri = |f: &str| crate::semantics::lsp::file_uri(&root.join(f));
        let range = |line: u32| serde_json::json!({ "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 1 } });
        let fake = Arc::new(Fake(std::sync::Mutex::new(vec![
            (Question::Definition, serde_json::json!([{ "targetUri": uri("src/a.ts"), "targetRange": range(0), "targetSelectionRange": range(0) },
                { "uri": "file:///usr/lib/node/lib.d.ts", "range": range(4) }])),
            (Question::PrepareTypeHierarchy, serde_json::json!([{ "name": "B", "uri": uri("src/b.ts"), "selectionRange": range(0) }])),
            (Question::Subtypes, serde_json::json!([{ "name": "C", "uri": uri("src/b.ts"), "selectionRange": range(1) }])),
        ]), std::sync::Mutex::new(Vec::new())));
        let ws = ws.with_semantic(fake.clone());
        let found = ask(&ws, Request::Definition(Place { file: "src/a.ts".into(), line: 2, symbol: "qty".into() })).unwrap();
        assert_eq!(found, Answer::Locations(vec![
            Location { file: "src/a.ts".into(), line: 1, text: "const qty = 1;".into(), note: None },
            Location { file: "/usr/lib/node/lib.d.ts".into(), line: 5, text: String::new(), note: Some("outside the project".into()) },
        ]));
        // Asked at `qty`'s column on line 2 (0-based 1), in bytes and UTF-16 units.
        assert!(matches!(fake.1.lock().unwrap().first(), Some(AgentQuestion::At { line: 1, columns: (4, 4), .. })));
        let found = ask(&ws, Request::Types { place: Place { file: "src/b.ts".into(), line: 1, symbol: "B".into() }, supertypes: false }).unwrap();
        assert_eq!(found, Answer::Locations(vec![Location { file: "src/b.ts".into(), line: 2, text: "class C extends B {}".into(), note: Some("C".into()) }]));
        assert!(matches!(fake.1.lock().unwrap().last(), Some(AgentQuestion::Item { session: 7, question: Question::Subtypes, .. })));
        // A server failure: definition falls back to the index; hover says why.
        let found = ask(&ws, Request::Definition(Place { file: "src/b.ts".into(), line: 2, symbol: "C".into() })).unwrap();
        assert!(matches!(&found, Answer::Locations(l) if l.iter().all(|l| l.note.as_deref().is_some_and(|n| n.contains("with this name")))), "{found:?}");
        assert_eq!(ask(&ws, Request::Hover(Place { file: "src/b.ts".into(), line: 2, symbol: "C".into() })), Err("not asked for".into()));
    }

    #[test]
    fn words_columns_and_hovers() {
        assert_eq!(word_in("adder = add(1)", "add"), Some(8));
        assert_eq!(word_in("x.add", "add"), Some(2));
        assert_eq!(word_in("é add", "add"), Some(3));
        assert_eq!(short_symbol("Cart::add"), "add");
        assert_eq!(hover_text(&serde_json::json!({ "contents": ["a", { "language": "rust", "value": "b" }] })), "a\n\nb");
        fn send<T: Send + Sync>() {}
        send::<Workspace>();
    }
}
