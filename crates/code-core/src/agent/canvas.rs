//! A canvas Claude Code drew as Lenz shows it, for the window and the terminal alike: where its stops and lines go
//! ([`lines`]), what the user has opened, hidden and come to ([`CanvasView`]), and what stands where in a given width
//! ([`chart`]). The document itself, and what the project confirms of it, are in [`lenz_agent::canvas`].
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

pub use lenz_agent::canvas::Canvas;
pub use lenz_agent::canvas::Change;
use lenz_agent::canvas::{Checked, Drawing, EdgeKind, Evidence, Kind, Node, Shape, Stage};
use lenz_agent::anchor::{Fresh, Snapshot};
use lenz_content::highlight::Capture;
use lenz_content::wrap;

pub use crate::tabs::CanvasId;

pub mod chart;
pub mod hues;
pub mod lines;
pub mod map;
pub mod page;
#[cfg(test)]
mod tests;

use lines::{End, Layout, MAX_LANES, Way};

/// The moves along a canvas's stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    First,
    Back,
    Next,
    Last,
}

/// Doubtful ways an agent is told of at once.
const MAX_DOUBTS: usize = 5;
/// Canvases a window keeps.
pub const MAX_CANVASES: usize = 16;
/// A name of so many letters tells less than the stop itself.
const LONG: usize = 40;
/// No line of code has room for more letters of a value at its end.
const WIDEST: usize = 1000;

/// A drawing Claude made, laid out in each of its states and checked on the worker that took it, and what the user did with it.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub id: CanvasId,
    /// The document, with every state.
    whole: Arc<Canvas>,
    checked: Checked,
    /// By node of the document: the files of these are gone.
    gone: HashSet<usize>,
    /// By node of the document, where its changed lines were when another state took the place of the one it shows in.
    kept: HashMap<usize, [u32; 2]>,
    stages: Vec<Staged>,
    pub view: CanvasView,
}

/// One state of a drawing, ready to show.
#[derive(Clone, Debug)]
struct Staged {
    canvas: Arc<Canvas>,
    layout: Layout,
    nodes: Vec<usize>,
    changes: Vec<Change>,
    ways: Vec<Option<usize>>,
    /// The colours it had when it showed last.
    paints: Paints,
}

impl Staged {
    fn of(whole: &Canvas, state: usize) -> Result<Staged, String> {
        let Stage { canvas, nodes, changes, ways } = whole.stage(state);
        let place = || if whole.states.len() < 2 { String::new() } else { format!(" in {}", whole.states.get(state).map_or("", |s| &s.id)) };
        if canvas.shape == Shape::Map && canvas.nodes.len() > map::MAX_STOPS {
            return Err(format!("it has {} stops{}, and a map holds at most {}; draw what belongs together as one stop, or two canvases", canvas.nodes.len(), place(), map::MAX_STOPS));
        }
        let layout = Layout::of(&canvas);
        if layout.wide > MAX_LANES {
            return Err(format!("it needs {} lines side by side{}, and a reader can follow {MAX_LANES}; leave out side ways or draw two canvases", layout.wide, place()));
        }
        Ok(Staged { canvas: Arc::new(canvas), layout, nodes, changes, ways, paints: Paints::default() })
    }

    /// Its marks, from what is known of the document.
    fn marks(&self, checked: &Checked, gone: &HashSet<usize>) -> Marks {
        let mut marks = marks(&self.canvas, &checked.part(&self.nodes, &self.ways));
        marks.planned = self.ways.iter().map(Option::is_none).collect();
        for (stop, (change, node)) in marks.stops.iter_mut().zip(self.changes.iter().zip(&self.nodes)) {
            stop.change = *change;
            if stop.here == Here::Changed && gone.contains(node) { stop.here = Here::Gone; }
        }
        marks
    }
}

