//! A plan as a result tab: its steps as rows of a table, the lines that say what stands out, and the controls above it.
use std::fmt::Write;
use std::ops::Range;

use super::points::{Point, points};
use super::{Plan, Spot, Step, StepKind, Way};
use crate::connections::Kind;
use crate::diff::Chip;
use crate::result::{Column, Rows, Value};
use crate::table::Mark;
use crate::{Command, Page, highlight::Lang};
use code_core::host::HostNote;

/// What the commands of a plan do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// The database's own text.
    Text,
    /// The steps that say nothing of their own as well.
    Every,
    /// The notes in the statement, or none.
    Notes,
    /// Selects this step's row.
    Step(usize),
    /// Goes to the selected step's place in the statement.
    Place,
}

/// A line above a result's rows: what it says and what choosing it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub opens: Option<Command>,
    /// It is marked as something to look at.
    pub warn: bool,
}

/// What a worker made of the database's answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Made { plan: Option<Plan>, answer: String, points: Vec<Point>, notes: Vec<HostNote> }

impl Made {
    pub(crate) fn new(plan: Option<Plan>, answer: String, sql: &str) -> Self {
        let points = plan.as_ref().map(points).unwrap_or_default();
        let notes = plan.as_ref().map(|p| super::points::notes(p, &points, sql)).unwrap_or_default();
        Self { plan, answer, points, notes }
    }
}

/// A statement's plan in a result tab.
#[derive(Clone, Debug)]
pub struct Tab {
    pub kind: Kind,
    /// It was asked for by running the statement.
    pub measured: bool,
    /// The request that is on its way; an answer to another is dropped.
    pub(crate) working: Option<u64>,
    /// `None`: the answer is no plan known here, and its text is shown.
    pub plan: Option<Plan>,
    pub(crate) answer: String,
    /// Every step has a row.
    pub every: bool,
    /// The rows stand in the plan's order, so they are drawn as a tree.
    pub(crate) tree: bool,
    /// The step of each row.
    pub(crate) shown: Vec<usize>,
    pub points: Vec<Point>,
    /// What the lines of the statement say at their ends, the first being line 0.
    pub notes: Vec<HostNote>,
    /// The notes are in the statement.
    pub(crate) noted: bool,
    /// The definitions of the views the statement names, until its plan is read.
    pub(crate) views: Vec<(String, String)>,
}

/// The columns, of which those without any value are left out.
const COLUMNS: [&str; 9] = ["Step", "%", "Time ms", "Rows", "Expected", "Read", "Runs", "How", "Detail"];
const SHARE: &str = "%";

impl Tab {
    pub(crate) fn new(kind: Kind, measured: bool, request: u64) -> Self {
        Self { kind, measured, working: Some(request), plan: None, answer: String::new(), every: false, tree: true, shown: Vec::new(), points: Vec::new(), notes: Vec::new(), noted: true, views: Vec::new() }
    }

    pub(crate) fn take(&mut self, made: Made) {
        self.working = None;
        (self.plan, self.answer, self.points, self.notes) = (made.plan, made.answer, made.points, made.notes);
    }

    /// Its rows; `tree`: they stand in the plan's order.
    pub(crate) fn rows(&mut self, tree: bool) -> Rows {
        self.tree = tree;
        let Some(plan) = &self.plan else {
            let mut rows = Rows::new(vec![Column { name: "Plan".into(), declared: Some(String::new()) }]);
            rows.add(self.pages().first().map_or("", |p| p.text.as_str()).lines().map(|l| vec![Value::Text(l.to_owned())]).collect(), false);
            return rows;
        };
        let folded = Folded::new(plan, self.every);
        self.shown = folded.shown.clone();
        let warned: Vec<usize> = self.points.iter().map(|p| p.step).collect();
        let all: Vec<Vec<Value>> = folded.shown.iter().enumerate().filter_map(|(row, i)| {
            let s = plan.steps.get(*i)?;
            let label = format!("{}{}{}", if tree { folded.branch(row) } else { String::new() }, if warned.contains(i) { "▲ " } else { "" }, label(s));
            let count = |n: Option<f64>| n.map_or(Value::Null, whole);
            let time = folded.own.get(*i).copied().filter(|_| s.own.is_some());
            Some(vec![Value::Text(label), time.filter(|_| folded.sum > 0.0).map_or(Value::Null, |t| Value::Real((t / folded.sum * 1000.0).round() / 10.0)), time.map_or(Value::Null, |t| Value::Real(tidy(t))),
                count(s.rows), count(s.expected), count(s.read), if s.runs > 1.0 { whole(s.runs) } else { Value::Null }, words(how(s, plan.measured)), words(detail(s))])
        }).collect();
        let kept: Vec<usize> = (0..COLUMNS.len()).filter(|c| *c == 0 || all.iter().any(|r| r.get(*c).is_some_and(|v| *v != Value::Null))).collect();
        let mut rows = Rows::new(kept.iter().filter_map(|c| COLUMNS.get(*c)).map(|n| Column { name: (*n).to_owned(), declared: Some(String::new()) }).collect());
        rows.add(all.into_iter().map(|r| r.into_iter().enumerate().filter(|(c, _)| kept.contains(c)).map(|(_, v)| v).collect()).collect(), false);
        rows
    }

