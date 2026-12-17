//! What a Lineage shows, the same in both adapters: the question and how its run is going, the checked graph, Replay's
//! step and the selected node, the view, and what each derives (values so far, the breadcrumb, the execution
//! pointer and the value chips of a file). Adapters draw it; only the session changes it.
use lenz_agent::ask::Filter;
use lenz_agent::cache::Model;
use lenz_agent::result::lineage::{Arith, Direction, Freshness, Lineage, Node, NodeKind, Question};
use lenz_agent::result::{Fresh, ValueKind};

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
}

impl LineageView {
    pub fn new(request: u64, question: Question, label: String, filter: Option<Filter>) -> LineageView {
        LineageView { request, question, label, filter, status: Status::Preparing, log: Vec::new(), report: None, graph: None, origin: None,
            arithmetic: Vec::new(), fresh: None, step: 0, selected: None, view: View::default() }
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
            let Some(value) = value_text(node) else { continue };
            let recorded = [&node.value, &node.after].into_iter().flatten().any(|v| v.kind == ValueKind::Recorded);
            let mismatch = match self.arithmetic.get(n) { Some(Some(Arith::Mismatch { expected })) => Some(expected.clone()), _ => None };
            let chip = Chip { line, node: n, text: format!("{} = {value}", node.label), recorded, mismatch, current: current == Some(n) };
            chips.retain(|c| c.line != line);
            chips.push(chip);
        }
        chips.sort_by_key(|c| c.line);
        chips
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