impl Drawn {
    /// Takes `drawing`, or says why it cannot be shown.
    pub fn take(drawing: Drawing, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Drawn, String> {
        let Drawing { id, canvas: whole } = drawing;
        let now = Staged::of(&whole, 0)?;
        let checked = whole.checked(snapshot, evidence);
        let view = CanvasView::new(now.canvas.clone(), now.layout.clone(), now.marks(&checked, &HashSet::new()));
        let mut stages = vec![now];
        for state in 1..whole.states.len() { stages.push(Staged::of(&whole, state)?); }
        let mut drawn = Drawn { id: CanvasId(id), whole: Arc::new(whole), checked, gone: HashSet::new(), kept: HashMap::new(), stages, view };
        drawn.view.elsewhere = drawn.elsewhere(0);
        Ok(drawn)
    }

    /// The document, with every state.
    pub fn whole(&self) -> &Canvas { &self.whole }

    /// Drawn again under its name: what the user did with it stays, in the state they are in where there still is one.
    pub fn again(&mut self, new: Drawn) {
        let was = self.whole.states.get(self.view.state).map(|s| &s.id);
        let state = new.whole.states.iter().take(new.stages.len()).position(|s| Some(&s.id) == was).unwrap_or(0);
        Drawn { whole: self.whole, checked: self.checked, gone: self.gone, kept: self.kept, stages: self.stages, .. } = new;
        self.enter(state);
        let there = |id: &String| self.whole.nodes.iter().any(|n| n.id == *id);
        self.view.away.open.retain(there);
        self.view.away.hidden.retain(there);
    }

    /// Shows another state: the user stays on their stop, and what they opened and hid stays so. False when that one shows, or
    /// there is none.
    pub fn show(&mut self, state: usize) -> bool {
        if state == self.view.state || state >= self.stages.len() { return false; }
        if let Some(left) = self.stages.get_mut(self.view.state) {
            left.paints = std::mem::take(&mut self.view.paints).found();
            self.kept.extend(self.view.kept.iter().filter_map(|(i, at)| Some((*left.nodes.get(*i)?, *at))));
        }
        self.enter(state);
        true
    }

    fn enter(&mut self, state: usize) {
        let elsewhere = self.elsewhere(state);
        let Some(stage) = self.stages.get_mut(state) else { return };
        let marks = stage.marks(&self.checked, &self.gone);
        self.view.redraw(stage.canvas.clone(), stage.layout.clone(), marks);
        (self.view.state, self.view.elsewhere, self.view.paints) = (state, elsewhere, std::mem::take(&mut stage.paints));
        for (i, at) in &mut self.view.kept { if let Some(was) = stage.nodes.get(*i).and_then(|node| self.kept.get(node)) { *at = *was; } }
    }

    /// The stops that are not in that state, by their ids.
    fn elsewhere(&self, state: usize) -> Vec<String> {
        let here = self.stages.get(state).map_or(&[][..], |stage| &stage.nodes);
        self.whole.nodes.iter().enumerate().filter(|(i, _)| !here.contains(i)).map(|(_, n)| n.id.clone()).collect()
    }

    /// Checks the stops in the files `touched` names against the code as it is now. False when that changes nothing of what shows.
    pub fn check(&mut self, touched: &dyn Fn(&str) -> bool, code: &dyn Snapshot) -> bool {
        self.whole.refresh(&mut self.checked, touched, code);
        let stale = |i: usize| self.checked.fresh.get(i).copied().flatten() == Some(Fresh::Stale);
        self.gone = self.whole.nodes.iter().enumerate().filter(|(i, n)| stale(*i) && n.at.as_ref().is_some_and(|at| code.text(&at.file).is_none())).map(|(i, _)| i).collect();
        let Some(stage) = self.stages.get(self.view.state) else { return false };
        let changed = self.view.mark(stage.marks(&self.checked, &self.gone));
        self.view.want_code();
        changed
    }

    /// What the agent is told of it; `doubts` are the ways to look at again ([`Canvas::doubts`]).
    pub fn shown(&self, doubts: &[String]) -> String {
        let files: HashSet<&str> = self.view.canvas.nodes.iter().filter_map(|n| n.at.as_ref()).map(|at| at.file.as_str()).collect();
        let of = match files.len() { 0 => String::new(), 1 => " in 1 file".into(), n => format!(" in {n} files") };
        let states = match self.view.states().as_slice() { [] => String::new(), all @ [first, ..] => format!(", in the states {}; the user sees {first} first", all.join(" and ")) };
        format!("Shown in Lenz: {}{of}{states}.{}Show again under the same id to change it.", self.count(), self.confirmed(doubts))
    }

    /// `6 steps`, or stops on a map, without those that only say how another one ends, and the states there are.
    pub fn steps(&self) -> String { [self.count(), self.view.states().join(" and ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ") }

    /// What the user is shown first calls them: steps of a Walkthrough, stops of a map, notes where no way leads.
    fn count(&self) -> String {
        let (n, what) = (self.view.rows(), if self.view.canvas.edges.is_empty() { "note" } else if self.view.canvas.shape == Shape::Map { "stop" } else { "step" });
        format!("{n} {what}{}", if n == 1 { "" } else { "s" })
    }

    /// What the project confirms of it, and what it lacks, with a space or a line's end around it: of the code as it is.
    fn confirmed(&self, doubts: &[String]) -> String {
        let now = self.stages.first().map_or_else(Marks::default, |now| now.marks(&self.checked, &self.gone));
        let count = |all: &[bool]| all.iter().filter(|is| **is).count();
        let (solid, runs, ways) = (count(&now.solid), count(&now.runs), now.solid.len());
        let hollow = ways - solid - runs;
        // As the canvas draws them: solid, thin where no call is needed, hollow where Lenz cannot confirm it.
        let thin = match runs { 0 => String::new(), 1 => "; 1 more runs on in one function or goes back to the one that called, as it should".into(),
            _ => format!("; {runs} more run on in one function or go back to the one that called, as they should") };
        let confirms = match ways {
            0 => String::new(),
            _ if solid == ways => " Lenz finds every call in the code.".into(),
            _ if !doubts.is_empty() => format!(" Lenz finds the call in the code for {solid} of {ways} ways{thin}.{} It finds no call for these. Look at each line once more, then correct it or leave \
it: Lenz cannot see a call through a variable, an event or a framework.", match hollow.saturating_sub(doubts.len()) {
                0 => String::new(), 1 => " It cannot tell where one more leads.".into(), n => format!(" It cannot tell where {n} more lead."),
            }),
            _ if hollow == 0 => format!(" Lenz finds the call in the code for {solid} of {ways} ways{thin}."),
            _ if hollow == 1 => format!(" Lenz finds the call in the code for {solid} of {ways} ways{thin}. It cannot tell where the other one leads, so it is drawn hollow."),
            _ => format!(" Lenz finds the call in the code for {solid} of {ways} ways{thin}. It cannot tell where the other {hollow} lead, so they are drawn hollow."),
        };
        // An outcome has no code; of the other stops most should lead to theirs.
        let stops = || self.view.canvas.nodes.iter().filter(|n| n.kind != Kind::Note);
        let (all, linked) = (stops().count(), stops().filter(|n| n.at.is_some() || n.code.is_some()).count());
        let links = if linked * 2 < all { format!(" Only {linked} of {all} stops say where their code is: give the others `at`, so that the user can go there.") } else { String::new() };
        let mut named: Vec<String> = if solid == ways { Vec::new() } else { doubts.iter().take(MAX_DOUBTS).map(|way| format!("- {way}\n")).collect() };
        if !named.is_empty() && doubts.len() > MAX_DOUBTS { named.push(format!("- and {} more\n", doubts.len() - MAX_DOUBTS)); }
        let list = if named.is_empty() { " ".into() } else { format!("\n{}", named.concat()) };
        confirms + &links + &list
    }
}

/// Whether the code a stop points at is still there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Here {
    Same,
    Moved(u32, u32),
    Changed,
    Gone,
    /// The stop points at no code.
    #[default]
    Nowhere,
}

/// What Lenz adds to a stop: nothing of it is in the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stop {
    pub changes: bool,
    pub value: Option<String>,
    /// The agent says that a run printed the value; else it is an example.
    pub from_run: bool,
    pub here: Here,
    /// What the state that shows makes of it.
    pub change: Change,
}