    /// The step of row `row`.
    pub fn step(&self, row: usize) -> Option<(usize, &Step)> { let i = *self.shown.get(row)?; Some((i, self.plan.as_ref()?.steps.get(i)?)) }

    /// The row of step `step`, or of the one it is folded into.
    pub(crate) fn row_of(&self, step: usize) -> Option<usize> {
        let plan = self.plan.as_ref()?;
        let mut at = Some(step);
        while let Some(i) = at {
            if let Ok(row) = self.shown.binary_search(&i) { return Some(row); }
            at = plan.steps.get(i)?.parent;
        }
        None
    }

    /// The row of the step whose place in the statement holds byte `at` most closely.
    pub(crate) fn row_at(&self, at: usize) -> Option<usize> {
        let plan = self.plan.as_ref()?;
        self.shown.iter().enumerate().filter_map(|(row, i)| match &plan.steps.get(*i)?.spot { Spot::At(r) if r.start <= at && at <= r.end => Some((r.len(), row)), _ => None }).min().map(|(_, row)| row)
    }

    pub(crate) fn place(&self, row: usize) -> Result<Range<usize>, &'static str> {
        match &self.step(row).ok_or("No step is selected")?.1.spot {
            Spot::At(r) => Ok(r.clone()),
            Spot::Unsure => Err("This step fits two places in the statement"),
            Spot::Outside => Err("This step reads a table that the statement does not name"),
            Spot::Nowhere => Err("Nothing in the statement stands for this step"),
        }
    }

    /// How much of its cell the bar of a share fills.
    pub(crate) fn bar(&self, rows: &Rows, row: usize, column: usize) -> Option<f32> {
        if self.plan.is_none() || rows.columns().get(column)?.name != SHARE { return None; }
        match rows.rows().get(row)?.get(column)? { Value::Real(share) => Some((*share as f32 / 100.0).clamp(0.0, 1.0)), _ => None }
    }

    /// The characters a column is drawn with, at least and at most.
    pub(crate) fn width(&self, name: &str) -> (usize, usize) { match name { "Step" => (12, 56), SHARE => (10, 10), "Plan" | "Detail" => (8, 90), _ => (4, 40) } }

    /// The milliseconds it took, or what kind of numbers it has.
    pub(crate) fn verdict(&self) -> String {
        if self.working.is_some() { return if self.measured { "Running it with its steps measured…" } else { "Reading the plan…" }.to_owned(); }
        let Some(plan) = &self.plan else { return "The database's text: Lenz SQL cannot read this plan".to_owned() };
        if self.kind == Kind::Sqlite { return "Not run · SQLite's plan has no numbers".to_owned(); }
        if !plan.measured { return "Not run · expected numbers".to_owned(); }
        plan.total.map_or_else(|| "Run once".to_owned(), |t| format!("Run once · {}", ms(t)))
    }

    pub(crate) fn chips(&self) -> Vec<Chip> {
        let chip = |label: String, command: Option<Command>, on: bool| Chip { label, command, on, mark: Mark::None };
        let mut chips = vec![chip(self.verdict(), None, false)];
        if self.working.is_some() { return chips; }
        if self.plan.as_ref().is_some_and(|p| p.steps.iter().any(|s| s.quiet)) { chips.push(chip("Every step".into(), Some(Command::Plan(Do::Every)), self.every)); }
        if self.plan.as_ref().is_some_and(|p| p.unplaced.is_none()) { chips.push(chip("In the SQL".into(), Some(Command::Plan(Do::Notes)), self.noted)); }
        chips.push(chip("As text".into(), Some(Command::Plan(Do::Text)), false));
        chips
    }

    /// The lines above the rows: what stands out, or that nothing does, and what the plan leaves out.
    pub(crate) fn lines(&self) -> Vec<Line> {
        let Some(plan) = &self.plan else { return Vec::new() };
        let said = |text: &str| Line { text: text.to_owned(), opens: None, warn: false };
        let mut lines: Vec<Line> = self.points.iter().map(|p| Line { text: p.text.clone(), opens: Some(Command::Plan(Do::Step(p.step))), warn: true }).collect();
        if lines.is_empty() && self.kind != Kind::Sqlite { lines.push(said(NOTHING)); }
        if plan.cut { lines.push(said("The plan is longer: these are its first 2,000 steps")); }
        lines.extend(plan.unplaced.map(said));
        lines
    }

    pub(crate) fn summary(&self) -> String {
        if self.working.is_some() || self.plan.is_none() { return self.verdict(); }
        let n = self.plan.as_ref().map_or(0, |p| p.steps.len());
        let hidden = n - self.shown.len().min(n);
        format!("{}{} · {}", crate::diff::plural(self.shown.len(), "step", "steps"), if hidden > 0 { format!(", {hidden} folded") } else { String::new() }, self.verdict())
    }

    /// The plan as the database has it: its steps with all they say, then the answer as it came.
    pub(crate) fn pages(&self) -> Vec<Page> {
        let page = |label: &str, text: String, lang| Page { label: label.to_owned(), text, lang };
        match serde_json::from_str::<serde_json::Value>(&self.answer) {
            Ok(json) if matches!(self.kind, Kind::Postgresql | Kind::Duckdb) => vec![page("Plan", super::text::written(&json), Lang::Plain), page("As Answered", serde_json::to_string_pretty(&json).unwrap_or_else(|_| self.answer.clone()), Lang::Plain)],
            Ok(json) => vec![page("Plan", super::text::lite(&json).unwrap_or_else(|| self.answer.clone()), Lang::Plain)],
            Err(_) => vec![page("Plan", self.answer.clone(), Lang::Plain)],
        }
    }
}

