//! What the chat shows, the same in both adapters: the conversation's turns (the question, what was attached, the
//! Agent's progress and its checked answer with the lines it cites), the references attached to the next question
//! and the composer's text. Adapters draw it; only the session changes it. What an answer changes goes into drafts,
//! one change at a time or all at once, and never to disk ([`changes`]).
use lenz_agent::ask::Said;
use lenz_agent::result::Lines;
use lenz_agent::result::answer::Answer;
use lenz_content::field_edit;

use super::canvas::{Canvas, Drawn};
use super::context::Wanted;
use super::lineage::LineageView;
use super::sketch::SketchView;

pub mod changes;
pub mod list;
pub mod mention;
pub mod rows;
pub mod select;
pub mod store;

pub use super::lineage::{Status, MAX_LOG};

/// Turns a conversation keeps; the oldest goes when another is asked.
pub const MAX_TURNS: usize = 60;
/// References one question attaches, at most.
pub const MAX_REFERENCES: usize = 12;
/// The longest message, in bytes: with the earlier turns it must fit a command line for a command-line agent.
pub const MAX_MESSAGE_BYTES: usize = 8_000;
/// File names a folder reference lists, at most.
pub const MAX_FOLDER_FILES: usize = 40;

/// Code the user attached to a question, by its path in the project (`/` separators).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reference {
    File(String),
    /// A folder, without a trailing `/`; the project folder itself is empty.
    Folder(String),
    /// Lines `start..=end` of a file, counted from 1.
    Lines { file: String, start: u32, end: u32 },
}

fn name(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path) }

fn span(start: u32, end: u32) -> String { if start == end { start.to_string() } else { format!("{start}–{end}") } }

impl Reference {
    /// Its path in the project.
    pub fn path(&self) -> &str {
        match self { Reference::File(path) | Reference::Folder(path) | Reference::Lines { file: path, .. } => path }
    }

    /// As a chip names it: `cart.rb`, `cart.rb:3–9`, `models/`.
    pub fn label(&self) -> String {
        match self {
            Reference::File(path) => name(path).to_owned(),
            Reference::Folder(path) if path.is_empty() => "the project".into(),
            Reference::Folder(path) => format!("{}/", name(path)),
            Reference::Lines { file, start, end } => format!("{}:{}", name(file), span(*start, *end)),
        }
    }

    /// With its whole path: `app/cart.rb`, `app/cart.rb:3–9`, `app/models/`.
    pub fn full(&self) -> String {
        match self {
            Reference::File(path) => path.clone(),
            Reference::Folder(path) => format!("{path}/"),
            Reference::Lines { file, start, end } => format!("{file}:{}", span(*start, *end)),
        }
    }

    /// In full, for the question and the first-send confirmation: `app/cart.rb`, `lines 3–9 of app/cart.rb`,
    /// `the folder app/`.
    pub fn described(&self) -> String {
        match self {
            Reference::File(path) => path.clone(),
            Reference::Folder(path) if path.is_empty() => "the whole project".into(),
            Reference::Folder(path) => format!("the folder {path}/"),
            Reference::Lines { file, start, end } if start == end => format!("line {start} of {file}"),
            Reference::Lines { file, start, end } => format!("lines {start}–{end} of {file}"),
        }
    }

    /// The project's files a folder reference names: those under it, in the project's order.
    pub fn folder_files<'a>(folder: &str, files: &'a [std::sync::Arc<str>]) -> Vec<&'a str> {
        files.iter().map(|f| &**f).filter(|f| folder.is_empty() || f.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))).collect()
    }
}

