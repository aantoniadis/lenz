//! One statement of a run and what came of it: its state, typed rows, the grid's view and timing.
use std::time::Duration;

use std::sync::Arc;

use crate::{chart::{Chart, Plot}, export, result::{Rows, View}};

/// One statement of a run, and what came of it.
#[derive(Debug)]
pub struct Statement {
    /// The transport's identity for it; replies naming another are stale.
    pub id: u64,
    /// Its bytes in its file's text as the run read it.
    pub range: std::ops::Range<usize>,
    pub sql: String,
    pub state: State,
    pub rows: Rows,
    pub view: View,
    /// The fetched rows in the view's order, as indices; kept current with the rows and the view.
    pub order: Vec<usize>,
    /// The grid's selected row (in the view's order) and column.
    pub cursor: (usize, usize),
    /// The other corner of a selected rectangle, the cursor being one; `None`: the cursor's cell alone.
    pub anchor: Option<(usize, usize)>,
    /// Rows changed, for a statement without columns.
    pub changes: Option<u64>,
    /// Client time until it finished or its first page arrived.
    pub elapsed: Option<Duration>,
    /// Client time of later pages, all together.
    pub fetched: Option<Duration>,
    /// A Fetch More is waiting for its page.
    pub fetching: bool,
    /// The number of the last fetch asked for, to stop it alone.
    pub(crate) fetch: u64,
    /// The chart last chosen for this result, kept while the table shows.
    pub chart: Option<Chart>,
    /// The chart drawn in place of the table, computed again when the rows or the view change; `None`: the table.
    pub plot: Option<Arc<Plot>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Queued,
    Running,
    Done,
    Failed(String),
    Stopped,
    /// Not run: an earlier statement failed or the run was stopped.
    Skipped,
}

impl Statement {
    pub(crate) fn new(id: u64, range: std::ops::Range<usize>, sql: String) -> Self {
        Self { id, range, sql, state: State::Queued, rows: Rows::default(), view: View::default(), order: Vec::new(), cursor: (0, 0), anchor: None, changes: None, elapsed: None, fetched: None, fetching: false, fetch: 0,
            chart: None, plot: None }
    }

    /// Recomputes [`Statement::order`] after the rows or the view changed, keeping the cursor in it.
    pub(crate) fn reorder(&mut self) {
        self.order = self.view.order(&self.rows);
        self.cursor.0 = self.cursor.0.min(self.order.len().saturating_sub(1));
        if self.plot.is_some() { self.replot(); }
    }

    /// Draws [`Statement::chart`] from the rows in the view.
    pub(crate) fn replot(&mut self) {
        self.plot = self.chart.as_ref().map(|c| Arc::new(c.plot(&self.rows, &self.order)));
    }

    /// The selected rows (in the view's order) and columns.
    pub fn selection(&self) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let (a, c) = (self.anchor.unwrap_or(self.cursor), self.cursor);
        (a.0.min(c.0)..a.0.max(c.0) + 1, a.1.min(c.1)..a.1.max(c.1) + 1)
    }

    pub fn selected(&self, row: usize, column: usize) -> bool {
        let (rows, columns) = self.selection();
        rows.contains(&row) && columns.contains(&column)
    }

    /// The selection as tab-separated text, a line per row, with the column names first when `headers`: NULL is an
    /// empty field, a field holding a tab, a line break or a quote is quoted. A single value without headers is its
    /// text as it is.
    pub fn copy_text(&self, headers: bool) -> String {
        let (rows, columns) = self.selection();
        let columns = columns.start..columns.end.min(self.rows.columns().len());
        let cell = |r: usize, c: usize| self.order.get(r).and_then(|&r| self.rows.rows().get(r)?.get(c)).map_or(String::new(), export::text);
        if !headers && rows.len() == 1 && columns.len() == 1 { return cell(rows.start, columns.start); }
        let field = |text: String| export::field(&text, '\t');
        let names = headers.then(|| columns.clone().map(|c| field(self.rows.columns()[c].name.clone())).collect::<Vec<_>>().join("\t"));
        let lines = rows.filter(|&r| r < self.order.len()).map(|r| columns.clone().map(|c| field(cell(r, c))).collect::<Vec<_>>().join("\t"));
        names.into_iter().chain(lines).collect::<Vec<_>>().join("\n")
    }

    /// The line under the result: rows, its client time, and later fetches.
    pub fn summary(&self) -> String {
        let time = self.elapsed.map(seconds).unwrap_or_default();
        let fetched = self.fetched.map(|f| format!(" + fetched in {}", seconds(f))).unwrap_or_default();
        match &self.state {
            State::Queued => "Waiting".into(),
            State::Running => "Running…".into(),
            State::Skipped => "Not run".into(),
            State::Stopped => format!("Stopped after {time}"),
            State::Failed(_) => format!("Failed after {time}"),
            State::Done if self.rows.columns().is_empty() => match self.changes {
                Some(n) => format!("{n} rows changed · {time} client time"),
                None => format!("Done · {time} client time"),
            },
            State::Done => {
                let rows = self.rows.len();
                let more = if self.rows.truncated { " (truncated at the result bound)" } else if self.rows.more { "+" } else { "" };
                format!("{rows}{more} rows · {time} client time{fetched}")
            }
        }
    }
}

/// Seconds with one decimal under a minute, else minutes and seconds.
pub fn seconds(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 60.0 { format!("{s:.1} s") } else { format!("{}:{:02} min", d.as_secs() / 60, d.as_secs() % 60) }
}
