//! What the Lineage panel says and how it shares out its rows, the same in both adapters: the header's controls, the
//! status row with the value's path, the narration of the step it is on, the list's rows in parts, Replay's values so
//! far, and what goes first when the panel is short. Adapters place and draw it; the GUI also draws the diagram.
use lenz_agent::result::lineage::{Arith, NodeKind, SourceKind};
use lenz_content::theme::Palette;
use lenz_content::wrap::width;

use super::{edge_label, kind_label, value_text, LineageView, Row, Status, Support, View};
use crate::agent::chat::rows::{legible, quiet, visible, wrapped};
use crate::agent::recording::Observed;
pub use crate::agent::sketch::panel::{fit, height, reveal, Head, TWO_COLUMNS};
use crate::agent::sketch::Part;
use crate::chrome::ellipsize;
use crate::session::CommandId;

/// The rows the body keeps while the narration and the last row may have the others.
const BODY: usize = 3;
/// The narration's rows, at most.
const NARRATION: usize = 4;
/// The columns from which the stepping controls are words.
const WORDS: usize = 120;
/// The fewest columns the value's path is shown in.
const CRUMB: usize = 16;

/// What stands behind a step: said in words beside it, and drawn solid or dashed.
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

    /// Its colour on the ground `on`. Claimed is the theme's yellow: the conflict colour is a red in some themes, as
    /// an error's is.
    pub fn color(self, p: &Palette, on: u32) -> u32 {
        match self {
            Badge::Verified => p.fg,
            Badge::Claimed => legible(p, p.terminal[3], on),
            Badge::Changed => quiet(p, on),
        }
    }
}

/// What the panel tells about the step it is on: its badge, its name, then what happens there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Narration {
    pub badge: Badge,
    pub name: String,
    /// Where the name starts, and where the first row's text does; the other rows start at the left.
    pub from: usize,
    pub lead: usize,
    pub rows: Vec<String>,
}

/// A value Replay has seen so far: one for each name in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The step that gave it.
    pub node: usize,
    pub name: String,
    pub value: String,
    /// What it was, at the step that changes it.
    pub was: Option<String>,
    /// Where it came from: `passed from qty`, `source · request`.
    pub note: String,
    /// The step Replay is on gave it.
    pub current: bool,
}

/// What the panel shows below its title row, from the top: the status, the narration, the columns' heads, the body and
/// the last row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// How the run goes, or the step it is on; `true` for a failure.
    pub status: Option<Head>,
    /// The Agent works: a light moves over the status ([`crate::agent::wait::color`]).
    pub live: bool,
    /// The path the value takes, or how long the Agent has worked, and its column in the status row.
    pub crumb: Option<(usize, String)>,
    /// The rows of code around the step, under a row that says where it is; 0: neither.
    pub strip: usize,
    /// The narration's rows: the same at every step, so the body stays in place.
    pub narration: usize,
    /// Replay's left column's columns, the steps', beside the values so far; none: the list alone.
    pub split: Option<usize>,
    /// What stands over Replay's two columns.
    pub heads: Option<[&'static str; 2]>,
    /// The last row: what the marks mean, then the keys.
    pub footer: Vec<(String, Option<Badge>)>,
    /// What the body says while there is no graph, wrapped, oldest first.
    pub notes: Vec<Head>,
}

