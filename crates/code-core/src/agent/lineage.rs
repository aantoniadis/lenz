//! What a Lineage shows, the same in both adapters: the question and how its run is going, the checked graph, Replay's
//! step and the selected node, the view, and what each derives (values so far, the breadcrumb, the execution
//! pointer and the value chips of a file). Adapters draw it; only the session changes it.
use lenz_agent::ask::Filter;
use lenz_agent::cache::Model;
use lenz_agent::result::lineage::{Arith, Direction, Freshness, Lineage, Node, NodeKind, Question};
pub use lenz_agent::result::lineage::EdgeKind;
pub use lenz_agent::result::Support;
use lenz_agent::result::{Fresh, ValueKind};
use std::path::Path;

/// Progress lines a run keeps; older ones are dropped.
pub const MAX_LOG: usize = 200;
/// Steps a breadcrumb names before it elides the middle.
const BREADCRUMB_STEPS: usize = 6;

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

/// How the Lineage is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// The whole graph: a diagram in the GUI, an indented tree in the TUI.
    #[default]
    Diagram,
    /// One step at a time, from origin to target.
    Replay,
}

/// Replay's moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    First,
    Back,
    Next,
    Last,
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
    /// The arithmetic re-check disagrees: what the expression gives.
    pub mismatch: Option<String>,
    /// Replay's current step.
    pub current: bool,
    /// What a Recording adds: the hit of a loop, the example the run disagrees with.
    pub note: Option<String>,
}

/// A row of the panel's list: in the diagram view the indented tree from the asked value (the TUI draws it instead
/// of a diagram), in Replay the steps in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub node: usize,
    /// The edge to the row's parent: how the value moved and whether the language server confirms it.
    pub edge: Option<(EdgeKind, Support)>,
    /// The node is already shown higher up (two paths meet): it is not expanded again.
    pub repeat: bool,
}

impl Chip {
    /// As drawn at the line's end: `e.g. qty = 12` for an illustration, `qty = 12` when recorded, and what the
    /// expression gives when the arithmetic re-check disagrees: `price * qty = 37 (gives 36)`.
    pub fn display(&self) -> String {
        let lead = if self.recorded { "" } else { "e.g. " };
        match (&self.mismatch, &self.note) {
            (Some(expected), _) => format!("{lead}{} (gives {expected})", self.text),
            (None, Some(note)) => format!("{lead}{} ({note})", self.text),
            (None, None) => format!("{lead}{}", self.text),
        }
    }
}

/// One Lineage question and what it has shown so far.
#[derive(Clone, Debug)]
pub struct LineageView {
    /// The run's identity: work for an older request is dropped.
    pub request: u64,
    pub question: Question,
    /// The asked value's name, for titles: `qty`.
    pub label: String,
    pub filter: Option<Filter>,
    pub status: Status,
    /// What the run reported, oldest first, at most [`MAX_LOG`].
    pub log: Vec<String>,
    /// How the run ended and what it used.
    pub report: Option<String>,
    pub graph: Option<Lineage>,
    pub origin: Option<Origin>,
    /// The arithmetic re-check of each node, by index.
    pub arithmetic: Vec<Option<Arith>>,
    /// Which parts edits have moved or made stale, as last checked.
    pub fresh: Option<Freshness>,
    /// Replay's position in [`Lineage::steps`].
    pub step: usize,
    /// The selected node, by index.
    pub selected: Option<usize>,
    pub view: View,
    /// A finished Recording's values, which replace the examples it observed.
    pub recording: Option<crate::agent::recording::Recorded>,
    /// What a Recording under way is doing, for the status line.
    pub recording_note: Option<String>,
}

impl LineageView {
    pub fn new(request: u64, question: Question, label: String, filter: Option<Filter>) -> LineageView {
        LineageView { request, question, label, filter, status: Status::Preparing, log: Vec::new(), report: None, graph: None, origin: None,
            arithmetic: Vec::new(), fresh: None, step: 0, selected: None, view: View::default(), recording: None, recording_note: None }
    }

    /// The panel's title: `Where did qty come from?`, with the filter.
    pub fn title(&self) -> String {
        let asked = match self.question.direction {
            Direction::CameFrom => format!("Where did {} come from?", self.label),
            Direction::GoesTo => format!("Where does {} go?", self.label),
        };
        match self.filter { Some(f) => format!("{asked} ({})", f.label()), None => asked }
    }

    /// Keeps a progress line.
    pub fn note(&mut self, line: String) {
        if self.log.len() >= MAX_LOG { self.log.remove(0); }
        self.log.push(line);
    }