/// What Lenz knows of a canvas beyond its document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// By edge: the project confirms it.
    pub solid: Vec<bool>,
    /// By edge: not confirmed, and it needs no call: it runs on in one function, or goes back to the one that called.
    pub runs: Vec<bool>,
    /// By edge: it is in none of the code yet.
    pub planned: Vec<bool>,
    /// By node.
    pub stops: Vec<Stop>,
}

/// The marks of a canvas that was drawn: its values are what Claude says.
pub fn marks(canvas: &Canvas, checked: &Checked) -> Marks {
    let here = |(i, node): (usize, &Node)| match (&node.at, checked.fresh.get(i).copied().flatten()) {
        (None, _) => Here::Nowhere,
        (_, Some(Fresh::Moved { start, end })) => Here::Moved(start, end),
        (_, Some(Fresh::Stale)) => Here::Changed,
        _ => Here::Same,
    };
    let value = |node: &Node| match (&node.before, &node.after, &node.value) {
        (Some(before), Some(after), _) => Some(format!("{before} → {after}")),
        (_, _, value) => value.clone(),
    };
    Marks {
        solid: (0..canvas.edges.len()).map(|i| checked.solid.get(i).copied().unwrap_or(false)).collect(),
        runs: (0..canvas.edges.len()).map(|i| checked.runs.get(i).copied().unwrap_or(false)).collect(),
        planned: vec![false; canvas.edges.len()],
        stops: canvas.nodes.iter().enumerate().map(|(i, node)| Stop { changes: node.before.is_some() && node.after.is_some(), value: value(node), from_run: node.from_run, here: here((i, node)), change: Change::Same }).collect(),
    }
}

/// An example value at the end of a line of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// From 1.
    pub line: u32,
    pub row: usize,
    pub text: String,
    pub changed: bool,
    pub from_run: bool,
}

/// A line's colours, in bytes of the line.
pub type LineSpans = Vec<(Range<usize>, Capture)>;

/// A text of a canvas that is coloured as code: a file of the project, or by their row a stop's title, the code it holds or its value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Text { File(String), Title(usize), Code(usize), Value(usize) }

/// The colours of one text: which one, the [`mark_of`] it had then, and by line number the colours.
pub type Painted = (Text, u64, HashMap<u32, LineSpans>);

/// The colours asked for, by the text as it was then; those of a worker that is not done are empty.
#[derive(Clone, Debug, Default)]
pub struct Paints(HashMap<Text, (u64, HashMap<u32, LineSpans>)>);

impl Paints {
    /// The colours of `text`, whose mark is `mark`: empty while a worker is at it, None when they were not asked for.
    pub fn of(&self, text: &Text, mark: u64) -> Option<&HashMap<u32, LineSpans>> { self.0.get(text).filter(|(of, _)| *of == mark).map(|(_, lines)| lines) }

    /// The colours of `text` as it is now are asked for.
    pub fn ask(&mut self, text: Text, mark: u64) { self.0.insert(text, (mark, HashMap::new())); }

    /// Takes the colours of a text; false for one that reads differently now.
    pub fn take(&mut self, (text, mark, lines): Painted) -> bool {
        let Some(asked) = self.0.get_mut(&text).filter(|(of, _)| *of == mark) else { return false };
        asked.1 = lines;
        true
    }

    /// Those a worker has found: the others have to be asked for again.
    fn found(mut self) -> Paints {
        self.0.retain(|_, (_, lines)| !lines.is_empty());
        self
    }
}

