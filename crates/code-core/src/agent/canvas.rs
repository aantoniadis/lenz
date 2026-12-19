//! The Agent's canvas as Lenz shows it, for the window and the terminal alike: where its stops and lines go
//! ([`lines`]), what the user has opened, hidden and come to ([`CanvasView`]), and what stands where in a given width
//! ([`chart`]). The document itself, and what the project confirms of it, are in [`lenz_agent::result::canvas`].
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use lenz_agent::result::canvas::{Canvas, Checked, Drawing, Node};
use lenz_agent::result::{Fresh, Snapshot, lineage::Evidence};
use lenz_content::highlight::Capture;

use super::chat::rows::visible;
use super::lineage::Step;

pub mod chart;
pub mod hues;
pub mod lines;
#[cfg(test)]
mod tests;

use lines::{Layout, MAX_LANES, Way};

/// Canvases a chat keeps.
pub const MAX_CANVASES: usize = 16;

/// A canvas by its chat ([`super::chat::ChatView::id`]) and the name the Agent gave it there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasId { pub chat: u64, pub name: String }

/// A drawing the Agent made in a chat, laid out and checked on the worker that took it.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub name: String,
    pub canvas: Arc<Canvas>,
    pub checked: Checked,
    pub layout: Layout,
}

impl Drawn {
    /// Takes `drawing` into a chat that has the canvases `names`, or says why it cannot be shown.
    pub fn take(drawing: Drawing, names: &[String], snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Drawn, String> {
        let Drawing { id: name, canvas } = drawing;
        if names.len() >= MAX_CANVASES && !names.contains(&name) {
            return Err(format!("this chat has {} canvases; draw again under one of their ids: {}", names.len(), names.join(", ")));
        }
        let layout = lines::layout(&canvas);
        if layout.wide > MAX_LANES {
            return Err(format!("it needs {} lines side by side, and a reader can follow {MAX_LANES}; leave out side ways or draw two canvases", layout.wide));
        }
        Ok(Drawn { name, checked: canvas.checked(snapshot, evidence), canvas: Arc::new(canvas), layout })
    }

    /// What the Agent is told of it.
    pub fn told(&self) -> String {
        let (solid, ways) = (self.checked.solid.iter().filter(|solid| **solid).count(), self.checked.solid.len());
        let confirms = match ways {
            0 => String::new(),
            _ if solid == ways => " Lenz confirms every way.".into(),
            _ => format!(" Lenz confirms {solid} of {ways} ways; the others are drawn hollow."),
        };
        format!("Shown to the user as \"{}\": {}.{confirms} Draw again under the same id to change it.", self.canvas.title, self.stops())
    }

    /// `15 stops`.
    pub fn stops(&self) -> String { let n = self.canvas.nodes.len(); format!("{n} stop{}", if n == 1 { "" } else { "s" }) }
}

/// A stop's value as it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Example(String),
    /// What Lenz saw in a real run, and what there is to say of it: which hit of a loop, what the Agent had said.
    Recorded { text: String, hit: Option<String> },
    /// The expression gives another one.
    Wrong { text: String, gives: String },
    /// The run did not come here.
    Unreached,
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
    /// Where its value comes from, in words; empty when there is nothing to say.
    pub word: &'static str,
    pub changes: bool,
    pub value: Option<Shown>,
    pub here: Here,
    /// What Lenz found about a way into it that it cannot confirm.
    pub link: Option<String>,
}

/// What Lenz knows of a canvas beyond its document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// By edge: the project confirms it.
    pub solid: Vec<bool>,
    /// By node.
    pub stops: Vec<Stop>,
}

/// The marks of a canvas that was drawn, or kept: its values are what the Agent says.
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
        stops: canvas.nodes.iter().enumerate().map(|(i, node)| Stop { word: "", changes: node.before.is_some() && node.after.is_some(), value: value(node).map(Shown::Example), here: here((i, node)), link: None }).collect(),
    }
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
    pub spans: Vec<Vec<(Range<usize>, Capture)>>,
}