impl super::Workspace {
    /// What `references` send, in their order: a line naming each for the question, and an excerpt for each file or
    /// lines, which only an Agent without tools is given: one that `explores` reads what it needs. The Context Pack
    /// shortens a whole file that does not fit; `caret` is the line it keeps around in the last reference, the editor's
    /// file. A folder never sends its files' text, and their names only to an Agent that cannot list them. Nothing is
    /// read here.
    pub fn attach(&self, references: &[Reference], caret: Option<u32>, explores: bool) -> (Vec<Wanted>, Vec<String>) {
        let mut wanted = Vec::new();
        let mut named = Vec::new();
        for (n, reference) in references.iter().enumerate() {
            let focus = caret.filter(|_| n + 1 == references.len());
            match reference {
                Reference::File(file) => wanted.push(Wanted { file: file.clone(), lines: Lines { start: 1, end: u32::MAX }, why: "attached".into(), focus }),
                Reference::Lines { file, start, end } => wanted.push(Wanted { file: file.clone(), lines: Lines { start: *start, end: *end }, why: "attached".into(), focus: None }),
                Reference::Folder(folder) => {
                    let files = Reference::folder_files(folder, self.files());
                    let mut line = format!("{} ({})", reference.described(), self::files(files.len()));
                    if !explores { line.push_str(&format!(": {}", files.iter().take(MAX_FOLDER_FILES).copied().collect::<Vec<_>>().join(", "))); }
                    if !explores && files.len() > MAX_FOLDER_FILES { line.push_str(&format!(" and {} more", files.len() - MAX_FOLDER_FILES)); }
                    named.push(line);
                    continue;
                }
            }
            named.push(match focus {
                Some(line) if matches!(reference, Reference::File(_)) => format!("{}, open in the editor with the caret on line {line}", reference.described()),
                _ => reference.described(),
            });
        }
        (wanted, named)
    }
}

/// `1 file`, `42 files`.
pub(crate) fn files(n: usize) -> String { format!("{n} file{}", if n == 1 { "" } else { "s" }) }

/// A reference in the composer's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    pub reference: Reference,
    /// It follows the active editor (its file, or its selected lines) until removed.
    pub follows: bool,
}

/// Lines an answer cites, checked against the project when the answer was accepted.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cite {
    pub file: String,
    pub start: u32,
    pub end: u32,
}

impl Cite {
    /// As a chip names it: `cart.rb:3–9`.
    pub fn label(&self) -> String { format!("{}:{}", name(&self.file), span(self.start, self.end)) }
}

/// Which view a card stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind { Lineage, Sketch }

impl CardKind {
    pub fn label(self) -> &'static str {
        match self { CardKind::Lineage => "Lineage", CardKind::Sketch => "Sketch" }
    }

    /// What the control that goes to the view shows.
    pub fn open_label(self) -> &'static str {
        match self { CardKind::Lineage => "Open Lineage", CardKind::Sketch => "Open Sketch" }
    }

    /// The view such a card is of.
    pub(crate) fn result(self, view: u64) -> crate::tabs::ResultOf {
        match self { CardKind::Lineage => crate::tabs::ResultOf::Trace(view), CardKind::Sketch => crate::tabs::ResultOf::Sketch(view) }
    }
}

/// A Lineage or a Sketch asked while there was a chat: what was asked and how it went. While its view is open the
/// panes read the card from that view; what is kept here is what a closed one showed last.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Card {
    pub kind: CardKind,
    /// The view's request, or a Sketch's id: a later view never has it again.
    pub view: u64,
    /// `Where did qty come from?`, `cost for speed = EXPRESS`.
    pub title: String,
    /// How it went, a line each; `true` marks a failure.
    pub notes: Vec<(String, bool)>,
    /// Which notes say what an Agent does now, by index; none once the view is gone.
    pub live: Vec<usize>,
    /// Its view is gone and the chat keeps it ([`ChatView::kept`]): the card opens it again.
    pub reopens: bool,
}

impl Card {
    pub(crate) fn lineage(v: &LineageView) -> Card {
        Card { kind: CardKind::Lineage, view: v.request, title: v.title(), notes: vec![(v.status_text(), matches!(v.status, Status::Failed(_)))], live: if v.status.works() { vec![0] } else { Vec::new() }, reopens: false }
    }

