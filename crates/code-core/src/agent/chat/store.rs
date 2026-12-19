//! The project's conversations on disk, so that they outlive Lenz: a file each, in a private folder of Lenz's own state,
//! never in the project. A file is two lines of JSON: what the list shows, then the turns. One thread of its own reads
//! and writes them in the order asked, so a deletion comes after the saves before it; it starts with the first request.
//! A Lineage's or Sketch's card keeps what its view said in words, and a Lineage's its canvas, both without the values of a
//! Recording. A canvas is written once, with the turn that drew it last.
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use serde::{Deserialize, Serialize};

use super::changes::Change;
use super::{Card, CardKind, ChatView, Cite, Kept, MAX_MESSAGE_BYTES, MAX_TURNS, Reference, Status, Turn, rows};
use crate::agent::canvas::{Canvas, Drawn, TRACE};

/// Another version's file is neither listed nor written over.
const VERSION: u32 = 1;
/// The longest first line, read for every conversation when the list opens.
const HEADER_BYTES: u64 = 4 << 10;
/// Characters of the title kept in it: in JSON each takes at most six bytes.
const TITLE: usize = 200;
/// The most text of a turn's changes that is kept. An answer names at most 64 KB of it; the rest is the lines around.
const CHANGES_BYTES: usize = 256 << 10;
/// The canvases of a chat: 16 of 1 MB, and its traces.
const CANVAS_BYTES: usize = 32 << 20;
/// The longest file: every turn with the longest question and answer, at six bytes a character, and as much again for
/// what else a turn says; then its changes; then the canvases.
const FILE_BYTES: u64 = (MAX_TURNS * ((lenz_agent::result::answer::MAX_CHARS + MAX_MESSAGE_BYTES) * 2 + CHANGES_BYTES) * 6 + CANVAS_BYTES) as u64;

/// What the list shows of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Header {
    v: u32,
    title: String,
    /// When something was last asked or answered in it, in seconds since the epoch.
    used: u64,
    /// Another one each time it is written: a window that finds another than its own writes a file of its own.
    stamp: u64,
}

/// Only the version, read first: another version's header may not parse as this one's.
#[derive(Deserialize)]
struct Versioned { v: u32 }

/// A conversation on disk, as the list names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past {
    /// Its number in this session, given when it was listed: the conversation has it once it is open.
    pub id: u64,
    pub file: PathBuf,
    pub title: String,
    pub used: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ended { Done, Failed(String), Cancelled }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedCard {
    kind: CardKind,
    title: String,
    notes: Vec<(String, bool)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words: Option<String>,
    #[serde(default, skip_serializing_if = "Document::is_none")]
    canvas: Document,
}

/// A canvas a turn drew, whole with the last turn that did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedCanvas {
    name: String,
    #[serde(default, skip_serializing_if = "Document::is_none")]
    canvas: Document,
}

/// A canvas document in a chat's file. One that this Lenz cannot draw has no `canvas`: it does not take the chat with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Document {
    canvas: Option<Arc<Canvas>>,
    /// The document as it stood there, where a later Lenz wrote more in it than this one reads. It is written back so.
    whole: Option<Arc<serde_json::Value>>,
}

impl Document {
    fn is_none(&self) -> bool { self.canvas.is_none() && self.whole.is_none() }
}

impl Serialize for Document {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.whole { Some(whole) => whole.serialize(s), None => self.canvas.as_deref().serialize(s) }
    }
}

impl<'de> Deserialize<'de> for Document {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Document, D::Error> {
        let whole = serde_json::Value::deserialize(d)?;
        let canvas = Canvas::deserialize(&whole).ok().filter(Canvas::sound).map(Arc::new);
        let all = canvas.as_deref().is_some_and(|canvas| serde_json::to_value(canvas).is_ok_and(|read| read == whole));
        Ok(Document { canvas, whole: (!all).then(|| Arc::new(whole)) })
    }
}

/// A turn as it is kept. What it was sent with and the log of its run are not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedTurn {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    references: Vec<Reference>,
    ended: Ended,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cites: Vec<Cite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(default)]
    sent: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    drawn: Vec<SavedCanvas>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    card: Option<SavedCard>,
}