/// The Agent's text on one row: what would hide or reorder it shows as U+FFFD, a line break as a space.
fn one_line(text: &str) -> String { visible(text.trim()).replace(['\n', '\t'], " ") }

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
    pub fn name(&self, node: usize) -> String { self.graph.as_ref().and_then(|g| g.nodes.get(node)).map_or_else(String::new, |n| one_line(&n.label)) }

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
        let value = one_line(&value_text(self.graph.as_ref()?.nodes.get(node)?)?);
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
        let number = |node: usize| order.iter().position(|n| *n == node).map(|at| at + 1);
        let mut out = format!("Lineage: {}", one_line(&self.title()));
        for (at, &node) in order.iter().enumerate() {
            let (Some(step), Some((file, line, _))) = (graph.nodes.get(node), self.lines(node)) else { continue };
            let value = match self.recorded(node) {
                Some(_) if recorded => self.value(node).map(|(v, _)| format!("{v} (recorded in a real run)")),
                Some(_) => Some(match examples.get(node).cloned().flatten() {
                    Some(example) => format!("{} (an example; the user also has a recording of a real run, which you are not given)", one_line(&example)),
                    None => "not given: the user has it from a recording of a real run".into(),
                }),
                None => self.value(node).map(|(v, _)| v),
            };
            let from = graph.edges.iter().filter(|e| e.to == node).filter_map(|e| Some(format!("{} from step {}", edge_label(e.kind), number(e.from)?)));
            let what: Vec<String> = [self.what(node)].into_iter().chain(from).chain([self.badge(node).label().to_lowercase()]).collect();
            out.push_str(&format!("\n{}. {file}:{line} `{}`{} ({}): {}", at + 1, self.name(node), value.map(|v| format!(" = {v}")).unwrap_or_default(), what.join(", "), one_line(&step.explanation)));
        }
        Some(out)
    }

    /// What a trace without an answer says; None once it has one.
    pub fn waiting(&self) -> Option<Waiting> {
        if self.graph.is_some() { return None; }
        let failed = match &self.status { Status::Failed(why) => Some(why), _ => None };
        let live = self.wait.line(&self.status).is_some();
        Some(Waiting { status: one_line(&self.status_text()), meter: live.then(|| self.wait.meter(std::time::Instant::now())), failed: failed.is_some(),
            notes: self.log.iter().chain(&self.report).filter(|line| Some(*line) != failed).map(|line| one_line(line)).collect() })
    }

    /// What there is to know of an answer: whether it is a kept one, and how its Recording goes or went.
    pub fn aside(&self) -> Option<String> {
        let rest = self.graph.as_ref().map(|_| one_line(&self.status_rest()))?;
        Some(rest.trim_start_matches([' ', '·']).to_owned()).filter(|rest| !rest.is_empty())
    }

    /// What a trace offers beside its canvas's own controls: to stop it, to record a run, a loop's hits.
    pub fn actions(&self, recording: bool) -> Vec<(CommandId, &'static str)> {
        if self.status.running() { return vec![(CommandId::CancelLineage, "Cancel")]; }
        if self.graph.is_none() { return Vec::new(); }
        let mut out = vec![if recording { (CommandId::CancelRecording, "Stop Recording") } else { (CommandId::RecordValues, "Record") }];
        if self.selected.and_then(|n| self.recorded(n)).is_some_and(|r| r.hits.len() > 1) { out.extend([(CommandId::RecordingPreviousHit, "‹ Hit"), (CommandId::RecordingNextHit, "Hit ›")]); }
        out
    }

    /// The header's controls, from the right: the step's code, what stops or starts work, the other view (`whole` is
    /// what the adapter calls the one that shows every step), the steps, and a loop's hits last, as only some steps
    /// have them.
    pub fn controls(&self, recording: bool, cols: usize, whole: &'static str) -> Vec<(CommandId, &'static str)> {
        if self.status.running() { return vec![(CommandId::CancelLineage, "Cancel")]; }
        let mut out = vec![(CommandId::OpenResultCode, "Open Code")];
        if self.graph.is_none() { return out; }
        if recording { out.push((CommandId::CancelRecording, "Stop Recording")); }
        else { out.push((CommandId::RecordValues, "Record")); }
        out.push((CommandId::LineageReplay, if self.view == View::Replay { whole } else { "Replay" }));
        let words = cols >= WORDS;
        out.extend([(CommandId::CanvasLast, "Last", ">|"), (CommandId::CanvasNext, "Next", ">"), (CommandId::CanvasBack, "Back", "<"), (CommandId::CanvasFirst, "First", "|<")]
            .map(|(id, word, sign)| (id, if words { word } else { sign })));
        if self.selected.and_then(|n| self.recorded(n)).is_some_and(|r| r.hits.len() > 1) {
            out.extend([(CommandId::RecordingNextHit, "Hit ›"), (CommandId::RecordingPreviousHit, "‹ Hit")]);
        }
        out
    }

    /// The panel in `cols` columns and `rows` rows, its title's included.
    pub fn plan(&self, cols: usize, rows: usize) -> Plan {
        let below = rows.saturating_sub(1);
        let graph = self.graph.is_some();
        let waits = self.wait.line(&self.status);
        let live = waits.is_some();
        let status = (below > 1).then(|| (waits.unwrap_or_else(|| one_line(&self.status_line())), matches!(self.status, Status::Failed(_))));
        let left = below - usize::from(status.is_some());
        // A short panel keeps the row a second one would take for its list.
        let most = match left.saturating_sub(BODY) { _ if !graph => 0, spare @ 0..=1 => spare, 2..=3 => 1, _ => (left / 8).clamp(2, NARRATION) };
        // No more than the step with the most to say takes, so every step leaves the body in its place.
        let narration = self.graph.iter().flat_map(|g| &g.steps).filter_map(|&n| Some(self.tell(n, cols, most)?.rows.len())).max().unwrap_or(0);
        let left = left - narration;
        let footer = if graph && left > BODY { self.footer(cols) } else { Vec::new() };
        let left = left - usize::from(!footer.is_empty());
        // The chain is what the tab is for: the code around the step takes about a quarter of it.
        let strip = if self.code.is_some() { match left { 0..=11 => 0, 12..=17 => 3, 18..=27 => 5, _ => 7 } } else { 0 };
        let left = left - if strip > 0 { strip + 1 } else { 0 };
        let split = (graph && self.view == View::Replay && cols >= TWO_COLUMNS).then_some(cols / 2);
        let heads = (split.is_some() && left > BODY).then_some(["Steps, from where the value starts", "Values so far"]);
        let from = status.as_ref().map(|(text, _)| width(text) + 3).filter(|from| from + CRUMB <= cols);
        let beside = || if live { Some(self.wait.meter(std::time::Instant::now())) } else { self.breadcrumb().map(|b| one_line(&b)) };
        let crumb = from.and_then(|from| Some((from, ellipsize(&beside()?, cols - from))));
        let notes = if graph { Vec::new() } else { self.notes(cols, status.as_ref().is_none_or(|(text, _)| width(text) > cols)) };
        Plan { status, live, crumb, strip, narration, split, heads, footer, notes }
    }

    /// What the marks mean, the keys, then whose the values are: as many as `cols` columns hold whole.
    fn footer(&self, cols: usize) -> Vec<(String, Option<Badge>)> {
        let values = if self.recording.is_some() { "Values are from your run" } else { "Values are the Agent's examples" };
        let keys = if self.view == View::Replay { "Enter opens the code · r shows every step" } else { "Enter opens the code · r replays" };
        let mut left = cols;
        [("── Verified by Lenz", Some(Badge::Verified)), ("┄┄ Claimed by the Agent", Some(Badge::Claimed)), (keys, None), (values, None)].into_iter()
            .take_while(|(text, _)| { let fits = width(text) <= left; left = left.saturating_sub(width(text) + 3); fits }).map(|(text, badge)| (text.to_owned(), badge)).collect()
    }

    /// What the run reported, and why it failed where the status row does not hold it.
    fn notes(&self, cols: usize, untold: bool) -> Vec<Head> {
        let why = match &self.status { Status::Failed(why) => Some(why), _ => None };
        let said = self.log.iter().chain(self.report.as_ref()).filter(|line| Some(*line) != why).map(|line| (line, false));
        said.chain(why.filter(|_| untold).map(|why| (why, true))).flat_map(|(line, failed)| {
            let line = one_line(line);
            wrapped(&line, cols).into_iter().filter_map(|at| Some((line.get(at)?.trim_end().to_owned(), failed))).collect::<Vec<_>>()
        }).collect()
    }

    /// The step the panel is on in at most `most` rows of `cols` columns.
    pub fn narration(&self, cols: usize, most: usize) -> Option<Narration> {
        self.tell(self.selected?, cols, most)
    }

    fn tell(&self, node: usize, cols: usize, most: usize) -> Option<Narration> {
        if most == 0 { return None; }
        let graph = self.graph.as_ref()?;
        let step = graph.nodes.get(node)?;
        let badge = self.badge(node);
        // The badge with a column of padding at each end, then the name.
        let from = width(badge.label()) + 3;
        let name = ellipsize(&one_line(&step.label), cols.saturating_sub(from) / 2);
        let lead = (from + width(&name) + 2).min(cols);
        // What Lenz itself found about a hand-off it cannot confirm comes before the Agent's words.
        let links = graph.edges.iter().filter(|e| e.to == node && e.support == Support::Claimed).filter_map(|e| e.evidence.as_deref());
        let told: String = links.map(|why| format!("Linked by the {}. ", ellipsize(why, 60))).chain([step.explanation.clone()]).collect();
        // The first row starts after the name, so a word of that width stands in for it.
        let text = format!("{} {}", "x".repeat(lead.saturating_sub(1)), one_line(&told));
        let all = wrapped(&text, cols);
        let rows = all.iter().take(most).enumerate().map(|(n, at)| {
            let start = if n == 0 { lead.min(at.end) } else { at.start };
            let cut = n + 1 == most && all.len() > most;
            let row = text.get(start..if cut { text.len() } else { at.end }).unwrap_or_default().trim_end();
            if cut { ellipsize(row, cols.saturating_sub(if n == 0 { lead } else { 0 })) } else { row.to_owned() }
        }).collect();
        Some(Narration { badge, name, from, lead, rows })
    }

    /// Row `index` of [`Self::rows`] in parts for [`fit`]: the hand-off into it (solid where Lenz confirms it, dashed
    /// where only the Agent says so) or Replay's number, the step's name and value, what it is, and where.
    pub fn row_parts(&self, row: &Row, index: usize, cols: usize) -> Vec<(String, Part)> {
        let lead = match (self.view, row.edge) {
            (View::Replay, _) => format!("{}{:>2}. ", if self.current().is_some_and(|(n, _)| n == row.node) { "▶ " } else { "  " }, index + 1),
            (_, None) => String::new(),
            (_, Some((_, support))) => format!("{}{} ", "  ".repeat(row.depth.saturating_sub(1).min(cols / 8)), if support == Support::Verified { "└─" } else { "└┄" }),
        };
        let mut out = vec![(lead, Part::Dim), (self.name(row.node), Part::Text)];
        if let Some((value, odd)) = self.value(row.node) { out.extend([("  ".into(), Part::Dim), (value, if odd { Part::Changed } else { Part::Value })]); }
        let badge = self.badge(row.node);
        let note = [row.edge.map(|(kind, _)| edge_label(kind).to_owned()), Some(self.what(row.node)), (badge != Badge::Verified).then(|| badge.label().to_lowercase()),
            row.repeat.then(|| "shown above".into())];
        out.push((format!("  {}", note.into_iter().flatten().collect::<Vec<_>>().join(" · ")), Part::Note));
        if let Some((file, line, _)) = self.lines(row.node) { out.push((format!("  {file}:{line}"), Part::Origins)); }
        out
    }

    /// The list in rows of at most `cols` columns: for each, its place in [`Self::rows`] and its parts. A value that does
    /// not fit beside its name goes on rows of its own.
    pub fn list(&self, rows: &[Row], cols: usize) -> Vec<(usize, Vec<(String, Part)>)> {
        rows.iter().enumerate().flat_map(|(i, row)| spread(self.row_parts(row, i, cols), cols).into_iter().map(move |parts| (i, parts))).collect()
    }

    /// Whether a row of the list recedes: its lines changed, Replay has not come to it, or it is shown higher up.
    pub fn recedes(&self, row: &Row) -> bool {
        let ahead = || self.graph.as_ref().is_some_and(|g| !g.steps.iter().take(self.step + 1).any(|&n| n == row.node));
        row.repeat || self.stale(row.node) || self.view == View::Replay && ahead()
    }

    /// The values Replay has seen up to its step, in the order their names first came up.
    pub fn ledger(&self) -> Vec<Entry> {
        let Some(graph) = &self.graph else { return Vec::new() };
        let on = self.current().map(|(n, _)| n);
        let mut out: Vec<(&str, Entry)> = Vec::new();
        for &node in graph.steps.iter().take(self.step + 1) {
            let Some(step) = graph.nodes.get(node) else { continue };
            let file = step.anchor.anchor.file.as_str();
            let reached = self.recorded(node).is_none_or(|r| r.observed != Observed::NotReached);
            let value = if reached { step.after.as_ref().or(step.value.as_ref()).map(|v| one_line(&v.text)) } else { self.value(node).map(|(v, _)| v) };
            let Some(value) = value else { continue };
            let name = one_line(&step.label);
            let known = out.iter().position(|(f, e)| *f == file && e.name == name);
            let was = step.before.as_ref().map(|v| one_line(&v.text)).or_else(|| Some(out.get(known?)?.1.value.clone()));
            let current = on == Some(node);
            let from: Vec<(&str, String)> = graph.edges.iter().filter(|e| e.to == node).map(|e| (edge_label(e.kind), self.name(e.from))).collect();
            let note = match from.first() {
                Some((how, _)) => format!("{how} from {}", from.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(", ")),
                None => self.what(node),
            };
            let entry = Entry { node, was: was.filter(|was| current && reached && *was != value), name, value, note, current };
            match known.and_then(|at| out.get_mut(at)) { Some(at) => at.1 = entry, None => out.push((file, entry)) }
        }
        out.into_iter().map(|(_, entry)| entry).collect()
    }
}