    /// Shows `graph`: Replay starts at its origin and the asked value is selected.
    pub fn show(&mut self, graph: Lineage, origin: Origin, fresh: Freshness) {
        self.arithmetic = graph.arithmetic();
        self.selected = Some(graph.focus);
        self.step = 0;
        self.graph = Some(graph);
        self.origin = Some(origin);
        self.fresh = Some(fresh);
        self.status = Status::Done;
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

    /// Shows the selected step's next (or previous) hit; `false` when it has no other.
    pub fn step_hit(&mut self, forward: bool) -> bool {
        let Some(node) = self.selected else { return false };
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
    }

    /// Node `node`'s Recording, once one finished.
    pub fn recorded(&self, node: usize) -> Option<&crate::agent::recording::StepRecord> {
        self.recording.as_ref()?.steps.get(node)?.as_ref()
    }

    /// Replay's step count: none without a graph.
    pub fn steps(&self) -> usize { self.graph.as_ref().map_or(0, |g| g.steps.len()) }

    /// Moves Replay, within its steps, and selects the step's node. `false` when it did not move.
    pub fn go(&mut self, step: Step) -> bool {
        let count = self.steps();
        if count == 0 { return false; }
        let last = count - 1;
        let at = self.step.min(last);
        let to = match step {
            Step::First => 0,
            Step::Back => at.saturating_sub(1),
            Step::Next => (at + 1).min(last),
            Step::Last => last,
        };
        let moved = to != self.step;
        self.step = to;
        self.selected = self.graph.as_ref().and_then(|g| g.steps.get(to)).copied();
        moved
    }

    /// Selects the node at Replay's step (clamped to the steps there are).
    pub fn select_step(&mut self) {
        let Some(graph) = &self.graph else { return };
        self.step = self.step.min(graph.steps.len().saturating_sub(1));
        self.selected = graph.steps.get(self.step).copied();
    }

    /// Selects node `node` and puts Replay at its step. `false` for a node the graph does not have.
    pub fn select(&mut self, node: usize) -> bool {
        let Some(step) = self.graph.as_ref().and_then(|g| g.steps.iter().position(|&n| n == node)) else { return false };
        self.selected = Some(node);
        self.step = step;
        true
    }

    /// The node at Replay's step.
    pub fn current(&self) -> Option<(usize, &Node)> {
        let graph = self.graph.as_ref()?;
        let index = *graph.steps.get(self.step.min(graph.steps.len().saturating_sub(1)))?;
        Some((index, graph.nodes.get(index)?))
    }

    /// The selected node.
    pub fn selected_node(&self) -> Option<&Node> { self.graph.as_ref()?.nodes.get(self.selected?) }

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

    /// Replay's execution pointer: the current step's file and first line.
    pub fn pointer(&self) -> Option<(&str, u32)> {
        let (index, _) = self.current()?;
        self.lines(index).map(|(file, start, _)| (file, start))
    }

    /// The steps up to Replay's, in order, with their names and values: `("qty", "12")`.
    pub fn values_so_far(&self) -> Vec<(String, String)> {
        let Some(graph) = &self.graph else { return Vec::new() };
        graph.steps.iter().take(self.step + 1).filter_map(|&n| graph.nodes.get(n)).filter_map(|n| Some((n.label.clone(), value_text(n)?))).collect()
    }

    /// One line above the asked value: `came from: request → parseQty → Cart::add`, along the first path between the
    /// asked value and the end of the graph.
    pub fn breadcrumb(&self) -> Option<String> {
        let graph = self.graph.as_ref()?;
        let backward = graph.direction == Direction::CameFrom;
        let mut path = vec![graph.focus];
        while path.len() <= graph.nodes.len() {
            let at = *path.last()?;
            let next = graph.edges.iter().find(|e| if backward { e.to == at } else { e.from == at }).map(|e| if backward { e.from } else { e.to });
            match next { Some(n) if !path.contains(&n) => path.push(n), _ => break }
        }
        if backward { path.reverse(); }
        let names: Vec<&str> = path.iter().filter_map(|&n| graph.nodes.get(n)).map(|n| n.label.as_str()).collect();
        let shown = if names.len() > BREADCRUMB_STEPS {
            let mut s = names[..BREADCRUMB_STEPS / 2].to_vec();
            s.push("…");
            s.extend_from_slice(&names[names.len() - BREADCRUMB_STEPS / 2..]);
            s
        } else { names };
        let lead = if backward { "came from" } else { "goes to" };
        Some(format!("{lead}: {}", shown.join(" → ")))
    }

    /// The value chips for `file` (a project path): in Replay the steps so far, else every step; each at its line,
    /// one chip per line (the latest step wins).
    pub fn chips(&self, file: &str) -> Vec<Chip> {
        let Some(graph) = &self.graph else { return Vec::new() };
        let shown = if self.view == View::Replay { self.step + 1 } else { graph.steps.len() };
        let current = self.current().map(|(i, _)| i);
        let mut chips: Vec<Chip> = Vec::new();
        for &n in graph.steps.iter().take(shown) {
            let Some(node) = graph.nodes.get(n) else { continue };
            let Some((at, line, _)) = self.lines(n) else { continue };
            if at != file || self.stale(n) { continue; }
            let record = self.recorded(n);
            let chip = if record.is_some_and(|r| r.observed == crate::agent::recording::Observed::NotReached) {
                Chip { line, node: n, text: format!("{}: not reached in this run", node.label), recorded: true, mismatch: None, current: current == Some(n), note: None }
            } else {
                let Some(value) = value_text(node) else { continue };
                let recorded = [&node.value, &node.after].into_iter().flatten().any(|v| v.kind == ValueKind::Recorded);
                let mismatch = match self.arithmetic.get(n) { Some(Some(Arith::Mismatch { expected })) => Some(expected.clone()), _ => None };
                Chip { line, node: n, text: format!("{} = {value}", node.label), recorded, mismatch, current: current == Some(n), note: record.and_then(|r| r.note()) }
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
            Status::Preparing => "Gathering the code…".into(),
            Status::Confirming => "Waiting for the confirmation".into(),
            Status::Asking { agent } => format!("Asking {agent}…"),
            Status::Done => {
                let steps = self.steps();
                let cached = self.origin.as_ref().is_some_and(|o| o.cached);
                let recorded = match (&self.recording_note, &self.recording) {
                    (Some(note), _) => format!(" · {note}"),
                    (None, Some(r)) => format!(" · {}", r.summary),
                    (None, None) => String::new(),
                };
                format!("{steps} step{}{}{recorded}", if steps == 1 { "" } else { "s" }, if cached { " · from the cache" } else { "" })
            }
            Status::Failed(why) => why.clone(),
            Status::Cancelled => "Cancelled".into(),
        }
    }

    /// The panel's status line: Replay's position once the graph is shown there, else [`Self::status_text`].
    pub fn status_line(&self) -> String {
        match self.step_label().filter(|_| self.view == View::Replay && self.status == Status::Done) {
            Some(step) if self.origin.as_ref().is_some_and(|o| o.cached) => format!("{step} · from the cache"),
            Some(step) => step,
            None => self.status_text(),
        }
    }

    /// Replay's position: `Step 3 of 7`.
    pub fn step_label(&self) -> Option<String> {
        let count = self.steps();
        (count > 0).then(|| format!("Step {} of {count}", self.step.min(count - 1) + 1))
    }

    /// The list rows of the current view: the tree from the asked value, or Replay's steps.
    pub fn rows(&self) -> Vec<Row> {
        let Some(graph) = &self.graph else { return Vec::new() };
        if self.view == View::Replay {
            return graph.steps.iter().map(|&node| Row { depth: 0, node, edge: None, repeat: false }).collect();
        }
        let backward = graph.direction == Direction::CameFrom;
        let mut rows = Vec::with_capacity(graph.nodes.len());
        let mut shown = vec![false; graph.nodes.len()];
        let mut stack: Vec<Row> = Vec::new();
        let roots = std::iter::once(graph.focus).chain(graph.steps.iter().copied());
        for root in roots {
            if shown.get(root).is_none_or(|s| *s) { continue; }
            stack.push(Row { depth: 0, node: root, edge: None, repeat: false });
            while let Some(mut row) = stack.pop() {
                let Some(seen) = shown.get_mut(row.node) else { continue };
                row.repeat = *seen;
                *seen = true;
                rows.push(row);
                if row.repeat { continue; }
                let children = graph.edges.iter().filter(|e| if backward { e.to == row.node } else { e.from == row.node })
                    .map(|e| Row { depth: row.depth + 1, node: if backward { e.from } else { e.to }, edge: Some((e.kind, e.support)), repeat: false });
                let children: Vec<Row> = children.collect();
                stack.extend(children.into_iter().rev());
            }
        }
        rows
    }

    /// The diagram's column of each node, by index: how many steps the longest path from an origin takes to reach
    /// it, so values flow left to right. Empty without a graph.
    pub fn columns(&self) -> Vec<usize> {
        let Some(graph) = &self.graph else { return Vec::new() };
        let mut column = vec![0usize; graph.nodes.len()];
        for &node in &graph.steps {
            let deepest = graph.edges.iter().filter(|e| e.to == node).filter_map(|e| column.get(e.from)).map(|c| c + 1).max();
            if let (Some(deepest), Some(at)) = (deepest, column.get_mut(node)) { *at = deepest; }
        }
        column
    }

    /// The row of the selected node, the first where it repeats.
    pub fn selected_row(&self, rows: &[Row]) -> Option<usize> {
        let selected = self.selected?;
        rows.iter().position(|r| r.node == selected)
    }

    /// A step's one-line summary, for lists and the TUI's tree: `mutation  this.items  [] → [{…}]  src/cart.ts:5`.
    pub fn describe(&self, node: usize) -> Option<String> {
        let n = self.graph.as_ref()?.nodes.get(node)?;
        let (file, start, _) = self.lines(node)?;
        let value = value_text(n).map(|v| format!("  {v}")).unwrap_or_default();
        let stale = if self.stale(node) { "  (changed since)" } else { "" };
        Some(format!("{}  {}{value}  {file}:{start}{stale}", kind_label(n.kind), n.label))
    }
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