    pub(crate) fn sketch(v: &SketchView) -> Card {
        Card { kind: CardKind::Sketch, view: v.id, title: v.title(), notes: v.status_lines(), live: (0..v.runs.len()).filter(|&n| v.runs[n].status.works()).collect(), reopens: false }
    }
}

/// A Lineage or a Sketch as it was when it closed or another took its place: its card opens it again without asking
/// the Agent.
#[derive(Clone, Debug)]
pub(crate) enum Kept { Lineage(Box<LineageView>), Sketch(Box<SketchView>) }

impl Kept {
    /// None before the Lineage has an answer.
    pub(crate) fn lineage(v: &LineageView) -> Option<Kept> {
        v.graph.as_ref()?;
        Some(Kept::Lineage(Box::new(LineageView { recording_note: None, ..v.clone() })))
    }

    /// Its answered Cases; None before there is one.
    pub(crate) fn sketch(v: &SketchView) -> Option<Kept> {
        let mut v = v.clone();
        v.runs.retain(|r| r.sketch.is_some());
        if v.runs.is_empty() { return None; }
        if v.runs.len() < 2 { (v.comparing, v.comparison) = (false, None); }
        Some(Kept::Sketch(Box::new(v)))
    }

    pub(crate) fn card(&self) -> Card {
        Card { reopens: true, ..match self { Kept::Lineage(v) => Card::lineage(v), Kept::Sketch(v) => Card::sketch(v) } }
    }

    /// What it shows in words, as it was when it closed and without the values of a Recording.
    pub(crate) fn told(&self) -> Option<String> { match self { Kept::Lineage(v) => v.told(false), Kept::Sketch(v) => v.told() } }

    /// A trace as a canvas, with the Agent's examples for values.
    pub(crate) fn canvas(&self) -> Option<std::sync::Arc<Canvas>> { match self { Kept::Lineage(v) => Some(v.canvas.as_ref()?.canvas().clone()), Kept::Sketch(_) => None } }

    /// The card it belongs to: its kind and view.
    pub(crate) fn key(&self) -> (CardKind, u64) {
        match self { Kept::Lineage(v) => (CardKind::Lineage, v.request), Kept::Sketch(v) => (CardKind::Sketch, v.id) }
    }
}

/// One question and what came of it, or the card of a Lineage or Sketch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub request: u64,
    pub question: String,
    /// What was attached when it was asked.
    pub references: Vec<Reference>,
    pub status: Status,
    /// What Lenz and the Agent did, newest last.
    pub log: Vec<String>,
    /// What it does now and for how long, while it runs.
    pub wait: super::wait::Wait,
    /// The checked answer, in Markdown, and its pieces as the panes lay them out.
    pub answer: Option<String>,
    pub blocks: Vec<rows::Block>,
    pub cites: Vec<Cite>,
    /// What the Agent proposed to change, file by file.
    pub changes: Vec<changes::Change>,
    /// The canvases it drew, by name, in [`ChatView::canvases`]; a trace's card from before a restart has its one there.
    pub drawn: Vec<String>,
    /// Those documents of them that a later Lenz wrote more in than this one reads, by name, as they stood in the chat's file.
    pub(crate) whole: Vec<(String, std::sync::Arc<serde_json::Value>)>,
    /// How the run ended and what it used.
    pub report: Option<String>,
    /// The Agent and model that answered: `local · qwen`.
    pub agent: Option<String>,
    /// Earlier turns the question could not replay within the Agent's budget, the oldest.
    pub left_out: usize,
    /// What it did replay: earlier questions, and Lineages and Sketches shown between them.
    pub replayed: (usize, usize),
    /// The question went to the Agent. One that failed before, or whose confirmation was declined, never did, and no
    /// later question replays it.
    pub sent: bool,
    /// What of the code an Agent without tools is sent did not go whole: `big.rb lines 140–160 (shortened)`, `not a.rb lines 1–9 (no room)`.
    pub trimmed: Vec<String>,
    /// Set, the turn is a card: no question of the chat's, and nothing is sent for it. A later question replays what
    /// its view shows.
    pub card: Option<Card>,
    /// What the card's view said when it closed ([`Kept::told`]): all a later question has of one from before a restart.
    pub words: Option<String>,
}