/// What tells a text from another one.
pub fn mark_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hash);
    hash.finish()
}

/// The code of an open stop, ready to draw: tabs are spaces, the indentation all lines share is gone, and what would hide
/// or reorder text shows as U+FFFD.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snippet {
    pub row: usize,
    /// The first line's number, and which of them are the stop's own.
    pub first: u32,
    pub own: Range<u32>,
    pub lines: Vec<String>,
    /// By line, its colours.
    pub spans: Vec<LineSpans>,
    /// The agent wrote them: they are in no file.
    pub drawn: bool,
    /// How many spaces of indentation all the lines shared, and lost.
    pub cut: usize,
}

impl Snippet {
    /// `spans` are those of the lines as they are in the file; a line without any has no colours.
    pub fn new(row: usize, first: u32, own: Range<u32>, lines: &[String], spans: &[LineSpans]) -> Snippet {
        let drawn: Vec<(String, Vec<usize>)> = lines.iter().map(|line| lenz_content::display::display_line(line)).collect();
        let shared = drawn.iter().filter(|(text, _)| !text.trim().is_empty()).map(|(text, _)| text.len() - text.trim_start_matches(' ').len()).min().unwrap_or(0);
        let spans = drawn.iter().enumerate().map(|(i, (_, at))| {
            let place = |byte: usize| at.get(byte).or(at.last()).map_or(0, |at| at.saturating_sub(shared));
            spans.get(i).into_iter().flatten().map(|(range, capture)| (place(range.start)..place(range.end), *capture)).filter(|(range, _)| !range.is_empty()).collect()
        }).collect();
        Snippet { row, first, own, lines: drawn.into_iter().map(|(text, _)| text.get(shared..).unwrap_or_default().trim_end().to_owned()).collect(), spans, drawn: false, cut: shared }
    }
}

/// What the user did with stops that are not in the state that shows, by their ids.
#[derive(Clone, Debug, Default)]
struct Away {
    open: HashSet<String>,
    hidden: HashSet<String>,
    /// The stop they were on, and whether they had closed it: there they come back to, unless they go on to another one.
    at: Option<(String, bool)>,
}

/// One canvas and what the user did with it. Stops are told by their row, the one numbering there is: hiding or opening one
/// changes no other's.
#[derive(Clone, Debug)]
pub struct CanvasView {
    canvas: Arc<Canvas>,
    layout: Layout,
    marks: Marks,
    snippets: Vec<Snippet>,
    /// The values of open stops that take several lines.
    values: Vec<Snippet>,
    /// By row, the colours of a title that is code; None for one in words.
    titles: Vec<Option<LineSpans>>,
    paints: Paints,
    /// The code that shows may not be what the open stops need.
    wants: bool,
    /// The stop the user is on; never a hidden one.
    at: usize,
    stepping: bool,
    /// Opened by hand: they stay open when the user moves on.
    open: HashSet<usize>,
    /// The stop the user is on was closed by hand.
    closed: bool,
    hidden: HashSet<usize>,
    /// By node, where the lines are that read differently now.
    kept: HashMap<usize, [u32; 2]>,
    /// Which of its states shows.
    state: usize,
    /// The stops that are only in others, by their ids.
    elsewhere: Vec<String>,
    away: Away,
    generation: u64,
}

/// Where the changed stops of `marks` are: each where it `was`, moved as far as the nearest one of its file that reads as before.
fn kept(canvas: &Canvas, marks: &Marks, was: impl Fn(usize) -> Option<[u32; 2]>) -> HashMap<usize, [u32; 2]> {
    let places = || canvas.nodes.iter().zip(&marks.stops).enumerate().filter_map(|(i, (node, stop))| Some((i, node.at.as_ref()?, stop.here, was(i)?)));
    places().filter(|(_, _, here, _)| *here == Here::Changed).map(|(i, at, _, was)| {
        let still = places().filter(|(_, other, ..)| other.file == at.file).filter_map(|(_, other, here, was)| Some((was[0], match here { Here::Same => other.lines[0], Here::Moved(start, _) => start, _ => return None })));
        let by = still.min_by_key(|(from, _)| from.abs_diff(was[0])).map_or(0, |(from, to)| i64::from(to) - i64::from(from));
        (i, was.map(|line| u32::try_from(i64::from(line) + by).unwrap_or(1).max(1)))
    }).collect()
}

impl CanvasView {
    pub fn new(canvas: Arc<Canvas>, layout: Layout, marks: Marks) -> CanvasView {
        let asked = canvas.asked.as_ref().and_then(|id| layout.order.iter().position(|i| canvas.nodes.get(*i).is_some_and(|n| n.id == *id)));
        let kept = kept(&canvas, &marks, |i| canvas.nodes.get(i)?.at.as_ref().map(|at| at.lines));
        let at = asked.or_else(|| (0..layout.order.len()).min_by_key(|row| layout.turn(*row))).unwrap_or(0);
        CanvasView { kept, canvas, layout, marks, snippets: Vec::new(), values: Vec::new(), titles: Vec::new(), paints: Paints::default(), wants: true, at, stepping: false, open: HashSet::new(), closed: false, hidden: HashSet::new(), state: 0, elsewhere: Vec::new(), away: Away::default(), generation: 0 }
    }