/// Said when no rule speaks.
pub const NOTHING: &str = "Nothing stands out.";

fn words(text: String) -> Value { if text.is_empty() { Value::Null } else { Value::Text(text) } }
/// A count without its fraction.
fn whole(n: f64) -> Value { Value::Integer(n.round().clamp(0.0, 9e18) as i64) }
/// Three digits that count.
fn tidy(ms: f64) -> f64 { let by = if ms >= 100.0 { 1.0 } else if ms >= 10.0 { 10.0 } else if ms >= 1.0 { 100.0 } else { 1000.0 }; (ms * by).round() / by }
pub(super) fn ms(t: f64) -> String { if t >= 10_000.0 { format!("{:.1} s", t / 1000.0) } else { format!("{} ms", tidy(t)) } }

/// What a step is called: what it does, and to which table.
pub(super) fn label(s: &Step) -> String {
    let table = || s.table.as_ref().map_or(String::new(), |t| match t.alias.as_deref().map(|a| plain(a, &t.name)) {
        Some(a) if !a.eq_ignore_ascii_case(&t.name) => format!("{} {a}", t.name),
        _ => t.name.clone(),
    });
    let of = |what: &str| format!("{what} {}", table()).trim_end().to_owned();
    match s.kind {
        StepKind::Read if s.table.is_none() => format!("Read {}", spoken(&s.name)),
        StepKind::Read if s.table.as_ref().is_some_and(|t| own_table(&t.name)) => "Read rows kept aside".into(),
        StepKind::Read => of("Read"),
        StepKind::Join => "Join".into(),
        StepKind::Group => "Group".into(),
        StepKind::Window => "Window".into(),
        StepKind::Sort => "Sort".into(),
        StepKind::Limit => "Limit".into(),
        StepKind::Subquery => "Subquery".into(),
        StepKind::Cte => format!("WITH {}", s.detail).trim_end().to_owned(),
        StepKind::Write => of("Write to"),
        StepKind::Other => spoken(&s.name),
    }
}

/// A table DuckDB makes for itself while it carries out a statement.
fn own_table(name: &str) -> bool { name.starts_with("__duckdb") }

/// A step's name that a database writes as `UNGROUPED_AGGREGATE`, in words.
pub(super) fn spoken(name: &str) -> String {
    if name.chars().any(char::is_lowercase) { return name.to_owned(); }
    let words = name.replace('_', " ").to_lowercase();
    let mut all = words.chars();
    all.next().map_or(words.clone(), |c| c.to_uppercase().chain(all).collect())
}

/// An alias as the statement has it: PostgreSQL adds a number to one it met before.
fn plain<'a>(alias: &'a str, table: &str) -> &'a str { if alias.eq_ignore_ascii_case(table) { alias } else { super::place::base(alias) } }

