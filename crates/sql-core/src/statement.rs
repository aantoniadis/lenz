//! One statement of a run and what came of it: its state, typed rows, the grid's view and timing.
use std::time::Duration;

use crate::result::{Rows, View};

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
        Self { id, range, sql, state: State::Queued, rows: Rows::default(), view: View::default(), order: Vec::new(), cursor: (0, 0), changes: None, elapsed: None, fetched: None, fetching: false, fetch: 0 }
    }

    /// Recomputes [`Statement::order`] after the rows or the view changed, keeping the cursor in it.
    pub(crate) fn reorder(&mut self) {
        self.order = self.view.order(&self.rows);
        self.cursor.0 = self.cursor.0.min(self.order.len().saturating_sub(1));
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