    /// Shows the canvas as it is now. What is open and hidden and where the user is stays, by the stops' ids; from a stop that
    /// is gone the user comes to the nearest one left.
    pub fn redraw(&mut self, canvas: Arc<Canvas>, layout: Layout, marks: Marks) {
        let row_of = |id: &str| layout.order.iter().position(|i| canvas.nodes.get(*i).is_some_and(|n| n.id == id));
        let now = |row: usize| row_of(&self.node(row)?.id);
        // Those that show now by their row, and the others by their id.
        let sort = |rows: &HashSet<usize>, away: &HashSet<String>| {
            let (mut here, mut gone) = (HashSet::new(), HashSet::new());
            for id in rows.iter().filter_map(|row| Some(&self.node(*row)?.id)).chain(away) { match row_of(id) { Some(row) => { here.insert(row); } None => { gone.insert(id.clone()); } } }
            (here, gone)
        };
        let ((open, away_open), (mut hidden, away_hidden)) = (sort(&self.open, &self.away.open), sort(&self.hidden, &self.away.hidden));
        if hidden.len() >= layout.order.len() { hidden.clear(); }
        let stays = now(self.at).is_some();
        let mut near: Vec<usize> = (0..self.rows()).collect();
        near.sort_by_key(|row| (row.abs_diff(self.at), *row));
        let at = near.into_iter().filter_map(now).find(|row| !hidden.contains(row)).or_else(|| (0..layout.order.len()).find(|row| !hidden.contains(row)));
        let back = self.away.at.as_ref().and_then(|(id, closed)| Some((row_of(id).filter(|row| !hidden.contains(row))?, *closed)));
        let (at, closed, left) = match back {
            Some((row, closed)) => (Some(row), closed, None),
            None => (at, self.closed && stays, self.away.at.clone().or_else(|| self.node(self.at).filter(|_| !stays).map(|n| (n.id.clone(), self.closed)))),
        };
        let away = Away { open: away_open, hidden: away_hidden, at: left };
        let kept = kept(&canvas, &marks, |i| canvas.nodes.get(i)?.at.as_ref().map(|at| at.lines));
        *self = CanvasView { kept, canvas, layout, marks, snippets: Vec::new(), values: Vec::new(), titles: Vec::new(), paints: Paints::default(), wants: true, at: at.unwrap_or(0), stepping: self.stepping, open, closed, hidden, state: 0, elsewhere: Vec::new(), away, generation: self.generation + 1 };
    }

    /// The canvas as it is in the state that shows.
    pub fn canvas(&self) -> &Arc<Canvas> { &self.canvas }

    /// What the switch says for each state; nothing for a canvas of the code as it is.
    pub fn states(&self) -> Vec<String> {
        if self.canvas.states.len() < 2 { return Vec::new(); }
        self.canvas.states.iter().map(|s| one_row(s.label.as_ref().unwrap_or(&s.id))).collect()
    }
    pub fn state(&self) -> usize { self.state }
    /// Whether it shows code as it will be.
    pub fn planned(&self) -> bool { self.state > 0 }
    /// Whether it opens as a canvas rather than in the files: a plan, or a map.
    pub fn seen_whole(&self) -> bool { !self.states().is_empty() || self.canvas.shape == lenz_agent::canvas::Shape::Map }

    pub fn marks(&self) -> &Marks { &self.marks }
    pub fn snippets(&self) -> &[Snippet] { &self.snippets }
    pub fn values(&self) -> &[Snippet] { &self.values }

    /// The colours of `row`'s title.
    pub fn title_spans(&self, row: usize) -> &[(Range<usize>, Capture)] { self.titles.get(row).and_then(Option::as_ref).map_or(&[], Vec::as_slice) }

    /// The title of the stop at `row` is code: it reads as code, or its own lines have it word for word.
    pub fn title_is_code(&self, row: usize) -> bool {
        self.node(row).is_some_and(|node| node.kind != Kind::Note) && (chart::is_code(&self.title(row)) || self.titles.get(row).is_some_and(Option::is_some))
    }

    /// A name of [`Self::so_far`] is code, as the title of a stop it is.
    pub fn name_is_code(&self, name: &str) -> bool { (0..self.rows()).any(|row| self.title(row) == name && self.title_is_code(row)) }

    /// Whether the open stops wait for their code ([`Self::fill`]).
    pub fn wants_code(&self) -> bool { self.wants }
    /// The code of a stop may read differently now.
    pub fn want_code(&mut self) { self.wants = true; }

    /// Gives the open stops their code and the lines of their values ([`Self::spread`]), and the titles their colours; false
    /// when that changes nothing. Until a worker has coloured a text again, its lines keep the colours they had.
    pub fn fill(&mut self, mut snippets: Vec<Snippet>, mut values: Vec<Snippet>, titles: Vec<Option<LineSpans>>) -> bool {
        self.wants = false;
        for (had, now) in [(&self.snippets, &mut snippets), (&self.values, &mut values)] {
            for new in now.iter_mut().filter(|s| s.spans.iter().all(Vec::is_empty)) {
                if let Some(old) = had.iter().find(|s| s.row == new.row && s.lines == new.lines) { new.spans.clone_from(&old.spans); }
            }
        }
        if self.snippets == snippets && self.values == values && self.titles == titles { return false; }
        (self.snippets, self.values, self.titles) = (snippets, values, titles);
        self.generation += 1;
        true
    }

