//! What a Lineage shows, the same in both adapters: the question and how its run is going, the checked graph as a canvas, and
//! what the code beside it shows of it (the pointer and the value chips of a file). Adapters draw it; only the session
//! changes it.
use lenz_agent::ask::Filter;
use lenz_agent::cache::Model;
use lenz_agent::result::lineage::{Arith, Direction, Freshness, Lineage, Node, NodeKind, Question};
pub use lenz_agent::result::lineage::EdgeKind;
pub use lenz_agent::result::Support;
use lenz_agent::result::canvas::{Canvas, from_lineage};
use lenz_agent::result::lineage::SourceKind;
use lenz_agent::result::{Fresh, Value, ValueKind};
use std::path::Path;

use super::canvas::{Here, Marks, Shown, Stop};
use super::recording::Observed;

pub mod panel;

/// Progress lines a run keeps; older ones are dropped.
pub const MAX_LOG: usize = 200;

/// Where a run is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Lenz gathers the Context Pack, or looks for a cached answer.
    Preparing,
    /// The first-send confirmation waits for the user.
    Confirming,
    /// The Agent works.
    Asking { agent: String },
    Done,
    /// Why there is no result.
    Failed(String),
    Cancelled,
}

impl Status {
    /// Whether work is under way that Cancel stops.
    pub fn running(&self) -> bool { matches!(self, Status::Preparing | Status::Confirming | Status::Asking { .. }) }

    /// Whether Lenz or the Agent works on it: it runs, and nothing waits for the user.
    pub fn works(&self) -> bool { matches!(self, Status::Preparing | Status::Asking { .. }) }
}

/// Where a shown Lineage came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub model: Model,
    /// From the cache rather than a new run.
    pub cached: bool,
    /// Cut from a larger cached Lineage that holds the asked value.
    pub partial: bool,
}

/// A value chip at the end of a line: the step's name and example value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// The line, counted from 1.
    pub line: u32,
    pub node: usize,
    /// `qty = 12`, `items: [] → [{sku, qty: 10}]`.
    pub text: String,
    /// Observed in a Recording rather than an illustration.
    pub recorded: bool,
    /// The step changes the value: a mutation's before and after.
    pub changed: bool,
    /// The arithmetic re-check disagrees: what the expression gives.
    pub mismatch: Option<String>,
    /// What a Recording adds: the hit of a loop, the example the run disagrees with.
    pub note: Option<String>,
}

impl Chip {
    /// As drawn at the line's end, in two parts: `e.g. ` before an illustration, nothing before a recorded value; then
    /// `qty = 12`, with what the expression gives when the arithmetic re-check disagrees: `price * qty = 37 (gives 36)`.
    pub fn display(&self) -> (&'static str, String) {
        let lead = if self.recorded { "" } else { "e.g. " };
        (lead, match (&self.mismatch, &self.note) {
            (Some(expected), _) => format!("{} (gives {expected})", self.text),
            (None, Some(note)) => format!("{} ({note})", self.text),
            (None, None) => self.text.clone(),
        })
    }
}

/// One Lineage question and what it has shown so far.
#[derive(Clone, Debug)]
pub struct LineageView {
    /// The run's identity: work for an older request is dropped.
    pub request: u64,
    /// The chat's conversation it was asked in, whichever is shown since: its card is there, and what it asks next goes
    /// to the same Agent process.
    pub conversation: u64,
    pub question: Question,
    /// The asked value's name, for titles: `qty`.
    pub label: String,
    pub filter: Option<Filter>,
    pub status: Status,
    /// What the run reported, oldest first, at most [`MAX_LOG`].
    pub log: Vec<String>,
    /// What it does now and for how long, while it runs.
    pub wait: super::wait::Wait,
    /// How the run ended and what it used.
    pub report: Option<String>,
    pub graph: Option<Lineage>,
    /// The graph as a canvas, with what the user did on it.
    pub canvas: Option<super::canvas::CanvasView>,
    pub origin: Option<Origin>,
    /// The arithmetic re-check of each node, by index.
    pub arithmetic: Vec<Option<Arith>>,
    /// Which parts edits have moved or made stale, as last checked.
    pub fresh: Option<Freshness>,
    /// A finished Recording's values, which replace the examples it observed.
    pub recording: Option<crate::agent::recording::Recorded>,
    /// What a Recording under way is doing, for the status line.
    pub recording_note: Option<String>,
}