impl Snippet {
    /// `spans` are those of the lines as they are in the file; a line without any has no colours.
    pub fn new(row: usize, first: u32, own: Range<u32>, lines: &[String], spans: &[Vec<(Range<usize>, Capture)>]) -> Snippet {
        let drawn: Vec<(String, Vec<usize>)> = lines.iter().map(|line| lenz_content::display::display_line(line)).collect();
        let shared = drawn.iter().filter(|(text, _)| !text.trim().is_empty()).map(|(text, _)| text.len() - text.trim_start_matches(' ').len()).min().unwrap_or(0);
        let spans = drawn.iter().enumerate().map(|(i, (_, at))| {
            let place = |byte: usize| at.get(byte).or(at.last()).map_or(0, |at| at.saturating_sub(shared));
            spans.get(i).into_iter().flatten().map(|(range, capture)| (place(range.start)..place(range.end), *capture)).filter(|(range, _)| !range.is_empty()).collect()
        }).collect();
        Snippet { row, first, own, lines: drawn.into_iter().map(|(text, _)| text.get(shared..).unwrap_or_default().trim_end().to_owned()).collect(), spans }
    }
}

/// One canvas and what the user did with it. Stops are told by their row, the one numbering there is: hiding or opening one
/// changes no other's.
#[derive(Clone, Debug)]
pub struct CanvasView {
    canvas: Arc<Canvas>,
    layout: Layout,
    marks: Marks,
    snippets: Vec<Snippet>,
    /// The stop the user is on; never a hidden one.
    at: usize,
    stepping: bool,
    /// Opened by hand: they stay open when the user moves on.
    open: HashSet<usize>,
    /// The stop the user is on was closed by hand.
    closed: bool,
    hidden: HashSet<usize>,
    generation: u64,
}

impl CanvasView {
    pub fn new(canvas: Arc<Canvas>, layout: Layout, marks: Marks) -> CanvasView {
        let asked = canvas.asked.as_ref().and_then(|id| layout.order.iter().position(|i| canvas.nodes.get(*i).is_some_and(|n| n.id == *id)));
        CanvasView { canvas, layout, marks, snippets: Vec::new(), at: asked.unwrap_or(0), stepping: false, open: HashSet::new(), closed: false, hidden: HashSet::new(), generation: 0 }
    }

    /// Shows the canvas as it is now. What is open and hidden and where the user is stays, by the stops' ids; from a stop that
    /// is gone the user comes to the nearest one left.
    pub fn redraw(&mut self, canvas: Arc<Canvas>, layout: Layout, marks: Marks) {
        let now = |row: usize| { let id = &self.node(row)?.id; layout.order.iter().position(|i| canvas.nodes.get(*i).is_some_and(|n| n.id == *id)) };
        let open = self.open.iter().filter_map(|row| now(*row)).collect();
        let mut hidden: HashSet<usize> = self.hidden.iter().filter_map(|row| now(*row)).collect();
        if hidden.len() >= layout.order.len() { hidden.clear(); }
        let stays = now(self.at).is_some();
        let mut near: Vec<usize> = (0..self.rows()).collect();
        near.sort_by_key(|row| (row.abs_diff(self.at), *row));
        let at = near.into_iter().filter_map(now).find(|row| !hidden.contains(row)).or_else(|| (0..layout.order.len()).find(|row| !hidden.contains(row)));
        *self = CanvasView { canvas, layout, marks, snippets: Vec::new(), at: at.unwrap_or(0), stepping: self.stepping, open, closed: self.closed && stays, hidden, generation: self.generation + 1 };
    }

    pub fn canvas(&self) -> &Arc<Canvas> { &self.canvas }
    pub fn marks(&self) -> &Marks { &self.marks }
    pub fn snippets(&self) -> &[Snippet] { &self.snippets }

    /// Gives the open stops their code.
    pub fn set_snippets(&mut self, snippets: Vec<Snippet>) {
        if self.snippets != snippets { self.snippets = snippets; self.generation += 1; }
    }

    /// Grows with every change of what shows, so that a chart of it can be kept.
    pub fn generation(&self) -> u64 { self.generation }

    /// How many stops have a row, hidden ones included.
    pub fn rows(&self) -> usize { self.layout.order.len() }
    /// By row, the stop's index in the document.
    pub fn order(&self) -> &[usize] { &self.layout.order }
    pub fn ways(&self) -> &[Way] { &self.layout.ways }
    pub fn at(&self) -> usize { self.at }
    pub fn stepping(&self) -> bool { self.stepping }
    pub fn hidden(&self) -> usize { self.hidden.len() }
    pub fn is_hidden(&self, row: usize) -> bool { self.hidden.contains(&row) }