impl SavedTurn {
    /// The turns of `view`. `open`: its open Lineages and Sketches as they would be kept if they closed now.
    pub(crate) fn all(view: &ChatView, open: &[(Card, Option<Kept>)]) -> Vec<SavedTurn> {
        view.turns.iter().enumerate().map(|(n, turn)| {
            let whole = |name: &str| turn.whole.iter().find(|w| w.0 == name).map(|w| w.1.clone());
            let canvas = |name: &str| {
                if view.turns.iter().skip(n + 1).any(|t| t.drawn.iter().any(|d| d == name)) { return Document::default(); }
                Document { canvas: view.canvas(name).map(|c| c.view.canvas().clone()), whole: whole(name) }
            };
            let Some(card) = &turn.card else {
                return SavedTurn { drawn: turn.drawn.iter().map(|name| SavedCanvas { name: name.clone(), canvas: canvas(name) }).collect(), ..SavedTurn::of(turn) };
            };
            let key = (card.kind, card.view);
            let (card, words, kept) = match open.iter().find(|(now, _)| (now.kind, now.view) == key) {
                Some((now, kept)) => (now, kept.as_ref().and_then(Kept::told), kept.as_ref()),
                None => (card, turn.words.clone(), view.kept.iter().find(|k| k.key() == key)),
            };
            let canvas = match kept.and_then(Kept::canvas) {
                Some(canvas) => Document { canvas: Some(canvas), whole: None },
                None => turn.drawn.first().map(|name| canvas(name)).unwrap_or_default(),
            };
            let canvas = Document { whole: turn.whole.first().map(|w| w.1.clone()), ..canvas };
            SavedTurn { card: Some(SavedCard { kind: card.kind, title: card.title.clone(), notes: card.notes.clone(), words, canvas }), ..SavedTurn::of(turn) }
        }).collect()
    }

    /// A turn but for its card and its canvases. A question still running is kept as cancelled: should Lenz end before
    /// its answer, that is what it was.
    fn of(turn: &Turn) -> SavedTurn {
        SavedTurn {
            question: turn.question.clone(),
            references: turn.references.clone(),
            ended: match &turn.status { Status::Done => Ended::Done, Status::Failed(why) => Ended::Failed(why.clone()), _ => Ended::Cancelled },
            answer: turn.answer.clone(),
            cites: turn.cites.clone(),
            changes: if turn.changes.iter().map(Change::bytes).sum::<usize>() <= CHANGES_BYTES { turn.changes.clone() } else { Vec::new() },
            report: turn.report.clone(),
            agent: turn.agent.clone(),
            sent: turn.sent,
            drawn: Vec::new(),
            card: None,
        }
    }

    /// The turn to show again, without a number, as the `n`th; its canvases go to `canvases`. A card has no view to open:
    /// those are numbered from 1. One with a canvas opens that.
    fn turn(self, n: usize, canvases: &mut Vec<Drawn>) -> Turn {
        let mut turn = Turn::new(0, self.question, self.references);
        turn.status = match self.ended { Ended::Done => Status::Done, Ended::Failed(why) => Status::Failed(why), Ended::Cancelled => Status::Cancelled };
        turn.blocks = self.answer.as_deref().map(rows::blocks).unwrap_or_default();
        (turn.answer, turn.cites, turn.changes, turn.report, turn.agent, turn.sent) = (self.answer, self.cites, self.changes, self.report, self.agent, self.sent);
        if let Some(c) = self.card {
            let name = format!("{TRACE}{n}");
            turn.whole.extend(c.canvas.whole.map(|whole| (name.clone(), whole)));
            let trace = c.canvas.canvas.and_then(|canvas| Drawn::kept(name, canvas));
            turn.card = Some(Card { kind: c.kind, view: 0, title: c.title, notes: c.notes, live: Vec::new(), reopens: trace.is_some() });
            turn.words = c.words;
            turn.drawn = trace.iter().map(|t| t.name.clone()).collect();
            canvases.extend(trace);
        }
        for SavedCanvas { name, canvas } in self.drawn {
            turn.whole.extend(canvas.whole.map(|whole| (name.clone(), whole)));
            canvases.extend(canvas.canvas.and_then(|canvas| Drawn::kept(name.clone(), canvas)));
            turn.drawn.push(name);
        }
        turn
    }
}