impl LineageView {
    pub fn new(request: u64, question: Question, label: String, filter: Option<Filter>) -> LineageView {
        LineageView { request, conversation: 0, question, label, filter, status: Status::Preparing, log: Vec::new(), wait: Default::default(), report: None, graph: None, canvas: None, origin: None,
            arithmetic: Vec::new(), fresh: None, recording: None, recording_note: None }
    }

    /// Its tab's title: `Trace back: qty`.
    pub fn tab_title(&self) -> String {
        let asked = match (self.filter, self.question.direction) {
            (Some(Filter::WhyNil), _) => "Why nil",
            (Some(Filter::WritesBefore), _) => "Writes before",
            (None, Direction::CameFrom) => "Trace back",
            (None, Direction::GoesTo) => "Trace forward",
        };
        format!("{asked}: {}", super::chat::rows::visible(&self.label))
    }

    /// The question in words: `Where did qty come from?`, with the filter.
    pub fn title(&self) -> String {
        let asked = match self.question.direction {
            Direction::CameFrom => format!("Where did {} come from?", self.label),
            Direction::GoesTo => format!("Where does {} go?", self.label),
        };
        match self.filter { Some(f) => format!("{asked} ({})", f.label()), None => asked }
    }

    /// Takes in what the run reported: a finished step is kept as a line.
    pub fn progress(&mut self, p: &lenz_agent::run::Progress) {
        self.wait.saw(p);
        if let Some(step) = p.step() { self.note(step); }
    }

    /// Keeps a progress line.
    pub fn note(&mut self, line: String) {
        if self.log.len() >= MAX_LOG { self.log.remove(0); }
        self.log.push(line);
    }

    /// Shows `graph`, at the asked value.
    pub fn show(&mut self, graph: Lineage, origin: Origin, fresh: Freshness) {
        self.arithmetic = graph.arithmetic();
        (self.graph, self.origin, self.fresh, self.status) = (Some(graph), Some(origin), Some(fresh), Status::Done);
        self.draw();
    }

    /// The steps' values before any Recording, by node: the value after a mutation, else the value.
    pub fn examples(&self) -> Vec<Option<String>> {
        let Some(graph) = &self.graph else { return Vec::new() };
        let recorded = |i: usize| self.recording.as_ref().and_then(|r| r.steps.get(i)).and_then(Option::as_ref);
        graph.nodes.iter().enumerate().map(|(i, n)| match recorded(i) {
            Some(record) => record.example.clone(),
            None => n.after.as_ref().or(n.value.as_ref()).map(|v| v.text.clone()),
        }).collect()
    }

    /// Shows `recorded`: each reached step's value becomes its first hit, marked Recorded.
    pub fn record(&mut self, recorded: crate::agent::recording::Recorded) {
        self.recording = Some(recorded);
        self.show_hits();
    }

    /// Shows the next (or previous) hit of the stop the user is on; `false` when it has no other.
    pub fn step_hit(&mut self, forward: bool) -> bool {
        let Some(node) = self.selected() else { return false };
        let Some(record) = self.recording.as_mut().and_then(|r| r.steps.get_mut(node)).and_then(Option::as_mut) else { return false };
        let to = if forward { record.hit + 1 } else { record.hit.wrapping_sub(1) };
        if to >= record.hits.len() { return false; }
        record.hit = to;
        self.show_hits();
        true
    }

    /// The Recording's hits, as the shown hit of each reached step.
    fn show_hits(&mut self) {
        let (Some(graph), Some(recording)) = (self.graph.as_mut(), self.recording.as_ref()) else { return };
        for (node, record) in graph.nodes.iter_mut().zip(&recording.steps) {
            let Some(value) = record.as_ref().and_then(|r| r.value()) else { continue };
            let recorded = lenz_agent::result::Value { text: value.to_owned(), kind: ValueKind::Recorded };
            if node.after.is_some() { node.after = Some(recorded); } else { node.value = Some(recorded); }
        }
        self.arithmetic = graph.arithmetic();
        if let Some(marks) = self.marks() && let Some(canvas) = self.canvas.as_mut() { canvas.revalue(marks); }
    }

    /// Node `node`'s Recording, once one finished.
    pub fn recorded(&self, node: usize) -> Option<&crate::agent::recording::StepRecord> {
        self.recording.as_ref()?.steps.get(node)?.as_ref()
    }