impl Turn {
    pub fn new(request: u64, question: String, references: Vec<Reference>) -> Turn {
        Turn { request, question, references, status: Status::Preparing, log: Vec::new(), wait: Default::default(), answer: None, blocks: Vec::new(), cites: Vec::new(), changes: Vec::new(), drawn: Vec::new(), whole: Vec::new(), report: None, agent: None, left_out: 0, replayed: (0, 0), sent: false, trimmed: Vec::new(), card: None, words: None }
    }

    /// The turn that keeps `card` in the conversation.
    pub fn card(card: Card) -> Turn { Turn { status: Status::Done, card: Some(card), ..Turn::new(0, String::new(), Vec::new()) } }

    /// Takes in what the run reported: a finished step is kept as a line.
    pub fn progress(&mut self, p: &lenz_agent::run::Progress) {
        self.wait.saw(p);
        if let Some(step) = p.step() { self.note(step); }
    }

    pub fn note(&mut self, line: String) {
        if self.log.len() == MAX_LOG { self.log.remove(0); }
        self.log.push(line);
    }

    pub fn show(&mut self, answer: Answer) {
        self.cites = answer.cites.into_iter().map(|c| Cite { file: c.anchor.file, start: c.anchor.start, end: c.anchor.end }).collect();
        self.blocks = rows::blocks(&answer.text);
        self.answer = Some(answer.text);
        self.status = Status::Done;
    }

    /// What of its code such an Agent was not given whole, in a line; None when nothing was left out.
    pub fn sent_in_part(&self) -> Option<String> {
        (!self.trimmed.is_empty()).then(|| format!("Sent in part: {}", self.trimmed.join(", ")))
    }

    /// The line under the question while there is no answer: `Gathering the code…`, `Asking local…`, the failure.
    pub fn status_text(&self) -> String {
        match &self.status {
            Status::Preparing | Status::Asking { .. } => self.wait.line(&self.status).unwrap_or_default(),
            Status::Confirming => "Waiting for your answer before anything is sent".into(),
            Status::Done => self.report.clone().unwrap_or_default(),
            Status::Failed(why) => why.clone(),
            Status::Cancelled => "Cancelled: no answer".into(),
        }
    }
}

/// What a card keeps of its view, in `words`: a row saying which, then its steps or lines.
fn then(words: &str) -> String {
    let (first, rest) = words.split_once('\n').unwrap_or((words, ""));
    format!("{first} (as it was then: the code may have changed since)\n{rest}")
}

/// A conversation and its composer.
#[derive(Clone, Debug, Default)]
pub struct ChatView {
    /// Its number in this session: what it asks goes to an Agent process of its own. The first conversation is 0, also
    /// before the chat was opened.
    pub id: u64,
    /// Stops its running question's work.
    pub(crate) cancel: lenz_agent::tools::Cancel,
    /// Its question ended while another conversation was shown.
    pub news: bool,
    /// When something was last asked or answered in it, in seconds since the epoch.
    pub used: u64,
    pub turns: Vec<Turn>,
    /// The closed views the turns' cards open again, the last closed last: no longer than their cards.
    pub(crate) kept: Vec<Kept>,
    /// The canvases its Agents drew, each as it was drawn last, for as long as a turn shows it.
    pub canvases: Vec<Drawn>,
    /// References the user attached; they stay for the next question until removed.
    pub pinned: Vec<Reference>,
    /// Its answers' changes are applied as they come; else the user applies them. Not kept across a restart.
    pub at_once: bool,
    /// Whether the active editor's file or selection is attached too.
    pub follow: bool,
    /// The composer's text and caret.
    pub draft: String,
    pub cursor: field_edit::Cursor,
    /// The files an `@word` of it offers, as last asked for: see [`ChatView::mention`].
    pub(crate) mention: Option<mention::Mention>,
    /// What is selected of the transcript: see [`select::Selection`].
    pub selection: Option<select::Selection>,
    /// Whether the pane shows; hidden, the conversation is kept.
    pub shown: bool,
}

