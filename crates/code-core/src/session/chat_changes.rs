//! Applying and undoing what an Agent proposed in the chat. The files are read and the edits worked out on a worker; they
//! go into drafts, never to disk, and only where the code still reads as the change expects. How each change stands is
//! read again once the files it is in rest, so the editor's own Undo, a save and a checkout count too.
use super::*;
use super::workspace_edit::{load, File};
use crate::agent::chat::changes::{self, Change};
use crate::agent::chat::Turn;
use crate::text::{BufferId, TextSnapshot};

const NO_CHANGES: &str = "The chat proposed no changes";
const ALL_APPLIED: &str = "None of the chat's last changes can be applied";
const NONE_APPLIED: &str = "None of the chat's last changes is applied";
const RESTRICTED: &str = "Trust this folder first: in Restricted mode you apply each change";

/// A file of the changes, and its text where a tab has it.
struct Source { file: String, snapshot: Option<Arc<TextSnapshot>> }

/// What a worker reports of the changes.
pub enum ChangesEvent {
    /// The edits that apply or undo some of question `request`'s changes, and how all of them stand after.
    Made(Box<Made>),
    /// The changed files rest: it is time to look how the changes stand.
    Rested,
    /// How the changes of those questions stand.
    Checked { seq: u64, turns: Vec<(u64, Vec<Change>)> },
}

pub struct Made {
    request: u64,
    undo: bool,
    root: PathBuf,
    files: Vec<File>,
    changes: Vec<Change>,
    count: usize,
    lost: usize,
    /// Why a file could not be read.
    unread: Option<String>,
}

/// The looks at how the shown conversation's changes stand.
#[derive(Default)]
pub(super) struct Watch {
    /// What was looked at last: the changes' files as they were.
    seen: Option<u64>,
    /// How often one of them changed on disk.
    disk: u64,
    /// The newest look; an older one's answer is dropped.
    seq: u64,
    debounce: Option<crate::markers::Debounce>,
}

/// The text of `source` as the editor has it, else as it is on disk.
fn read(root: &Path, source: &Source, versions: &AtomicU64) -> Result<File, String> {
    let real = lenz_agent::tools::project_path(root, &source.file)?;
    // A link of the project may lead into Git's own files, which the tool refuses by name.
    if std::fs::canonicalize(&real).is_ok_and(|real| real.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))) { return Err(format!("{} belongs to Git", source.file)); }
    let path = root.join(&source.file);
    let (stamp, disk) = load(&path, None, versions)?;
    let doc = match &source.snapshot { Some(snapshot) => load(&path, Some(snapshot), versions)?.1, None => disk.clone() };
    Ok(File { path, doc, snapshot: source.snapshot.clone(), stamp, disk, edits: Vec::new(), selected: true })
}

fn changes_word(n: usize) -> String { format!("{n} change{}", if n == 1 { "" } else { "s" }) }

impl State {
    /// The newest question that changed something.
    fn chat_changed(&self) -> Option<(usize, &Turn)> { self.chat()?.turns.iter().enumerate().rev().find(|(_, t)| !t.changes.is_empty()) }

    /// What a menu command about the newest question's changes runs: nothing while there are none.
    pub(super) fn chat_changes_command(&self, id: CommandId) -> Option<ChatCommand> {
        match id {
            CommandId::ChatAtOnce => Some(ChatCommand::AtOnce),
            CommandId::ChatApplyChanges | CommandId::ChatUndoChanges => {
                let turn = self.chat_changed().map_or(usize::MAX, |(turn, _)| turn);
                Some(ChatCommand::Change { turn, change: None, undo: id == CommandId::ChatUndoChanges })
            }
            _ => None,
        }
    }

    /// Whether the shown conversation's changes are applied as its answers come.
    pub fn chat_at_once(&self) -> bool { self.chat().is_some_and(|v| v.at_once) }
}