    pub fn paints(&self) -> &Paints { &self.paints }

    /// The colours of `text` as it is now are asked for.
    pub fn ask(&mut self, text: Text, mark: u64) { self.paints.ask(text, mark); }

    pub fn paint(&mut self, painted: Painted) { self.wants |= self.paints.take(painted); }

    /// Takes what Lenz knows now; false when it is the same.
    pub fn mark(&mut self, marks: Marks) -> bool {
        if self.marks == marks { return false; }
        self.kept = kept(&self.canvas, &marks, |i| self.place_of(i).map(|(_, start, end)| [start, end]).or_else(|| self.canvas.nodes.get(i)?.at.as_ref().map(|at| at.lines)));
        (self.marks, self.wants) = (marks, true);
        self.generation += 1;
        true
    }

    /// Grows with every change of what shows, so that a chart of it can be kept.
    pub fn generation(&self) -> u64 { self.generation }

    /// How many stops have a row, hidden ones included.
    pub fn rows(&self) -> usize { self.layout.order.len() }
    /// By row, the stop's index in the document.
    pub fn order(&self) -> &[usize] { &self.layout.order }
    pub fn ways(&self) -> &[Way] { &self.layout.ways }
    pub fn ends(&self) -> &[End] { &self.layout.ends }
    pub fn at(&self) -> usize { self.at }
    pub fn stepping(&self) -> bool { self.stepping }
    pub fn hidden(&self) -> usize { self.hidden.len() }
    pub fn is_hidden(&self, row: usize) -> bool { self.hidden.contains(&row) }

    /// The stop the user is on is open unless they closed it, another one only when they opened it.
    pub fn is_open(&self, row: usize) -> bool { row < self.rows() && (self.open.contains(&row) || row == self.at && !self.closed) }

    pub fn node(&self, row: usize) -> Option<&Node> { self.canvas.nodes.get(*self.layout.order.get(row)?) }
    pub fn stop(&self, row: usize) -> Option<&Stop> { self.marks.stops.get(*self.layout.order.get(row)?) }

    /// The stops that show before `row` on the way through all of them, or with `after` those that come after it.
    fn beside(&self, row: usize, after: bool) -> impl Iterator<Item = usize> {
        let at = self.layout.turn(row);
        (0..self.rows()).filter(move |other| !self.hidden.contains(other) && if after { self.layout.turn(*other) > at } else { self.layout.turn(*other) < at })
    }

    /// The nearest stop that shows before `row` and the nearest one after it.
    fn around(&self, row: usize) -> [Option<usize>; 2] {
        let turn = |row: &usize| self.layout.turn(*row);
        [self.beside(row, false).max_by_key(turn), self.beside(row, true).min_by_key(turn)]
    }

    /// Where `step` goes; None at the end of the way.
    pub fn leads(&self, step: Step) -> Option<usize> {
        let turn = |row: &usize| self.layout.turn(*row);
        match step {
            Step::First => self.beside(self.at, false).min_by_key(turn),
            Step::Back => self.around(self.at)[0],
            Step::Next => self.around(self.at)[1],
            Step::Last => self.beside(self.at, true).max_by_key(turn),
        }
    }

    /// Whether no other stop shows.
    pub fn alone(&self) -> bool { self.around(self.at) == [None, None] }

    /// Whether a stop shows that is not on the line of the one the user is on.
    pub fn others(&self) -> bool { (0..self.rows()).any(|row| !self.layout.together(row, self.at) && !self.hidden.contains(&row)) }

    /// Goes on to another shown stop, from which on those after it recede. False at the end of the way.
    pub fn step(&mut self, step: Step) -> bool {
        let Some(to) = self.leads(step) else { return false };
        self.step_to(to);
        true
    }

    /// Goes on to a stop: from then on only the values so far show.
    pub fn step_to(&mut self, row: usize) {
        self.stepping = true;
        self.go(row);
    }

    /// Goes to a stop. False where the user is already, or when it does not show.
    pub fn select(&mut self, row: usize) -> bool {
        let goes = row != self.at && row < self.rows() && !self.hidden.contains(&row);
        if goes { self.go(row); }
        goes
    }

    fn go(&mut self, row: usize) {
        (self.at, self.closed, self.away.at, self.wants) = (row, false, None, true);
        self.generation += 1;
    }

    /// Opens or closes the stop the user is on.
    pub fn toggle(&mut self) {
        let Some(id) = (self.at < self.rows()).then_some(self.at) else { return };
        self.closed = self.is_open(id);
        if self.closed { self.open.remove(&id); } else { self.open.insert(id); }
        self.wants = true;
        self.generation += 1;
    }

    /// Whether every stop that shows is open.
    pub fn all_open(&self) -> bool { (0..self.rows()).all(|row| self.is_hidden(row) || self.is_open(row)) }