/// A conversation that was read.
#[derive(Debug)]
pub struct Loaded { pub used: u64, pub turns: Vec<Turn>, pub canvases: Vec<Drawn> }

/// A conversation to write.
pub(crate) struct Saved {
    pub title: String,
    pub used: u64,
    pub turns: Vec<SavedTurn>,
}

/// What the thread is asked.
pub(crate) enum Job {
    /// The conversations in `folder` but those open in this session, which are `open`.
    List { seq: u64, folder: PathBuf, open: Vec<u64> },
    /// The one in `file`, which is `id` from now on.
    Load { id: u64, file: PathBuf },
    /// Conversation `id` as it is now: in its file, or in a new one of `folder`.
    Save { id: u64, folder: PathBuf, saved: Saved },
    /// Deletes the conversations `open` in this session, and those in `files`.
    Delete { open: Vec<u64>, files: Vec<PathBuf> },
    #[cfg(any(test, feature = "test-support"))]
    Flush(mpsc::Sender<()>),
}

/// What it answers.
pub enum DiskEvent {
    /// Each conversation's file, title and time, the one used last first.
    Listed { seq: u64, found: Vec<(PathBuf, String, u64)> },
    Loaded { id: u64, result: Result<Loaded, String> },
    /// Something could not be written or deleted.
    Failed(String),
}

/// The thread. Dropped, it finishes what it was asked.
pub(crate) struct Disk {
    tx: Option<mpsc::Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Disk {
    pub(crate) fn new(tell: impl Fn(DiskEvent) + Send + 'static) -> Disk {
        let (tx, rx) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new().name("chat-disk".into()).spawn(move || {
            let mut files = Files::new();
            while let Ok(job) = rx.recv() {
                match job {
                    Job::List { seq, folder, open } => {
                        files.retain(|id, _| open.contains(id));
                        tell(DiskEvent::Listed { seq, found: list(&folder, &files) });
                    }
                    Job::Load { id, file } => {
                        let result = load(&file).map(|(header, loaded)| {
                            files.insert(id, File { path: file, stamp: header.stamp });
                            loaded
                        });
                        tell(DiskEvent::Loaded { id, result });
                    }
                    Job::Save { id, folder, saved } => if let Err(why) = save(&mut files, id, &folder, saved) { tell(DiskEvent::Failed(format!("The chat could not be saved: {why}"))); },
                    Job::Delete { open, files: past } => {
                        let gone = open.iter().filter_map(|id| files.remove(id)).map(|f| f.path).chain(past);
                        let failed: Vec<_> = gone.filter_map(|path| std::fs::remove_file(path).err()).filter(|e| e.kind() != std::io::ErrorKind::NotFound).collect();
                        if let Some(why) = failed.first() { tell(DiskEvent::Failed(format!("{} of the deleted chats could not be removed from disk: {why}", failed.len()))); }
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    Job::Flush(done) => { let _ = done.send(()); }
                }
            }
        }).ok();
        Disk { tx: Some(tx), thread }
    }

    /// Whether the thread is there to do it.
    pub(crate) fn ask(&self, job: Job) -> bool { self.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok()) }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

/// The file of an open conversation, and the stamp it was read or written with.
struct File { path: PathBuf, stamp: u64 }

type Files = HashMap<u64, File>;

/// A number nothing else has: the hasher's keys are the system's random ones.
fn random() -> u64 { std::collections::hash_map::RandomState::new().build_hasher().finish() }

/// The first line of `file`; None when there is no such file.
fn header(file: &Path) -> Result<Option<Header>, String> {
    match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) if !m.is_file() => return Err("not a regular file".into()),
        Ok(_) => {}
    }
    let mut line = Vec::new();
    let opened = std::fs::File::open(file).map_err(|e| e.to_string())?;
    std::io::BufReader::with_capacity(HEADER_BYTES as usize, opened.take(HEADER_BYTES)).read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
    parse_header(&line).map(Some)
}