    /// How many steps the answer has.
    pub fn steps(&self) -> usize { self.graph.as_ref().map_or(0, |g| g.steps.len()) }

    /// The node the user is on.
    pub fn selected(&self) -> Option<usize> { self.canvas.as_ref().and_then(|c| c.order().get(c.at())).copied() }

    /// Whether node `node` changed since the answer: its lines were edited or are gone.
    pub fn stale(&self, node: usize) -> bool {
        self.fresh.as_ref().and_then(|f| f.nodes.get(node)).is_some_and(|f| *f == Fresh::Stale)
    }

    /// Where node `node` is now, counting from 1: its lines, or where edits above moved them.
    pub fn lines(&self, node: usize) -> Option<(&str, u32, u32)> {
        let n = self.graph.as_ref()?.nodes.get(node)?;
        let (start, end) = match self.fresh.as_ref().and_then(|f| f.nodes.get(node)) {
            Some(Fresh::Moved { start, end }) => (*start, *end),
            _ => (n.anchor.anchor.start, n.anchor.anchor.end),
        };
        Some((n.anchor.anchor.file.as_str(), start, end))
    }

    /// The file and the first line of the node the user is on: the pointer is there.
    pub fn pointer(&self) -> Option<(&str, u32)> { self.lines(self.selected()?).map(|(file, start, _)| (file, start)) }

    /// The value chips for `file` (a project path), each at its line: while stepping those up to the stop the user is on. The
    /// last stop of a line tells.
    pub fn chips(&self, file: &str) -> Vec<Chip> {
        let (Some(graph), Some(canvas)) = (&self.graph, &self.canvas) else { return Vec::new() };
        let most = if canvas.stepping() { canvas.at() + 1 } else { canvas.rows() };
        let mut chips: Vec<Chip> = Vec::new();
        for &n in canvas.order().iter().take(most) {
            let Some(node) = graph.nodes.get(n) else { continue };
            let Some((at, line, _)) = self.lines(n) else { continue };
            if at != file || self.stale(n) { continue; }
            let record = self.recorded(n);
            let chip = if record.is_some_and(|r| r.observed == crate::agent::recording::Observed::NotReached) {
                Chip { line, node: n, text: format!("{}: not reached in this run", node.label), recorded: true, changed: false, mismatch: None, note: None }
            } else {
                let Some(value) = value_text(node) else { continue };
                let recorded = [&node.value, &node.after].into_iter().flatten().any(|v| v.kind == ValueKind::Recorded);
                let mismatch = match self.arithmetic.get(n) { Some(Some(Arith::Mismatch { expected })) => Some(expected.clone()), _ => None };
                Chip { line, node: n, text: format!("{} = {value}", node.label), recorded, changed: node.before.is_some() && node.after.is_some(), mismatch, note: record.and_then(|r| r.note()) }
            };
            chips.retain(|c| c.line != line);
            chips.push(chip);
        }
        chips.sort_by_key(|c| c.line);
        chips
    }

    /// What the run is doing, or how it ended, in a line.
    pub fn status_text(&self) -> String {
        match &self.status {
            Status::Preparing | Status::Asking { .. } => self.wait.line(&self.status).unwrap_or_default(),
            Status::Confirming => "Waiting for the confirmation".into(),
            Status::Done => {
                let steps = self.steps();
                format!("{steps} step{}{}", if steps == 1 { "" } else { "s" }, self.status_rest())
            }
            Status::Failed(why) => why.clone(),
            Status::Cancelled => "Cancelled".into(),
        }
    }

    /// What follows the steps of a shown Lineage: whether it is a cached one, and how its Recording goes or went.
    pub(super) fn status_rest(&self) -> String {
        let cached = if self.origin.as_ref().is_some_and(|o| o.cached) { " · from the cache" } else { "" };
        match (&self.recording_note, &self.recording) {
            (Some(note), _) => format!("{cached} · {note}"),
            (None, Some(r)) => format!("{cached} · {}", r.summary),
            (None, None) => cached.into(),
        }
    }

    /// The trace as a canvas, and what Lenz knows of it. The document holds the Agent's examples alone: what a Recording saw is
    /// in the marks, which are never kept or sent.
    pub fn drawing(&self) -> Option<(Canvas, Marks)> {
        let shown = self.graph.as_ref()?;
        let mut graph = shown.clone();
        for ((i, node), example) in graph.nodes.iter_mut().enumerate().zip(self.examples()) {
            if self.recorded(i).is_none() { continue; }
            let example = example.map(Value::illustrative);
            if node.after.is_some() { node.after = example; } else { node.value = example; }
        }
        Some((from_lineage(&graph, self.title()), self.marks()?))
    }

