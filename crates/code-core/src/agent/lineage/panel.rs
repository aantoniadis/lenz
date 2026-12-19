//! What a trace says beside its canvas, the same in both adapters: how it goes while there is no answer, what there is to
//! know of the answer and what else it offers. And the trace in words, for a question asked after it.
use lenz_agent::result::lineage::{Arith, NodeKind, SourceKind};

use super::{edge_label, kind_label, value_text, LineageView, Status, Support};
use crate::agent::canvas::one_row;
use crate::agent::recording::Observed;
use crate::session::CommandId;

/// What stands behind a step, in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    /// Lenz confirms the step's name and every hand-off into it.
    Verified,
    /// Only the Agent says so.
    Claimed,
    /// Its lines were edited since the answer.
    Changed,
}

impl Badge {
    pub fn label(self) -> &'static str {
        match self {
            Badge::Verified => "Verified",
            Badge::Claimed => "Claimed",
            Badge::Changed => "Changed since",
        }
    }
}

/// How a trace goes, or why there is no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub status: String,
    /// How long it has taken and what it used, while it runs: a light moves over the status then.
    pub meter: Option<String>,
    pub failed: bool,
    /// What the run reported, oldest first.
    pub notes: Vec<String>,
}

impl LineageView {
    /// What stands behind step `node`.
    pub fn badge(&self, node: usize) -> Badge {
        if self.stale(node) { return Badge::Changed; }
        let verified = self.graph.as_ref().is_some_and(|g| {
            g.nodes.get(node).is_some_and(|n| n.support == Support::Verified) && g.edges.iter().filter(|e| e.to == node).all(|e| e.support == Support::Verified)
        });
        if verified { Badge::Verified } else { Badge::Claimed }
    }

    /// Step `node`'s name.
    pub fn name(&self, node: usize) -> String { self.graph.as_ref().and_then(|g| g.nodes.get(node)).map_or_else(String::new, |n| one_row(&n.label)) }

    /// What step `node` is: `you asked here`, `source · request`, `mutation`.
    pub fn what(&self, node: usize) -> String {
        let Some(graph) = &self.graph else { return String::new() };
        if graph.focus == node { return "you asked here".into(); }
        match graph.nodes.get(node).map(|n| (n.kind, n.source)) {
            Some((NodeKind::Source, Some(source))) if source != SourceKind::Other => format!("source · {}", source_label(source)),
            Some((kind, _)) => kind_label(kind).into(),
            None => String::new(),
        }
    }

    /// Step `node`'s value and whether it needs a look: a mutation's before and after, which of a loop's hits it is,
    /// what the expression gives where the Agent's arithmetic is wrong.
    pub fn value(&self, node: usize) -> Option<(String, bool)> {
        let record = self.recorded(node);
        if record.is_some_and(|r| r.observed == Observed::NotReached) { return Some(("not reached in this run".into(), false)); }
        let value = one_row(&value_text(self.graph.as_ref()?.nodes.get(node)?)?);
        if let Some(Some(Arith::Mismatch { expected })) = self.arithmetic.get(node) { return Some((format!("{value} (gives {expected})"), true)); }
        Some((match record.and_then(|r| r.note()) { Some(note) => format!("{value} ({note})"), None => value }, false))
    }

    /// The Lineage in words, for a question asked after it: what was asked, then a row for each step. A recorded value
    /// is in it only when `recorded`: it comes from a run on this machine, and only an Agent there is given it. None
    /// before there is an answer.
    pub fn told(&self, recorded: bool) -> Option<String> {
        let graph = self.graph.as_ref()?;
        let examples = self.examples();
        let order = self.canvas_order();
        let mut out = format!("Lineage: {}", one_row(&self.title()));
        for (at, &node) in order.iter().enumerate() {
            let (Some(step), Some((file, line, _))) = (graph.nodes.get(node), self.lines(node)) else { continue };
            let value = match self.recorded(node) {
                Some(_) if recorded => self.value(node).map(|(v, _)| format!("{v} (recorded in a real run)")),
                Some(_) => Some(match examples.get(node).cloned().flatten() {
                    Some(example) => format!("{} (an example; the user also has a recording of a real run, which you are not given)", one_row(&example)),
                    None => "not given: the user has it from a recording of a real run".into(),
                }),
                None => self.value(node).map(|(v, _)| v),
            };
            let from = graph.edges.iter().filter(|e| e.to == node).filter_map(|e| Some(format!("{} from step {}", edge_label(e.kind), self.number(e.from)?)));
            let what: Vec<String> = [self.what(node)].into_iter().chain(from).chain([self.badge(node).label().to_lowercase()]).collect();
            out.push_str(&format!("\n{}. {file}:{line} `{}`{} ({}): {}", at + 1, self.name(node), value.map(|v| format!(" = {v}")).unwrap_or_default(), what.join(", "), one_row(&step.explanation)));
        }
        Some(out)
    }

    /// What a trace without an answer says; None once it has one.
    pub fn waiting(&self) -> Option<Waiting> {
        if self.graph.is_some() { return None; }
        let failed = match &self.status { Status::Failed(why) => Some(why), _ => None };
        let live = self.wait.line(&self.status).is_some();
        Some(Waiting { status: one_row(&self.status_text()), meter: live.then(|| self.wait.meter(std::time::Instant::now())), failed: failed.is_some(),
            notes: self.log.iter().chain(&self.report).filter(|line| Some(*line) != failed).map(|line| one_row(line)).collect() })
    }

    /// What there is to know of an answer: whether it is a kept one, and how its Recording goes or went.
    pub fn aside(&self) -> Option<String> {
        let rest = self.graph.as_ref().map(|_| one_row(&self.status_rest()))?;
        Some(rest.trim_start_matches([' ', '·']).to_owned()).filter(|rest| !rest.is_empty())
    }

    /// What a trace offers beside its canvas's own controls: to stop it, to record a run, a loop's hits.
    pub fn actions(&self, recording: bool) -> Vec<(CommandId, &'static str)> {
        if self.status.running() { return vec![(CommandId::CancelLineage, "Cancel")]; }
        if self.graph.is_none() { return Vec::new(); }
        let mut out = vec![if recording { (CommandId::CancelRecording, "Stop Recording") } else { (CommandId::RecordValues, "Record") }];
        if self.selected().and_then(|n| self.recorded(n)).is_some_and(|r| r.hits.len() > 1) { out.extend([(CommandId::RecordingPreviousHit, "‹ Hit"), (CommandId::RecordingNextHit, "Hit ›")]); }
        out
    }
}

fn source_label(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Literal => "literal",
        SourceKind::Parameter => "parameter",
        SourceKind::Request => "request",
        SourceKind::Environment => "environment",
        SourceKind::Config => "config",
        SourceKind::Database => "database",
        SourceKind::File => "file",
        SourceKind::Network => "network",
        SourceKind::UserInput => "user input",
        SourceKind::Clock => "clock",
        SourceKind::Random => "random",
        SourceKind::Other => "other",
    }
}