fn parse_header(line: &[u8]) -> Result<Header, String> {
    let versioned: Versioned = serde_json::from_slice(line).map_err(|_| "it is not a chat of Lenz")?;
    if versioned.v != VERSION { return Err("another version of Lenz wrote it".into()); }
    serde_json::from_slice(line).map_err(|_| "it is not a chat of Lenz".into())
}

/// The conversations in `folder` but the `open` ones. A file that is no conversation of this version is passed over.
fn list(folder: &Path, open: &Files) -> Vec<(PathBuf, String, u64)> {
    // shortcut: every conversation the project ever had is listed, none is ever dropped; page them once one has thousands.
    let mut found: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json") && !open.values().any(|f| f.path == *path))
        .filter_map(|path| header(&path).ok().flatten().map(|h| (path, h.title, h.used))).collect();
    found.sort_by(|a, b| (b.2, &a.0).cmp(&(a.2, &b.0)));
    found
}

fn load(file: &Path) -> Result<(Header, Loaded), String> {
    let Some(header) = header(file)? else { return Err("it is no longer there".into()) };
    let mut bytes = Vec::new();
    std::fs::File::open(file).and_then(|f| f.take(FILE_BYTES + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > FILE_BYTES { return Err(too_long()); }
    let turns = bytes.splitn(2, |b| *b == b'\n').nth(1).unwrap_or_default();
    let turns: Vec<SavedTurn> = serde_json::from_slice(turns).map_err(|_| "its turns cannot be read")?;
    let (older, mut canvases) = (turns.len().saturating_sub(MAX_TURNS), Vec::new());
    let turns = turns.into_iter().enumerate().skip(older).map(|(n, turn)| turn.turn(n, &mut canvases)).collect();
    let used = header.used;
    Ok((header, Loaded { used, turns, canvases }))
}

fn too_long() -> String { format!("it is longer than {} MB", FILE_BYTES >> 20) }

fn save(files: &mut Files, id: u64, folder: &Path, saved: Saved) -> Result<(), String> {
    let own = files.get(&id).and_then(|f| match header(&f.path) {
        // Deleted in another window, but open here: it is kept again.
        Ok(None) => Some(f.path.clone()),
        // shortcut: two windows that write it in the same moment can still lose one's turn; lock the file if that shows.
        Ok(Some(h)) if h.stamp == f.stamp => Some(f.path.clone()),
        // Another window wrote it since: both keep their turns, each in a file of its own.
        _ => None,
    });
    let path = own.unwrap_or_else(|| folder.join(format!("{:016x}.json", random())));
    let header = Header { v: VERSION, title: saved.title.chars().take(TITLE).collect(), used: saved.used, stamp: random() };
    let mut bytes = serde_json::to_vec(&header).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    serde_json::to_writer(&mut bytes, &saved.turns).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > FILE_BYTES { return Err(too_long()); }
    crate::places::try_write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    files.insert(id, File { path, stamp: header.stamp });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::canvas::{Asks, MAX_CANVASES};
    use lenz_agent::result::answer::{Answer, MAX_CHARS};

    fn answered(question: &str, answer: &str) -> Turn {
        let mut turn = Turn::new(7, question.into(), vec![Reference::Folder("lib".into()), Reference::Lines { file: "cart.rb".into(), start: 3, end: 9 }]);
        turn.show(Answer { text: answer.into(), cites: Vec::new() });
        turn.cites = vec![Cite { file: "cart.rb".into(), start: 3, end: 4 }];
        (turn.sent, turn.report, turn.agent) = (true, Some("Done in 2 s".into()), Some("local · qwen".into()));
        turn
    }

    fn saved(title: &str, used: u64, turns: &[Turn]) -> Saved { of(title, used, &ChatView { turns: turns.to_vec(), ..ChatView::new() }) }

    fn of(title: &str, used: u64, view: &ChatView) -> Saved { Saved { title: title.into(), used, turns: SavedTurn::all(view, &[]) } }

    /// A drawing of one stop after the other, whose first says `text`.
    fn drawn(name: &str, text: &str) -> Drawn {
        let node = |id: &str| serde_json::json!({ "id": id, "title": id, "text": text, "at": { "file": "cart.rb", "lines": [3, 4] } });
        let canvas: Canvas = serde_json::from_value(serde_json::json!({ "title": format!("How {name} works"), "nodes": [node("a"), node("b")], "edges": [{ "from": "a", "to": "b" }] })).unwrap();
        Drawn::kept(name.into(), Arc::new(canvas)).unwrap()
    }

    /// A chat whose turns drew a and b, then a again, with a trace from before a restart.
    fn chat() -> ChatView {
        let mut view = ChatView { turns: vec![answered("Draw a and b", "Look."), answered("Draw a again", "Look."), answered("Why?", "So.")], ..ChatView::new() };
        (view.turns[0].drawn, view.turns[1].drawn) = (vec!["a".into(), "b".into()], vec!["a".into()]);
        view.turns.push(Turn { drawn: vec!["trace:7".into()], words: Some("Lineage: Where did qty come from?".into()), ..Turn::card(Card { kind: CardKind::Lineage, view: 4, title: "Where did qty come from?".into(), notes: vec![], live: vec![], reopens: true }) });
        view.canvases = vec![drawn("a", "A."), drawn("b", "B."), drawn("trace:7", "T.")];
        view
    }

    /// The file of [`chat`], its turns changed by `change`.
    fn kept(folder: &Path, change: impl FnOnce(&mut serde_json::Value)) -> PathBuf {
        let mut files = Files::new();
        save(&mut files, 1, folder, of("Draw a and b", 5, &chat())).unwrap();
        let path = files[&1].path.clone();
        let text = std::fs::read_to_string(&path).unwrap();
        let (header, turns) = text.split_once('\n').unwrap();
        let mut turns = serde_json::from_str(turns).unwrap();
        change(&mut turns);
        std::fs::write(&path, format!("{header}\n{turns}")).unwrap();
        path
    }

    fn names(view: &Loaded) -> Vec<&str> { view.canvases.iter().map(|c| c.name.as_str()).collect() }

    #[test]
    fn a_canvas_is_written_once_with_the_turn_that_drew_it_last() {
        let d = tempfile::tempdir().unwrap();
        let path = kept(d.path(), |turns| {
            let has = |turn: &serde_json::Value| turn["drawn"].as_array().map(|all| all.iter().map(|c| (c["name"].as_str().unwrap().to_owned(), c.get("canvas").is_some())).collect::<Vec<_>>());
            assert_eq!(turns.as_array().unwrap().iter().map(has).collect::<Vec<_>>(), [Some(vec![("a".into(), false), ("b".into(), true)]), Some(vec![("a".into(), true)]), None, None]);
            assert_eq!(turns[3]["card"]["canvas"]["title"], "How trace:7 works");
        });
        let back = load(&path).unwrap().1;
        assert_eq!(names(&back), ["b", "a", "trace:3"], "a trace is named by its turn");
        assert_eq!(back.turns.iter().map(|t| t.drawn.join(" ")).collect::<Vec<_>>(), ["a b", "a", "", "trace:3"]);
        assert_eq!(back.canvases[1].view.canvas(), chat().canvases[0].view.canvas());
        assert!(back.turns[3].card.as_ref().unwrap().reopens && back.canvases.iter().all(|c| c.asks == Asks::Soon));
    }

    /// What a file's turn was before there were canvases.
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct OlderTurn {
        #[serde(default)]
        question: String,
        #[serde(default)]
        references: Vec<Reference>,
        ended: Ended,
        #[serde(default)]
        answer: Option<String>,
        #[serde(default)]
        cites: Vec<Cite>,
        #[serde(default)]
        changes: Vec<Change>,
        #[serde(default)]
        report: Option<String>,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        sent: bool,
        #[serde(default)]
        card: Option<OlderCard>,
    }

    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct OlderCard {
        kind: CardKind,
        title: String,
        notes: Vec<(String, bool)>,
        #[serde(default)]
        words: Option<String>,
    }

    #[test]
    fn an_older_lenz_reads_a_chat_with_canvases() {
        let d = tempfile::tempdir().unwrap();
        let text = std::fs::read_to_string(kept(d.path(), |_| ())).unwrap();
        let (header, turns) = text.split_once('\n').unwrap();
        assert!(turns.contains("How a works") && turns.contains("How trace:7 works"));
        assert_eq!(serde_json::from_str::<Header>(header).unwrap().v, 1);
        let turns: Vec<OlderTurn> = serde_json::from_str(turns).unwrap();
        assert_eq!(turns.iter().map(|t| (t.question.as_str(), t.answer.as_deref())).collect::<Vec<_>>(), [("Draw a and b", Some("Look.")), ("Draw a again", Some("Look.")), ("Why?", Some("So.")), ("", None)]);
        assert_eq!(turns[3].card.as_ref().unwrap().words.as_deref(), Some("Lineage: Where did qty come from?"));
    }

    #[test]
    fn a_chat_kept_before_canvases_opens() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("old.json");
        std::fs::write(&file, r#"{"v":1,"title":"Why to_i?","used":50,"stamp":7}
[{"question":"Why to_i?","ended":"done","answer":"It is cast.","sent":true},{"ended":"done","card":{"kind":"lineage","title":"Where did qty come from?","notes":[["4 steps",false]],"words":"Lineage: Where did qty come from?"}}]"#).unwrap();
        let (_, back) = load(&file).unwrap();
        assert_eq!((back.used, back.turns.len(), back.canvases.len()), (50, 2, 0));
        let card = back.turns[1].card.as_ref().unwrap();
        assert_eq!((card.reopens, card.notes.len(), back.turns[1].words.is_some()), (false, 1, true), "it has no view to open");
    }

    #[test]
    fn a_broken_canvas_costs_only_itself() {
        type Break = fn(&mut serde_json::Value);
        let broken: [(&str, Break); 5] = [
            ("no document", |c| *c = serde_json::json!(7)),
            ("stops that are none", |c| c["nodes"] = serde_json::json!("a, b")),
            ("a later version", |c| c["version"] = serde_json::json!(2)),
            ("a way to nowhere", |c| c["edges"][0]["to"] = serde_json::json!("gone")),
            ("a place at line 0", |c| c["nodes"][0]["at"]["lines"] = serde_json::json!([0, 2])),
        ];
        for (what, change) in broken {
            let d = tempfile::tempdir().unwrap();
            let back = load(&kept(d.path(), |turns| change(&mut turns[1]["drawn"][0]["canvas"]))).unwrap().1;
            assert_eq!(names(&back), ["b", "trace:3"], "{what}");
            let view = ChatView { turns: back.turns, canvases: back.canvases, ..ChatView::new() };
            let rows: Vec<_> = rows::transcript(&view, &[], 60).into_iter().filter(|r| r.text.contains("Open")).map(|r| r.text.trim().to_owned()).collect();
            assert!(rows.len() == 2 && rows[0].contains("How b works"), "{what}: {rows:?}");

            let back = load(&kept(d.path(), |turns| change(&mut turns[3]["card"]["canvas"]))).unwrap().1;
            let card = back.turns[3].card.as_ref().unwrap();
            assert_eq!((names(&back), card.reopens, back.turns[3].words.is_some()), (vec!["b", "a"], false, true), "{what}");
        }
    }

    /// A later Lenz wrote it: saved by this one, it must still be there for that.
    #[test]
    fn what_this_lenz_cannot_read_of_a_canvas_is_saved_again_as_it_stood() {
        type Newer = fn(&mut serde_json::Value);
        let newer: [(&str, Newer); 4] = [
            ("a later version", |c| c["version"] = serde_json::json!(2)),
            ("a shape of its own", |c| c["shape"] = serde_json::json!("wheel")),
            ("a new field", |c| c["mood"] = serde_json::json!({"hue": 3})),
            ("a new field of a stop", |c| c["nodes"][0]["pinned"] = serde_json::json!(true)),
        ];
        for (what, change) in newer {
            let d = tempfile::tempdir().unwrap();
            let file = kept(d.path(), |turns| { change(&mut turns[1]["drawn"][0]["canvas"]); change(&mut turns[3]["card"]["canvas"]); });
            let turns = |file: &Path| -> serde_json::Value { serde_json::from_str(std::fs::read_to_string(file).unwrap().split_once('\n').unwrap().1).unwrap() };
            let (was, (header, back)) = (turns(&file), load(&file).unwrap());
            let mut files = Files::from([(1, File { path: file.clone(), stamp: header.stamp })]);
            let view = ChatView { turns: back.turns, canvases: back.canvases, ..ChatView::new() };
            save(&mut files, 1, d.path(), Saved { title: "t".into(), used: 1, turns: SavedTurn::all(&view, &[]) }).unwrap();
            let now = turns(&files[&1].path);
            assert_eq!((&now[1]["drawn"][0], &now[3]["card"]["canvas"]), (&was[1]["drawn"][0], &was[3]["card"]["canvas"]), "{what}");
        }
    }

    fn titles(folder: &Path, open: &Files) -> Vec<String> { list(folder, open).into_iter().map(|f| f.1).collect() }

    #[test]
    fn a_conversation_comes_back_as_it_was_and_its_running_question_as_cancelled() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("chats/key");
        let card = Turn { words: Some("Lineage: Where did qty come from?".into()), ..Turn::card(Card { kind: CardKind::Lineage, view: 4, title: "Where did qty come from?".into(), notes: vec![("4 steps".into(), false)], live: vec![0], reopens: true }) };
        let failed = Turn { status: Status::Failed("It stopped".into()), ..Turn::new(8, "And then?".into(), Vec::new()) };
        let running = Turn { status: Status::Asking { agent: "local".into() }, sent: true, ..Turn::new(9, "Now?".into(), Vec::new()) };
        let turns = [answered("Why to_i?", "It is **cast**."), card, failed, running];
        let mut files = Files::new();
        save(&mut files, 1, &folder, saved("Why to_i?", 50, &turns)).unwrap();
        let (header, back) = load(&files[&1].path).unwrap();
        assert_eq!((header.title.as_str(), header.used), ("Why to_i?", 50));
        let back = back.turns;
        assert_eq!(back[0], Turn { request: 0, wait: back[0].wait.clone(), ..turns[0].clone() }, "with its answer laid out");
        assert!(!back[0].blocks.is_empty());
        let c = back[1].card.clone().unwrap();
        assert_eq!((c.view, c.live, c.reopens, back[1].words.as_deref()), (0, vec![], false, Some("Lineage: Where did qty come from?")), "it has no view to open");
        assert_eq!((back[2].status.clone(), back[3].status.clone(), back[3].sent), (Status::Failed("It stopped".into()), Status::Cancelled, true));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&files[&1].path), mode(&folder)), (0o600, 0o700));
        }
    }

    #[test]
    fn the_longest_conversation_can_be_read_back() {
        let d = tempfile::tempdir().unwrap();
        // A control character takes the most bytes in JSON.
        let mut view = ChatView { turns: (0..MAX_TURNS).map(|_| answered(&"\u{1}".repeat(MAX_MESSAGE_BYTES), &"\u{1}".repeat(MAX_CHARS))).collect(), ..ChatView::new() };
        // The most canvases, each as long as an Agent can draw it.
        let longest = "x".repeat(lenz_agent::result::canvas::MAX_BYTES / 2);
        view.canvases = (0..MAX_CANVASES).map(|n| drawn(&n.to_string(), &longest)).collect();
        view.turns[0].drawn = view.canvases.iter().map(|c| c.name.clone()).collect();
        let mut files = Files::new();
        save(&mut files, 1, d.path(), of(&"\u{1}".repeat(5_000), 1, &view)).unwrap();
        let (header, back) = load(&files[&1].path).unwrap();
        assert_eq!((back.turns.len(), back.canvases.len(), back.turns[59].answer.as_ref().map(String::len)), (MAX_TURNS, MAX_CANVASES, Some(MAX_CHARS)));
        assert_eq!(header.title.len(), TITLE);
    }

    #[test]
    fn the_list_has_the_last_used_first_without_the_open_ones_or_files_it_cannot_read() {
        let d = tempfile::tempdir().unwrap();
        assert!(list(&d.path().join("none"), &Files::new()).is_empty());
        let mut files = Files::new();
        for (id, title, used) in [(1, "old", 10), (2, "new", 30), (3, "open", 40)] { save(&mut files, id, d.path(), saved(title, used, &[answered("q", "a")])).unwrap(); }
        std::fs::write(d.path().join("v2.json"), "{\"v\":2,\"name\":\"later\"}\n[]").unwrap();
        std::fs::write(d.path().join("broken.json"), "{").unwrap();
        std::fs::write(d.path().join("endless.json"), "x".repeat(100_000)).unwrap();
        std::fs::write(d.path().join("note.txt"), "{}").unwrap();
        std::fs::create_dir(d.path().join("folder.json")).unwrap();
        files.retain(|id, _| *id == 3);
        assert_eq!(titles(d.path(), &files), ["new", "old"]);
        assert_eq!(load(&d.path().join("v2.json")).unwrap_err(), "another version of Lenz wrote it");
        assert!(load(&d.path().join("broken.json")).is_err() && load(&d.path().join("folder.json")).is_err());
    }

    #[test]
    fn two_windows_with_the_same_conversation_both_keep_their_turns() {
        let d = tempfile::tempdir().unwrap();
        let (mut here, mut there) = (Files::new(), Files::new());
        save(&mut here, 1, d.path(), saved("asked", 10, &[answered("q", "a")])).unwrap();
        let path = here[&1].path.clone();
        there.insert(5, File { path: path.clone(), stamp: load(&path).unwrap().0.stamp });
        save(&mut there, 5, d.path(), saved("there", 20, &[answered("q", "a"), answered("there", "b")])).unwrap();
        save(&mut here, 1, d.path(), saved("here", 30, &[answered("q", "a"), answered("here", "c")])).unwrap();
        assert_eq!(titles(d.path(), &Files::new()), ["here", "there"]);
        // Each goes on in its own file.
        save(&mut here, 1, d.path(), saved("here again", 40, &[answered("q", "a")])).unwrap();
        assert_eq!(titles(d.path(), &Files::new()), ["here again", "there"]);
        // Deleted in the other window, it is kept again here.
        std::fs::remove_file(&here[&1].path).unwrap();
        save(&mut here, 1, d.path(), saved("here still", 50, &[answered("q", "a")])).unwrap();
        assert_eq!(titles(d.path(), &Files::new()), ["here still", "there"]);
    }

    #[test]
    fn what_is_asked_is_done_in_order_and_a_failure_is_told() {
        let d = tempfile::tempdir().unwrap();
        let (tell, told) = mpsc::channel();
        let disk = Disk::new(move |event| { let _ = tell.send(event); });
        let folder = d.path().join("chats");
        disk.ask(Job::Save { id: 1, folder: folder.clone(), saved: saved("one", 1, &[answered("q", "a")]) });
        disk.ask(Job::Save { id: 2, folder: folder.clone(), saved: saved("two", 2, &[answered("q", "a")]) });
        disk.ask(Job::Delete { open: vec![1], files: vec![folder.join("gone.json")] });
        disk.ask(Job::List { seq: 4, folder: folder.clone(), open: vec![] });
        assert!(matches!(told.recv().unwrap(), DiskEvent::Listed { seq: 4, found } if found.iter().map(|f| f.1.as_str()).eq(["two"])));
        std::fs::write(d.path().join("file"), "").unwrap();
        disk.ask(Job::Save { id: 3, folder: d.path().join("file"), saved: saved("three", 3, &[]) });
        assert!(matches!(told.recv().unwrap(), DiskEvent::Failed(why) if why.starts_with("The chat could not be saved: ")));
        // Dropped, it finishes first.
        disk.ask(Job::Save { id: 4, folder: folder.clone(), saved: saved("four", 4, &[answered("q", "a")]) });
        drop(disk);
        assert_eq!(titles(&folder, &Files::new()), ["four", "two"]);
    }
}