    /// The stop the user is on is open unless they closed it, another one only when they opened it.
    pub fn is_open(&self, row: usize) -> bool { row < self.rows() && (self.open.contains(&row) || row == self.at && !self.closed) }

    pub fn node(&self, row: usize) -> Option<&Node> { self.canvas.nodes.get(*self.layout.order.get(row)?) }
    pub fn stop(&self, row: usize) -> Option<&Stop> { self.marks.stops.get(*self.layout.order.get(row)?) }

    /// The shown rows before `row`, the nearest first, and those after it.
    fn around(&self, row: usize) -> [Option<usize>; 2] {
        let shows = |row: &usize| !self.hidden.contains(row);
        [(0..row).rev().find(shows), (row + 1..self.rows()).find(shows)]
    }

    /// Goes on to another shown stop, from which on those after it recede. False at the end of the way.
    pub fn step(&mut self, step: Step) -> bool {
        let shows = |row: &usize| !self.hidden.contains(row);
        let to = match step {
            Step::First => (0..self.at).find(shows),
            Step::Back => self.around(self.at)[0],
            Step::Next => self.around(self.at)[1],
            Step::Last => (self.at + 1..self.rows()).rev().find(shows),
        };
        let Some(to) = to else { return false };
        self.stepping = true;
        self.go(to);
        true
    }

    /// Goes to a stop. False where the user is already, or when it does not show.
    pub fn select(&mut self, row: usize) -> bool {
        let goes = row != self.at && row < self.rows() && !self.hidden.contains(&row);
        if goes { self.go(row); }
        goes
    }

    fn go(&mut self, row: usize) {
        (self.at, self.closed) = (row, false);
        self.generation += 1;
    }

    /// Opens or closes the stop the user is on.
    pub fn toggle(&mut self) {
        let Some(id) = (self.at < self.rows()).then_some(self.at) else { return };
        self.closed = self.is_open(id);
        if self.closed { self.open.remove(&id); } else { self.open.insert(id); }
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
        let Some(line) = self.layout.of.get(self.at) else { return };
        self.hidden.extend(self.layout.of.iter().enumerate().filter(|(_, of)| *of != line).map(|(row, _)| row));
        self.generation += 1;
    }

    /// Shows every stop again, and none recedes.
    pub fn show_all(&mut self) {
        self.hidden.clear();
        self.stepping = false;
        self.generation += 1;
    }

    /// A stop's name on one row; a stop without a title is called by its text.
    pub fn title(&self, row: usize) -> String { self.node(row).map_or_else(String::new, named) }

    /// The values there are up to the stop the user is on: each one once, under the first name that has it. A long name tells
    /// less than the stop itself, and is left out.
    pub fn so_far(&self) -> Vec<(String, Shown)> {
        let bare = |text: &str| text.chars().filter(|c| *c != '_' && !c.is_whitespace()).collect::<String>();
        let mut seen = HashSet::new();
        (0..self.rows()).take(self.at + 1).filter_map(|row| {
            let value = self.stop(row)?.value.as_ref()?;
            let (Shown::Example(text) | Shown::Recorded { text, .. } | Shown::Wrong { text, .. }) = value else { return None };
            let name = self.title(row);
            (name.chars().count() < 40 && seen.insert(bare(text))).then(|| (name, value.clone()))
        }).collect()
    }

    /// Where a stop's code is now: its file, and the first and the last line.
    pub fn place(&self, row: usize) -> Option<(&str, u32, u32)> {
        let (at, here) = (self.node(row)?.at.as_ref()?, self.stop(row)?.here);
        let [start, end] = match here { Here::Moved(start, end) => [start, end], Here::Gone | Here::Nowhere => return None, _ => at.lines };
        Some((at.file.as_str(), start, end))
    }
}

/// A node's name on one row.
fn named(node: &Node) -> String { one_row(node.title.as_ref().or(node.text.as_ref()).unwrap_or(&node.id)) }

/// Text as it shows on one row: what would hide or reorder it as U+FFFD, a line break or a tab as a space.
fn one_row(text: &str) -> String { visible(text.trim()).replace(['\n', '\t'], " ") }