    /// What [`Self::expand_all`] does now, for its button.
    pub fn expand_label(&self) -> &'static str { if self.all_open() { "Collapse All" } else { "Expand All" } }

    /// Opens every stop, none of which recedes then, or closes them all when they are open.
    pub fn expand_all(&mut self) {
        let opens = !self.all_open();
        self.open = if opens { (0..self.rows()).collect() } else { HashSet::new() };
        self.away.open = if opens { self.elsewhere.iter().cloned().collect() } else { HashSet::new() };
        if let Some((_, closed)) = &mut self.away.at { *closed = !opens; }
        (self.closed, self.stepping, self.wants) = (!opens, self.stepping && !opens, true);
        self.generation += 1;
    }

    /// Hides the stop the user is on and goes to the next one, or the one before. The last one stays.
    pub fn hide(&mut self) {
        let [before, after] = self.around(self.at);
        let Some(to) = after.or(before) else { return };
        self.hidden.insert(self.at);
        self.go(to);
    }

    /// Hides every stop that is not on the line of the one the user is on.
    pub fn only_line(&mut self) {
        self.hidden.extend((0..self.rows()).filter(|row| !self.layout.together(*row, self.at)));
        self.generation += 1;
    }

    /// Shows every stop again, and none recedes.
    pub fn show_all(&mut self) {
        self.hidden.clear();
        self.away.hidden.clear();
        (self.stepping, self.wants) = (false, true);
        self.generation += 1;
    }

    /// Which stop the user is on, of how many.
    pub fn counted(&self) -> String { format!("{} {} of {}", self.noun(), self.number(self.at), self.rows()) }
    /// A stop's number: where it comes on the way through all of them.
    pub fn number(&self, row: usize) -> usize { (0..self.rows()).filter(|r| self.layout.turn(*r) <= self.layout.turn(row)).count() }
    /// What a stop is called: a note where no way leads, as in the Walkthrough, else a stop.
    pub fn noun(&self) -> &'static str { if self.canvas.edges.is_empty() { "Note" } else { "Stop" } }
    /// How many stops are hidden, in words.
    pub fn hides(&self) -> Option<String> { (!self.hidden.is_empty()).then(|| format!("{} hidden", self.hidden.len())) }

    /// A stop's name on one row; a stop without a title is called by its text.
    pub fn title(&self, row: usize) -> String { self.node(row).map_or_else(String::new, named) }

    /// A stop's value, unless it is an example that is empty or only repeats the stop's name.
    pub fn value(&self, row: usize) -> Option<&str> {
        self.stop(row)?.value.as_deref().filter(|text| !bare(text).is_empty() && bare(text) != bare(&self.title(row)))
    }

    /// A stop's value as it is easiest to read, over as many lines as that takes.
    pub fn in_full(&self, row: usize) -> Option<String> {
        let (value, node) = (self.value(row)?, self.node(row)?);
        let each = |text: &str| super::value::laid_out(&visible(text));
        if let (Some(before), Some(after)) = (&node.before, &node.after) {
            let (before, after) = (each(before), each(after));
            if before.contains('\n') || after.contains('\n') { return Some(format!("{before}\n→ {after}")); }
        }
        Some(each(value))
    }

    /// [`Self::in_full`] where that is more than a line.
    pub fn spread(&self, row: usize) -> Option<String> { self.in_full(row).filter(|text| text.contains('\n')) }

    /// A stop's value under its name. A long name leaves the value alone, and so does a title in words: it is no name of a value.
    fn named_value(&self, row: usize, value: &str) -> String {
        let name = self.title(row);
        if name.chars().count() < LONG && (chart::is_code(&name) || !name.contains(char::is_whitespace)) { format!("{name} = {value}") } else { value.to_owned() }
    }

    /// The value of `line` in `file` ([`Self::chips`]) as a popup shows it: where it comes from, then all of it, in Markdown.
    pub fn told(&self, file: &str, line: u32) -> Option<String> {
        let chip = self.chips(file).into_iter().find(|c| c.line == line)?;
        let text = self.named_value(chip.row, &self.in_full(chip.row)?);
        // Longer than any the value has, so that it cannot end its own block.
        let fence = "`".repeat(text.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
        let language: String = std::path::Path::new(file).extension().and_then(|e| e.to_str()).unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).collect();
        Some(format!("{}\n\n{fence}{language}\n{text}\n{fence}", if chip.from_run { "In a run, the agent says" } else { "For example" }))
    }

    /// The values there are up to the stop the user is on: a row for each name, with its latest value, and a value once, under
    /// the first name that has it. A long name tells less than the stop itself, and is left out. Nothing where it would only
    /// repeat the value beside the stop, and nothing for separate findings, which are no one case.
    pub fn so_far(&self) -> Vec<(String, String)> {
        if self.layout.ways.is_empty() && self.layout.ends.is_empty() { return Vec::new(); }
        let mut known: Vec<(String, String, usize)> = Vec::new();
        for row in (0..self.rows()).take(self.at + 1) {
            let (name, Some(value)) = (self.title(row), self.value(row)) else { continue };
            if name.chars().count() >= LONG { continue; }
            match known.iter_mut().find(|k| k.0 == name) { Some(had) => (had.1, had.2) = (value.to_owned(), row), None => known.push((name, value.to_owned(), row)) }
        }
        let mut seen = HashSet::new();
        known.retain(|k| seen.insert(bare(&k.1)));
        if let [(_, _, row)] = known[..] && row == self.at { return Vec::new(); }
        known.into_iter().map(|(name, value, _)| (name, value)).collect()
    }

