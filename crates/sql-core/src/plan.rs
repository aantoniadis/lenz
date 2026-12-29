//! A statement's plan as one tree for all databases: what each step reads, joins, groups or sorts, the rows expected
//! and found, its own time, and its place in the statement. A reader for each database makes the steps; [`place`] finds
//! their places. All of it runs on a worker, from what `EXPLAIN` answered.
use std::collections::BTreeSet;
use std::ops::Range;

use code_core::sql_metadata::Catalog;

use crate::connections::Kind;

mod duckdb;
mod plain;
pub(crate) mod place;
mod points;
mod postgres;
pub(crate) mod sources;
pub mod tab;
mod text;
#[cfg(test)]
mod tests;

/// The steps a plan keeps: past them it is cut, and says so.
pub const STEPS: usize = 2000;

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum StepKind { Read, Join, Group, Window, Sort, Limit, Subquery, Cte, Write, Other }

/// How a table is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way { Whole, Index(String), Other }

/// Where a step is in the statement, else why it is not marked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    At(Range<usize>),
    /// Two places fit equally well, or none well enough.
    Unsure,
    /// It reads a table the statement does not name: one of a view's.
    Outside,
    /// Nothing in the statement stands for it.
    Nowhere,
}

/// The table a step reads or writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table { pub schema: Option<String>, pub name: String, pub alias: Option<String> }

/// One step of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub kind: StepKind,
    /// The database's own name for it.
    pub name: String,
    pub parent: Option<usize>,
    pub table: Option<Table>,
    pub way: Way,
    /// Its condition, join, keys or name, as the database writes them.
    pub detail: String,
    /// Rows expected and found, over all its runs; `rounded`: the database gave a mean, multiplied here.
    pub expected: Option<f64>,
    pub rows: Option<f64>,
    pub rounded: bool,
    /// Rows looked at to find those.
    pub read: Option<f64>,
    pub runs: f64,
    /// Milliseconds spent in it alone, and with all under it.
    pub own: Option<f64>,
    pub all: Option<f64>,
    /// Kilobytes it wrote to disk for want of memory.
    pub disk: Option<f64>,
    /// It may have been stopped before its end, by a limit or a subquery with enough rows.
    pub stopped: bool,
    /// It says nothing of its own: shown with every step only.
    pub quiet: bool,
    /// It is carried out apart from the step above it: a subquery's or a common table expression's.
    pub aside: bool,
    /// The partitions it stands for.
    pub parts: usize,
    pub spot: Spot,
}

impl Step {
    fn new(kind: StepKind, name: impl Into<String>, parent: Option<usize>) -> Self {
        Self { kind, name: name.into(), parent, table: None, way: Way::Other, detail: String::new(), expected: None, rows: None, rounded: false, read: None, runs: 1.0,
            own: None, all: None, disk: None, stopped: false, quiet: false, aside: false, parts: 1, spot: Spot::Nowhere }
    }
}

/// What a step that reads says of its table: what [`place`] compares.
#[derive(Clone, Debug, Default)]
struct Evidence {
    words: sources::Words,
    /// What its conditions say that the database may have added itself.
    bounds: sources::Words,
    /// Its columns that its conditions compare with another table's.
    joined: BTreeSet<String>,
    /// The columns it hands on, and what they tell.
    shown: Option<BTreeSet<String>>,
    shows: Shows,
    /// The name of the common table expression whose rows it reads.
    cte: Option<String>,
    /// The database says only a part of its conditions.
    partial: bool,
    /// What it reads cannot be told from what it says.
    lost: bool,
}

/// What the columns a read hands on tell of those the statement needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shows { #[default] Nothing, Needed, NeededOrAll }

/// A plan with its places.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Each step after the one above it.
    pub steps: Vec<Step>,
    /// It ran: rows and times are what was found.
    pub measured: bool,
    /// The milliseconds the database says it took.
    pub total: Option<f64>,
    /// Why no step has a place.
    pub unplaced: Option<&'static str>,
    /// Steps were left out past [`STEPS`].
    pub cut: bool,
}

/// Shown when the parser cannot read the statement.
pub const UNREAD: &str = "Lenz SQL cannot read this statement, so the plan has no marks in it";

/// Reads what `EXPLAIN` answered for `sql` on a database of `kind`: `None` when it is not a plan known here.
/// `views`: the names and definitions of the database's views, for a statement that names one.
pub fn read(kind: Kind, sql: &str, answer: &str, measured: bool, catalog: Option<&Catalog>, views: &[(String, String)]) -> Option<Plan> {
    let (mut steps, mut evidence, total, cut) = match kind {
        Kind::Postgresql => postgres::steps(answer)?,
        Kind::Duckdb => duckdb::steps(answer)?,
        Kind::Sqlite => plain::sqlite(answer)?,
        Kind::Redshift => plain::redshift(answer)?,
    };
    stopped(&mut steps);
    let mut found = sources::sources(sql, kind, catalog, views);
    if let (Some(found), Kind::Sqlite) = (&found, kind) { plain::resolve(&mut steps, &mut evidence, found); }
    if let Some(found) = &mut found { place::place(&mut steps, &mut evidence, found); }
    Some(Plan { steps, measured, total, unplaced: found.is_none().then_some(UNREAD), cut })
}

/// What a reader answers: the steps, what those that read say, the milliseconds in all, and whether some were left out.
type Steps = (Vec<Step>, Vec<Evidence>, Option<f64>, bool);

/// Marks the steps that a limit or a subquery may stop before their end: those above the first that reads everything
/// before it answers.
fn stopped(steps: &mut [Step]) {
    for i in 0..steps.len() {
        let Some(up) = steps.get(i).and_then(|s| s.parent).and_then(|p| steps.get(p)) else { continue };
        let whole = matches!(up.kind, StepKind::Sort | StepKind::Group | StepKind::Write) || matches!(up.name.as_str(), "Hash" | "CTE") && up.kind != StepKind::Cte;
        let limited = up.kind == StepKind::Limit || matches!(up.kind, StepKind::Subquery) || up.name.starts_with("Merge Join");
        let stops = limited || up.stopped && !whole;
        if let Some(s) = steps.get_mut(i) { s.stopped = stops && s.kind != StepKind::Cte; }
    }
}