    /// Draws the canvas anew.
    fn draw(&mut self) { self.canvas = self.drawing().map(|(canvas, marks)| { let layout = super::canvas::lines::layout(&canvas); super::canvas::CanvasView::new(canvas.into(), layout, marks) }); }

    /// What Lenz knows of the trace's stops, for its canvas.
    pub fn marks(&self) -> Option<Marks> {
        let shown = self.graph.as_ref()?;
        let stop = |(i, node): (usize, &Node)| {
            let record = self.recorded(i);
            let text = value_text(node);
            let value = match (record.map(|r| &r.observed), self.arithmetic.get(i)) {
                (Some(Observed::NotReached), _) => Some(Shown::Unreached),
                (_, Some(Some(Arith::Mismatch { expected }))) => text.map(|text| Shown::Wrong { text, gives: expected.clone() }),
                (Some(_), _) => text.map(|text| Shown::Recorded { text, hit: record.and_then(|r| r.note()) }),
                (None, _) => text.map(Shown::Example),
            };
            let here = match self.fresh.as_ref().and_then(|f| f.nodes.get(i)) { Some(Fresh::Stale) => Here::Changed, Some(Fresh::Moved { start, end }) => Here::Moved(*start, *end), _ => Here::Same };
            let links: Vec<String> = shown.edges.iter().filter(|e| e.to == i && e.support == Support::Claimed).filter_map(|e| Some(format!("Linked by the {}.", e.evidence.as_deref()?))).collect();
            Stop { word: if node.kind == NodeKind::Source { node.source.map_or("", from_where) } else { "" }, changes: node.kind == NodeKind::Mutation, value, here, link: (!links.is_empty()).then(|| links.join(" ")) }
        };
        Some(Marks { solid: shown.edges.iter().map(|e| e.support == Support::Verified).collect(), stops: shown.nodes.iter().enumerate().map(stop).collect() })
    }

    /// The nodes by their row on the canvas, the order they are numbered in everywhere.
    fn canvas_order(&self) -> &[usize] { self.canvas.as_ref().map_or(&[], |c| c.order()) }

    /// Node `node`'s number on the canvas, from 1.
    pub fn number(&self, node: usize) -> Option<usize> { self.canvas_order().iter().position(|n| *n == node).map(|row| row + 1) }
}

/// A file's path in the project as Lineage anchors name it: `src/cart.ts`. `None` outside `root`.
pub fn project_file(root: &Path, source: &Path) -> Option<String> {
    let relative = source.strip_prefix(root).ok()?;
    let file = relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    (!file.is_empty()).then_some(file)
}

pub fn edge_label(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Passed => "passed",
        EdgeKind::Returned => "returned",
        EdgeKind::Assigned => "assigned",
        EdgeKind::Renamed => "renamed",
        EdgeKind::Merged => "merged",
    }
}

/// A node's value as shown: a mutation's before and after, else its value.
pub fn value_text(node: &Node) -> Option<String> {
    match (&node.before, &node.after, &node.value) {
        (Some(before), Some(after), _) => Some(format!("{} → {}", before.text, after.text)),
        (_, _, Some(value)) => Some(value.text.clone()),
        _ => None,
    }
}

/// Where a value starts, as its stop says it.
fn from_where(source: SourceKind) -> &'static str {
    match source {
        SourceKind::Literal => "written in the code",
        SourceKind::Parameter => "a parameter",
        SourceKind::Request => "from the request",
        SourceKind::Environment => "from the environment",
        SourceKind::Config => "from the settings",
        SourceKind::Database => "from the database",
        SourceKind::File => "from a file",
        SourceKind::Network => "from outside",
        SourceKind::UserInput => "typed by the user",
        SourceKind::Clock => "from the clock",
        SourceKind::Random => "random",
        SourceKind::Other => "",
    }
}

pub fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Source => "source",
        NodeKind::Transform => "transform",
        NodeKind::Merge => "merge",
        NodeKind::Mutation => "mutation",
        NodeKind::Target => "target",
    }
}

#[cfg(test)]
mod tests;