impl Entry {
    /// The entry in parts for [`fit`]: the step's own is marked, and one it changes says from what.
    pub fn parts(&self) -> Vec<(String, Part)> {
        let value = match &self.was { Some(was) => (format!("{was} → {}", self.value), Part::Changed), None => (self.value.clone(), Part::Value) };
        vec![(if self.current { "▸ " } else { "  " }.into(), Part::Dim), (self.name.clone(), Part::Text), ("  ".into(), Part::Dim), value, (format!("  {}", self.note), Part::Origins)]
    }
}

/// A row's parts on as many rows of `cols` columns as its value needs: [`fit`] drops and cuts the rest of it.
pub fn spread(parts: Vec<(String, Part)>, cols: usize) -> Vec<Vec<(String, Part)>> {
    let value = |p: &Part| matches!(p, Part::Value | Part::Changed);
    // What it is and where give way to a value that fits beside the name.
    let wide = |parts: &[(String, Part)]| parts.iter().filter(|(_, p)| !matches!(p, Part::Note | Part::Origins)).map(|(t, _)| width(t)).sum::<usize>();
    let Some((text, part)) = parts.iter().find(|(_, p)| value(p)).filter(|_| wide(&parts) > cols).cloned() else { return vec![fit(parts, cols)] };
    let indent = parts.first().map_or(0, |(lead, _)| width(lead)).min(cols / 3);
    let rest = parts.into_iter().filter(|(_, p)| !value(p)).collect();
    let rows = wrapped(&text, cols.saturating_sub(indent + 2).max(1));
    std::iter::once(fit(rest, cols)).chain(rows.into_iter().map(|at| vec![(" ".repeat(indent + 1), Part::Dim), (text.get(at).unwrap_or_default().trim_end().to_owned(), part)])).collect()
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