impl Session {
    pub(super) fn chat_changes_disabled(&self, id: CommandId) -> Option<&'static str> {
        if !self.text_input_enabled() { return Some("Text input is gated on this unvalidated platform/backend"); }
        let offers = |undo: bool| self.state.chat_changed().map(|(_, t)| t.changes.iter().any(|c| c.offers() == Some(undo)));
        match id {
            CommandId::ChatApplyChanges => match offers(false) { None => Some(NO_CHANGES), Some(false) => Some(ALL_APPLIED), Some(true) => None },
            CommandId::ChatUndoChanges => match offers(true) { None => Some(NO_CHANGES), Some(false) => Some(NONE_APPLIED), Some(true) => None },
            // It can always be turned off.
            CommandId::ChatAtOnce => (!self.state.chat_at_once() && !self.agents_trusted()).then_some(RESTRICTED),
            _ => None,
        }
    }

    /// Turns applying at once on or off for the shown conversation.
    pub(super) fn chat_set_at_once(&mut self) -> Effect {
        if let Some(why) = self.chat_changes_disabled(CommandId::ChatAtOnce) {
            self.state.messages.push(why.into());
            return Effect { repaint: true, ..Effect::default() };
        }
        let view = self.state.chat.get_or_insert_with(crate::agent::chat::ChatView::new);
        view.at_once = !view.at_once;
        self.state.messages.push(if view.at_once { "This chat's changes are applied as an answer comes. Nothing is saved to disk until you save" } else { "You apply this chat's changes yourself" }.into());
        Effect { repaint: true, ..Effect::default() }
    }

    /// The files of `changes`, with the text open tabs have of them.
    fn chat_sources<'a>(&self, changes: impl Iterator<Item = &'a Change>) -> Vec<Source> {
        let mut sources: Vec<Source> = Vec::new();
        for change in changes { if !sources.iter().any(|s| s.file == change.file) { sources.push(Source { file: change.file.clone(), snapshot: None }); } }
        let Some(root) = self.state.project.as_ref().map(|p| p.root()) else { return sources };
        for tab in &self.state.tabs {
            let Some(file) = crate::agent::lineage::project_file(root, tab.source()) else { continue };
            if let Some(source) = sources.iter_mut().find(|s| s.file == file && s.snapshot.is_none()) { source.snapshot = self.state.retained(tab).filter(|_| tab.read_only_side().is_none()).cloned(); }
        }
        sources
    }

    /// Applies (or undoes) one of the changes of question `request`, or all of them.
    pub(super) fn chat_change(&mut self, request: u64, change: Option<usize>, undo: bool) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(turn) = self.state.chat_conversations().find_map(|v| v.turn(request)) else { return Effect::default() };
        let wanted: Vec<usize> = match change { Some(n) => vec![n], None => (0..turn.changes.len()).collect() };
        if !wanted.iter().any(|n| turn.changes.get(*n).is_some_and(|c| c.offers() == Some(undo))) { return Effect::default(); }
        if !self.text_input_enabled() { self.state.messages.push("Text input is gated on this unvalidated platform/backend".into()); return repaint; }
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Effect::default() };
        let mut changes = turn.changes.clone();
        let sources = self.chat_sources(changes.iter());
        let (versions, tx) = (self.versions.clone(), self.tx.clone());
        self.jobs.submit(Priority::Visible, move || {
            let mut unread = None;
            let mut files: Vec<(String, File)> = sources.into_iter().filter_map(|source| match read(&root, &source, &versions) {
                Ok(file) => Some((source.file, file)),
                Err(why) => { unread.get_or_insert(why); None }
            }).collect();
            let made = changes::make(&mut changes, &wanted, undo, |file| files.iter().find(|(name, _)| name == file).map(|(_, f)| f.doc.text().clone()));
            for (file, edits) in made.edits { if let Some((_, f)) = files.iter_mut().find(|(name, _)| *name == file) { f.edits = edits; } }
            let files = files.into_iter().map(|(_, f)| f).filter(|f| !f.edits.is_empty()).collect();
            let event = ChangesEvent::Made(Box::new(Made { request, undo, root, files, changes, count: made.count, lost: made.lost, unread }));
            let _ = tx.send_blocking(Completion::ChatChanges(event));
        });
        repaint
    }

    pub(super) fn chat_changes_done(&mut self, event: ChangesEvent) -> Effect {
        match event {
            ChangesEvent::Made(made) => self.chat_made(*made),
            ChangesEvent::Rested => { self.chat_look(); Effect::default() }
            ChangesEvent::Checked { seq, turns } => {
                if seq != self.chat_watch.seq { return Effect::default(); }
                for (request, changes) in turns { self.chat_stand(request, changes); }
                Effect { repaint: true, ..Effect::default() }
            }
        }
    }

    fn chat_made(&mut self, made: Made) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Made { request, undo, root, files, changes, count, lost, unread } = made;
        // The question went (its chat was deleted, or another folder opened) while the files were read.
        if self.state.project.as_ref().is_none_or(|p| p.root() != root) || self.state.chat_turn(request).is_none() { return Effect::default(); }
        let (verb, names) = (if undo { "undone" } else { "applied" }, files.iter().filter_map(|f| f.path.file_name()).map(|n| lenz_content::display::field_text(&n.to_string_lossy()).into_owned()).collect::<Vec<_>>());
        if count > 0 && let Err(why) = self.publish_drafts(files, "try again") {
            self.state.messages.push(format!("{} not {verb}: {why}", if count == 1 { "The change was".into() } else { format!("The {} were", changes_word(count)) }));
            return repaint;
        }
        self.chat_stand(request, changes);
        let mut said = Vec::new();
        if count > 0 {
            let place = match &names[..] { [name] => name.clone(), more => crate::agent::chat::files(more.len()) };
            said.push(if undo { format!("Undid {} in {place}", changes_word(count)) } else { format!("Applied {} to {place}. Save to write {}", changes_word(count), if names.len() == 1 { "it" } else { "them" }) });
        }
        if lost > 0 { said.push(format!("{} not {verb}: the code there changed since", if lost == 1 { "1 change was".into() } else { format!("{} were", changes_word(lost)) })); }
        if let Some(why) = unread { said.push(why); }
        if !said.is_empty() { self.state.messages.push(said.join(". ")); }
        let of = self.state.chat_conversations().find(|v| v.turn(request).is_some()).map(|v| v.id);
        if let Some(of) = of { self.chat_save(of); }
        repaint
    }

    /// Takes over how `changes`, which are those of question `request`, stand now.
    fn chat_stand(&mut self, request: u64, changes: Vec<Change>) {
        let Some(turn) = self.state.chat_turn(request).filter(|t| t.changes.len() == changes.len()) else { return };
        for (old, new) in turn.changes.iter_mut().zip(changes) { let open = old.open; *old = new; old.open = open; }
    }

    /// The questions of the shown conversation that changed something.
    fn chat_watched(&self) -> impl Iterator<Item = &Turn> { self.state.chat().into_iter().filter(|v| v.shown).flat_map(|v| &v.turns).filter(|t| !t.changes.is_empty()) }

    /// After each input: once the files of the shown changes are others than those looked at last, waits for them to rest.
    pub(super) fn chat_changes_watch(&mut self) {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        let mut any = false;
        for turn in self.chat_watched() { any = true; (turn.request, turn.changes.len()).hash(&mut hash); }
        if !any { self.chat_watch.seen = None; return; }
        for source in self.chat_sources(self.chat_watched().flat_map(|t| &t.changes)) { source.snapshot.map(|s| s.key()).hash(&mut hash); }
        self.chat_watch.disk.hash(&mut hash);
        let now = hash.finish();
        if self.chat_watch.seen.replace(now) == Some(now) { return; }
        let tx = &self.tx;
        self.chat_watch.debounce.get_or_insert_with(|| {
            let tx = tx.clone();
            crate::markers::Debounce::new(move || { let _ = tx.send_blocking(Completion::ChatChanges(ChangesEvent::Rested)); })
        }).rest(BufferId(0));
    }

    /// Something changed on disk: whether one of the shown changes' files did.
    pub(super) fn chat_changes_touched(&mut self, change: &crate::watch::Change) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root()) else { return };
        if self.chat_watched().flat_map(|t| &t.changes).any(|c| change.touches(&root.join(&c.file))) { self.chat_watch.disk += 1; }
    }

    /// Reads on a worker how the shown conversation's changes stand.
    fn chat_look(&mut self) {
        let turns: Vec<(u64, Vec<Change>)> = self.chat_watched().map(|t| (t.request, t.changes.clone())).collect();
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()).filter(|_| !turns.is_empty()) else { return };
        let sources = self.chat_sources(turns.iter().flat_map(|(_, changes)| changes));
        self.chat_watch.seq += 1;
        let (seq, versions, tx) = (self.chat_watch.seq, self.versions.clone(), self.tx.clone());
        self.jobs.submit(Priority::Background, move || {
            let texts: std::collections::HashMap<String, Arc<str>> = sources.into_iter().filter_map(|s| read(&root, &s, &versions).ok().map(|f| (s.file, f.doc.text().clone()))).collect();
            let mut turns = turns;
            for (_, changes) in &mut turns { changes::check(changes, |file| texts.get(file).cloned()); }
            let _ = tx.send_blocking(Completion::ChatChanges(ChangesEvent::Checked { seq, turns }));
        });
    }

    /// Applies what an answer proposed as it comes, where its conversation says so.
    pub(super) fn chat_answered_with_changes(&mut self, request: u64) {
        let at_once = self.state.chat_conversations().any(|v| v.at_once && v.turn(request).is_some_and(|t| !t.changes.is_empty()));
        if !at_once { return; }
        if !self.agents_trusted() { self.state.messages.push(RESTRICTED.into()); return; }
        self.chat_change(request, None, false);
    }

    /// What became of the last changes of the shown conversation, for its next question.
    pub(super) fn chat_fate(&self) -> Option<String> { self.state.chat_changed().and_then(|(_, t)| changes::fate(&t.changes)) }

    /// The line a change is at now, opened to be read.
    pub(super) fn chat_open_change(&mut self, turn: usize, change: usize) -> Effect {
        let Some(change) = self.state.chat().and_then(|v| v.turns.get(turn)).and_then(|t| t.changes.get(change)) else { return Effect::default() };
        let (file, line) = (change.file.clone(), change.now());
        self.chat_open_lines(&file, line)
    }

    /// Folds or unfolds a change's lines.
    pub(super) fn chat_fold_change(&mut self, turn: usize, change: usize) -> Effect {
        let Some(change) = self.state.chat.as_mut().and_then(|v| v.turns.get_mut(turn)).and_then(|t| t.changes.get_mut(change)).filter(|c| c.folds()) else { return Effect::default() };
        change.open = Some(!change.shows_lines());
        Effect { repaint: true, ..Effect::default() }
    }

    /// How the newest changes stand, by their places.
    #[cfg(any(test, feature = "test-support"))]
    pub fn chat_changes_for_test(&self) -> Vec<(String, changes::State)> { self.state.chat_changed().map_or_else(Vec::new, |(_, t)| t.changes.iter().map(|c| (c.place(&t.changes), c.state)).collect()) }
}