impl ChatView {
    pub fn new() -> ChatView { ChatView { follow: true, shown: true, ..ChatView::default() } }

    /// What the conversation is called: its first question's first line, else what it first looked at, else what is typed.
    pub fn title(&self) -> String {
        let of = |t: &Turn| t.card.as_ref().map_or_else(|| t.question.clone(), |c| format!("{}: {}", c.kind.label(), c.title));
        let text = self.turns.iter().find(|t| t.card.is_none()).or(self.turns.first()).map_or_else(|| self.draft.clone(), of);
        let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("New chat");
        rows::visible(line.trim()).into_owned()
    }

    /// Nothing was asked in it and nothing is typed: there is nothing to go back to.
    pub fn blank(&self) -> bool { self.turns.is_empty() && self.draft.trim().is_empty() }

    /// The turn the Agent is answering: the newest question, whatever cards came after it.
    pub fn running(&self) -> Option<&Turn> { self.turns.iter().rev().find(|t| t.card.is_none()).filter(|t| t.status.running()) }

    /// The question asked as `request`. A card is no question: its view numbers its own requests.
    pub fn turn(&self, request: u64) -> Option<&Turn> { self.turns.iter().find(|t| t.card.is_none() && t.request == request) }

    pub fn turn_mut(&mut self, request: u64) -> Option<&mut Turn> { self.turns.iter_mut().find(|t| t.card.is_none() && t.request == request) }

    /// Whether the card of the view `view` of `kind` is here.
    pub fn has_card(&self, kind: CardKind, view: u64) -> bool { self.turns.iter().filter_map(|t| t.card.as_ref()).any(|c| c.kind == kind && c.view == view) }

    /// Before its view goes: the card says what it showed last, and opens what is `kept` of it.
    pub(crate) fn keep(&mut self, card: Card, kept: Option<Kept>) {
        let Some(turn) = self.turns.iter_mut().rev().find(|t| t.card.as_ref().is_some_and(|c| c.kind == card.kind && c.view == card.view)) else { return };
        (turn.card, turn.words) = (Some(Card { live: Vec::new(), ..card }), kept.as_ref().and_then(Kept::told));
        self.kept.extend(kept);
    }

    pub fn canvas(&self, name: &str) -> Option<&Drawn> { self.canvases.iter().find(|c| c.name == name) }

    /// Keeps what the question asked as `request` drew, in the place of an older canvas of that name.
    pub(crate) fn draw(&mut self, request: u64, drawn: Drawn) {
        let Some(turn) = self.turn_mut(request) else { return };
        if !turn.drawn.contains(&drawn.name) { turn.drawn.push(drawn.name.clone()); }
        match self.canvases.iter_mut().find(|c| c.name == drawn.name) { Some(old) => old.again(drawn), None => self.canvases.push(drawn) }
    }

    pub fn has_cards(&self) -> bool { self.turns.iter().any(|t| t.card.is_some()) }