/// By which index a table is read; some are only described, and DuckDB names none.
pub(super) fn by(index: &str) -> String {
    match index.trim() { "" => "by an index".into(), i if i.starts_with("made") => format!("by an index {i}"), i if i.contains(' ') => format!("by {i}"), i => format!("by index {i}") }
}

/// How a step does it, and what is to be known of its numbers and place.
fn how(s: &Step, measured: bool) -> String {
    let mut all: Vec<String> = Vec::new();
    match (&s.kind, &s.way) {
        (_, Way::Whole) => all.push("whole table".into()),
        (_, Way::Index(i)) => all.push(by(i)),
        (StepKind::Join, _) => all.push(s.name.replace('_', " ").to_lowercase()),
        _ => {}
    }
    if s.parts > 1 { all.push(format!("{} partitions", s.parts)); }
    if let Some(kb) = s.disk { all.push(format!("{} on disk", size(kb))); }
    if s.stopped && measured && s.expected.zip(s.rows).is_some_and(|(e, r)| r < e) { all.push("stopped early".into()); }
    if s.rounded { all.push("rows rounded".into()); }
    if s.kind == StepKind::Read && s.table.as_ref().is_some_and(|t| !own_table(&t.name)) {
        match s.spot { Spot::Unsure => all.push("in two possible places".into()), Spot::Outside => all.push("not in this statement".into()), _ => {} }
    }
    all.join(" · ")
}

pub(super) fn size(kb: f64) -> String { if kb >= 1024.0 * 1024.0 { format!("{:.1} GB", kb / 1024.0 / 1024.0) } else if kb >= 1024.0 { format!("{:.0} MB", kb / 1024.0) } else { format!("{kb:.0} KB") } }

/// The database's own name for a step and what it says of it.
fn detail(s: &Step) -> String {
    // The name is said already where it is the step's own.
    let mut out = if s.kind == StepKind::Other || s.name == label(s) { String::new() } else { s.name.clone() };
    if !s.detail.is_empty() && s.kind != StepKind::Cte { let _ = write!(out, "{}{}", if out.is_empty() { "" } else { " · " }, s.detail); }
    out
}

/// The steps with a row: the others' time counts for the one above them.
pub(super) struct Folded { pub shown: Vec<usize>, pub own: Vec<f64>, pub sum: f64, depth: Vec<usize> }

impl Folded {
    pub fn new(plan: &Plan, every: bool) -> Self {
        let n = plan.steps.len();
        // The row each step counts for, and its depth among the rows.
        let (mut into, mut depth, mut own, mut shown) = (vec![0; n], vec![0; n], vec![0.0; n], Vec::new());
        for (i, s) in plan.steps.iter().enumerate() {
            let up = s.parent.filter(|p| *p < i).and_then(|p| into.get(p).copied());
            let row = match up { Some(up) if s.quiet && !every => up, _ => i };
            if let Some(x) = into.get_mut(i) { *x = row; }
            if row == i {
                let deep = up.and_then(|u| depth.get(u).copied()).map_or(0, |d: usize| d + 1);
                if let Some(d) = depth.get_mut(i) { *d = deep; }
                shown.push(i);
            }
            if let (Some(t), Some(o)) = (s.own, own.get_mut(row)) { *o += t; }
        }
        let sum = own.iter().sum();
        let depth = shown.iter().filter_map(|i| depth.get(*i).copied()).collect();
        Self { shown, own, sum, depth }
    }

    /// The lines of the tree before row `row`'s label.
    fn branch(&self, row: usize) -> String {
        let at = |r: usize| self.depth.get(r).copied();
        let Some(deep) = at(row).filter(|d| *d > 0) else { return String::new() };
        // Whether a row further down goes on at each depth, before the tree leaves it. Looking stops soon in a deep plan.
        let mut goes_on = vec![false; deep + 1];
        let mut least = usize::MAX;
        for d in self.depth.iter().skip(row + 1).copied() {
            if d <= deep && d < least && let Some(g) = goes_on.get_mut(d) { *g = true; }
            least = least.min(d);
            if least <= 1 { break; }
        }
        // Past this many levels the tree would take all of its column.
        let from = deep.saturating_sub(12).max(1);
        let mut out = if from > 1 { "… ".to_owned() } else { String::new() };
        for d in from..deep { out += if goes_on.get(d) == Some(&true) { "│ " } else { "  " }; }
        out + if goes_on.get(deep) == Some(&true) { "├ " } else { "└ " }
    }
}