    /// Where a stop's code is now: its file, and the first and the last line.
    pub fn place(&self, row: usize) -> Option<(&str, u32, u32)> { self.place_of(*self.layout.order.get(row)?) }

    /// The same for the node at `index` in the document, which may have no row.
    pub fn place_of(&self, index: usize) -> Option<(&str, u32, u32)> {
        let (at, here) = (self.canvas.nodes.get(index)?.at.as_ref()?, self.marks.stops.get(index)?.here);
        let [start, end] = match here { Here::Moved(start, end) => [start, end], Here::Gone | Here::Nowhere => return None, Here::Changed => self.kept.get(&index).copied().unwrap_or(at.lines), Here::Same => at.lines };
        Some((at.file.as_str(), start, end))
    }

    /// Why a stop has no code to go to.
    pub fn code_off(&self, row: usize) -> Option<&'static str> {
        let stop = self.stop(row);
        match stop.map_or(Here::Nowhere, |s| s.here) { Here::Nowhere if stop.is_some_and(|s| s.change == Change::New) => Some("This code is not written yet"), Here::Nowhere => Some("This stop has no code"), Here::Gone => Some("The code of this stop is gone"), _ => None }
    }

    /// The values of the stops in `file`, each at its line: while stepping those up to the stop the user is on. The last stop of
    /// a line tells; one whose code changed tells nothing, and neither does code that is planned.
    pub fn chips(&self, file: &str) -> Vec<Chip> {
        if self.planned() { return Vec::new(); }
        let most = if self.stepping { self.at + 1 } else { self.rows() };
        let mut chips: Vec<Chip> = Vec::new();
        for row in 0..most {
            let (Some(stop), Some((at, line, _))) = (self.stop(row), self.place(row)) else { continue };
            let Some(value) = self.value(row).filter(|_| at == file && stop.here != Here::Changed) else { continue };
            let shown = match value.char_indices().nth(WIDEST) { Some((end, _)) => format!("{}…", one_row(value.get(..end).unwrap_or_default())), None => one_row(value) };
            let text = self.named_value(row, &shown);
            chips.retain(|c| c.line != line);
            chips.push(Chip { line, row, text, changed: stop.changes, from_run: stop.from_run });
        }
        chips.sort_by_key(|c| c.line);
        chips
    }
}

/// A node's name on one row.
pub(super) fn named(node: &Node) -> String { one_row(node.title.as_ref().or(node.text.as_ref()).unwrap_or(&node.id)) }

/// A value without what only makes it easier to read.
fn bare(text: &str) -> String { text.chars().filter(|c| *c != '_' && !c.is_whitespace()).collect() }

/// A step's text as it shows, in paragraphs. Claude writes names in backticks.
pub fn flowed(text: &str) -> String { visible(text.trim()).replace('\t', " ").replace('`', "") }

/// The longest start of `text` that fits, looked for from the front: a text far too long costs no more than what shows of it.
pub fn fitting(text: &str, fits: impl Fn(&str) -> bool) -> &str {
    let start = |end: usize| text.get(..text.floor_char_boundary(end)).unwrap_or(text);
    let (mut least, mut most) = (0, 32);
    while most < text.len() && fits(start(most)) { (least, most) = (most, most * 2); }
    if most >= text.len() { if fits(text) { return text; } most = text.len(); }
    while most - least > 1 { let middle = least + (most - least) / 2; if fits(start(middle)) { least = middle; } else { most = middle; } }
    start(least)
}

/// Text as it shows on one row: what would hide or reorder it as U+FFFD, a line break or a tab as a space.
pub fn one_row(text: &str) -> String { visible(text.trim()).replace(['\n', '\t'], " ") }

/// `text` with every character that hides or reorders text as U+FFFD.
pub(crate) fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    // Most text is plain, and a walkthrough's notes come through here in every frame.
    if text.bytes().all(|b| matches!(b, b'\n' | b'\t' | b' '..=b'~')) { return text.into(); }
    let hidden = |c: char| !matches!(c, '\n' | '\t') && lenz_content::display::hides_text(c);
    if !text.contains(hidden) { return text.into(); }
    text.chars().filter(|&c| c != '\r').map(|c| if hidden(c) { '\u{FFFD}' } else { c }).collect::<String>().into()
}

/// The rows of `text` in `cols` columns.
fn wrapped(text: &str, cols: usize) -> Vec<Range<usize>> {
    let mut from = 0;
    wrap::wrap_starts(text, cols.max(1)).into_iter().chain([text.len()]).map(|to| std::mem::replace(&mut from, to)..to).collect()
}

/// How a value came by a way, in words.
fn edge_label(kind: EdgeKind) -> &'static str {
    match kind { EdgeKind::Passed => "passed", EdgeKind::Returned => "returned", EdgeKind::Assigned => "assigned", EdgeKind::Renamed => "renamed", EdgeKind::Merged => "merged" }
}