    /// The turns before the newest question that went to the Agent, as that question replays them; `shown` puts the
    /// view of a card in words, else it is told what the card keeps of one from before a restart.
    pub fn earlier(&self, shown: impl Fn(CardKind, u64) -> Option<String>) -> Vec<Said<'_>> {
        let before = self.turns.iter().rposition(|t| t.card.is_none()).unwrap_or(0);
        self.turns.iter().take(before).filter_map(|t| match &t.card {
            Some(card) => shown(card.kind, card.view).or_else(|| t.words.as_deref().map(then)).map(Said::Shown),
            None => t.sent.then(|| Said::Turn { number: t.request, question: &t.question, answer: t.answer.as_deref(), drew: self.drew(t) }),
        }).collect()
    }

    /// The canvases of `turn`, as a later question tells of them.
    fn drew(&self, turn: &Turn) -> Vec<String> {
        turn.drawn.iter().filter_map(|name| self.canvas(name)).map(|c| format!("[You drew the canvas \"{}\": {}, {}.]", c.name, c.view.canvas().title, c.stops())).collect()
    }

    pub fn push(&mut self, turn: Turn) {
        if self.turns.len() == MAX_TURNS {
            let gone = self.turns.remove(0);
            if let Some(card) = gone.card { self.kept.retain(|k| k.key() != (card.kind, card.view)); }
            self.canvases.retain(|c| !gone.drawn.contains(&c.name) || self.turns.iter().any(|t| t.drawn.contains(&c.name)));
        }
        self.turns.push(turn);
        self.used = crate::recovery::now();
    }

    /// How the conversation goes, for the list.
    pub(crate) fn going(&self) -> list::Going {
        match self.running() {
            Some(turn) if turn.status == Status::Confirming => list::Going::Asks,
            Some(turn) => list::Going::Works(turn.status_text()),
            None if self.news => list::Going::News { answered: self.turns.iter().rev().find(|t| t.card.is_none()).is_some_and(|t| t.answer.is_some()) },
            None => list::Going::Rests,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_name_themselves_for_chips_and_in_full() {
        let lines = Reference::Lines { file: "app/models/cart.rb".into(), start: 3, end: 9 };
        assert_eq!((lines.label().as_str(), lines.described().as_str(), lines.path()), ("cart.rb:3–9", "lines 3–9 of app/models/cart.rb", "app/models/cart.rb"));
        let line = Reference::Lines { file: "cart.rb".into(), start: 4, end: 4 };
        assert_eq!((line.label().as_str(), line.described().as_str()), ("cart.rb:4", "line 4 of cart.rb"));
        let file = Reference::File("app/cart.rb".into());
        assert_eq!((file.label().as_str(), file.described().as_str()), ("cart.rb", "app/cart.rb"));
        let folder = Reference::Folder("app/models".into());
        assert_eq!((folder.label().as_str(), folder.described().as_str()), ("models/", "the folder app/models/"));
        assert_eq!((Reference::Folder(String::new()).label().as_str(), Reference::Folder(String::new()).described().as_str()), ("the project", "the whole project"));
        assert_eq!(Cite { file: "app/cart.rb".into(), start: 2, end: 2 }.label(), "cart.rb:2");
    }

    #[test]
    fn a_folder_reference_lists_only_what_is_under_it() {
        let files: Vec<std::sync::Arc<str>> = ["app/a.rb", "app/models/b.rb", "apple/c.rb", "d.rb"].into_iter().map(Into::into).collect();
        assert_eq!(Reference::folder_files("app", &files), ["app/a.rb", "app/models/b.rb"], "a sibling that starts alike is not inside");
        assert_eq!(Reference::folder_files("", &files).len(), 4);
        assert!(Reference::folder_files("app/a.rb", &files).is_empty());
    }

    #[test]
    fn attached_references_become_excerpts_and_a_folder_only_its_file_names() {
        let files: Vec<std::sync::Arc<str>> = (0..MAX_FOLDER_FILES + 2).map(|n| format!("app/f{n:02}.rb").into()).chain(["cart.rb".into()]).collect();
        let workspace = crate::agent::Workspace::new("/nowhere".into(), files.into(), Vec::new());
        let references = [Reference::Lines { file: "app/f00.rb".into(), start: 2, end: 3 }, Reference::Folder("app".into()), Reference::File("cart.rb".into())];
        let (wanted, named) = workspace.attach(&references, Some(7), false);
        assert_eq!(wanted, [
            Wanted { file: "app/f00.rb".into(), lines: Lines { start: 2, end: 3 }, why: "attached".into(), focus: None },
            Wanted { file: "cart.rb".into(), lines: Lines { start: 1, end: u32::MAX }, why: "attached".into(), focus: Some(7) },
        ]);
        assert_eq!(named[0], "lines 2–3 of app/f00.rb");
        assert!(named[1].starts_with("the folder app/ (42 files): app/f00.rb, app/f01.rb, ") && named[1].ends_with("app/f39.rb and 2 more"), "{}", named[1]);
        assert_eq!(named[2], "cart.rb, open in the editor with the caret on line 7");
        // One with tools lists the folder itself.
        assert_eq!(workspace.attach(&references, Some(7), true).1[1], "the folder app/ (42 files)");
        // The caret belongs to the last reference only, and only to a whole file.
        assert!(workspace.attach(&references[..2], Some(7), false).0.iter().all(|w| w.focus.is_none()));
        assert!(workspace.attach(&references, None, false).0.iter().all(|w| w.focus.is_none()));
    }

    #[test]
    fn a_canvas_goes_with_the_last_turn_that_drew_it() {
        let mut view = ChatView::new();
        let of = |name: &str| Drawn { name: name.into(), checked: Default::default(), asks: crate::agent::canvas::Asks::Done, view: crate::agent::canvas::CanvasView::new(Default::default(), Default::default(), Default::default()) };
        for n in 0..MAX_TURNS as u64 { view.push(Turn::new(n, format!("q{n}"), Vec::new())); }
        for (turn, name) in [(0, "a"), (0, "b"), (1, "a")] { view.draw(turn, of(name)); }
        view.push(Turn::new(60, "more".into(), Vec::new()));
        assert_eq!(view.canvases.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a"]);
        view.push(Turn::new(61, "more".into(), Vec::new()));
        assert!(view.canvases.is_empty());
    }

    #[test]
    fn a_conversation_keeps_its_newest_turns_and_replays_all_but_the_last() {
        let mut view = ChatView::new();
        assert!(view.follow && view.shown && view.running().is_none());
        for n in 0..=MAX_TURNS as u64 {
            let mut turn = Turn::new(n, format!("q{n}"), Vec::new());
            turn.sent = true;
            turn.show(Answer { text: format!("a{n}"), cites: Vec::new() });
            view.push(turn);
        }
        assert_eq!((view.turns.len(), view.turns[0].question.as_str()), (MAX_TURNS, "q1"));
        let earlier = view.earlier(|_, _| None);
        assert_eq!(earlier.len(), MAX_TURNS - 1);
        assert_eq!(earlier[0], Said::Turn { number: 1, question: "q1", answer: Some("a1"), drew: vec![] });
        view.push(Turn::new(99, "now".into(), Vec::new()));
        assert_eq!(view.running().map(|t| t.request), Some(99));
        assert_eq!(view.turns.last().unwrap().status_text(), "Gathering the code…");
        // A question that never went (99) is not replayed by the one after it.
        view.push(Turn::new(100, "then".into(), Vec::new()));
        assert_eq!(view.earlier(|_, _| None).last(), Some(&Said::Turn { number: 60, question: "q60", answer: Some("a60"), drew: vec![] }));
        let turn = view.turns.last_mut().unwrap();
        assert_eq!(turn.sent_in_part(), None);
        turn.trimmed = vec!["big.rb lines 4–9 (shortened)".into(), "not a.rb lines 1–3 (no room)".into()];
        assert_eq!(turn.sent_in_part().as_deref(), Some("Sent in part: big.rb lines 4–9 (shortened), not a.rb lines 1–3 (no room)"));
    }
}
