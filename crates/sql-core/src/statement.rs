//! One statement of a run and what came of it: its state, typed rows, the grid's view and timing.
use std::time::{Duration, Instant};

use std::sync::Arc;

use crate::{Command, answer::{ANSWERED, Answer}, chart::{Chart, Plot}, diff::Diff, export, mark::Marked, plan::tab::Tab, result::{Column, Only, Rows, Value, View}, saved::Saved, table::{Editable, Edits, Mark, Role, Source}};

/// Why a result kept through a run of its file cannot reach its table or fetch.
pub(crate) const EARLIER: &str = "Kept from an earlier run";
/// Why a comparison cannot do what a statement's own result does.
pub(crate) const COMPARED: &str = "This is a comparison: show one of its results first";
/// Why a plan cannot do what a statement's own result does.
pub(crate) const PLANNED: &str = "This is a plan: show a result first";
/// The memory a window's kept results take together at most.
pub(crate) const MAX_KEPT: usize = 256 << 20;

/// The most values the selection's numbers are summed over ([`Statement::selection_stats`]).
pub const STATS_CELLS: usize = 250_000;

/// One statement of a run, and what came of it.
#[derive(Debug)]
pub struct Statement {
    /// The transport's identity for it; replies naming another are stale.
    pub id: u64,
    /// Its bytes in its file's text as the run read it.
    pub range: std::ops::Range<usize>,
    pub sql: String,
    pub state: State,
    /// Shared with the comparisons made of them.
    pub rows: Arc<Rows>,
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
    /// The places marked on the chart, and their name when they were: a mark whose name changes is gone.
    pub mark: Option<(Marked, String)>,
    /// The table it reads its rows from as they are, if it is a plain SELECT of one table.
    pub source: Option<Source>,
    /// Its columns against its table, once the table was described: edits, foreign keys.
    pub edit: Option<Editable>,
    /// Why its table could not be described, when it could not.
    pub edit_error: Option<&'static str>,
    /// Edits staged on its rows until Apply.
    pub edits: Edits,
    /// The whole result's row count, once Count Rows read it; or why it could not.
    pub total: Option<Result<u64, String>>,
    /// Fetch All: each page asks for the next until the result ends or reaches its bound.
    pub fetch_all: bool,
    /// Kept through later runs of its file (Keep Result).
    pub kept: bool,
    /// Its file ran again since: nothing ties it to the file's text any more.
    pub earlier: bool,
    /// When it was run.
    pub at: Instant,
    /// What an agent said of it, when it is an agent's.
    pub answer: Option<Box<Answer>>,
    /// The two results it compares, when it is a comparison: its rows are lines of this, and [`Statement::rows`] has
    /// its columns alone.
    pub diff: Option<Box<Diff>>,
    /// The plan it shows, when it is one: its rows are the plan's steps.
    pub plan: Option<Box<Tab>>,
    /// Its table's primary key, as columns of it, kept when nothing reaches its table any more.
    pub(crate) key: Vec<usize>,
    /// The chart the lines above it in its file hold, which it draws.
    pub saved: Option<Box<Saved>>,
    /// Its text in the file, where values were put in for its parameters.
    pub(crate) written: Option<String>,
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
    pub(crate) fn new(id: u64, range: std::ops::Range<usize>, sql: String, at: Instant) -> Self {
        Self { id, range, sql, state: State::Queued, rows: Arc::default(), view: View::default(), order: Vec::new(), cursor: (0, 0), anchor: None, changes: None, elapsed: None, fetched: None, fetching: false, fetch: 0,
            chart: None, plot: None, mark: None, source: None, edit: None, edit_error: None, edits: Edits::default(), total: None, fetch_all: false, kept: false, earlier: false, at, answer: None, diff: None, plan: None, key: Vec::new(), saved: None, written: None }
    }

    /// Its file runs again while it is kept: its rows, view and chart stay, and nothing reaches its table any more.
    pub(crate) fn outlive(&mut self) {
        self.earlier = true;
        self.key = self.primary_key();
        self.end_rows();
        (self.fetching, self.fetch_all) = (false, false);
        (self.edit, self.edit_error) = (None, Some(EARLIER));
        if !self.edits.is_empty() || self.edits.typing.is_some() {
            self.edits = Edits::default();
            self.reorder();
        }
    }

    /// No more rows come: those fetched stay.
    pub(crate) fn end_rows(&mut self) {
        // Rows a comparison shares are not copied for nothing.
        if self.rows.more { Arc::make_mut(&mut self.rows).end(); }
    }

    /// The columns that are its table's primary key, when it shows the whole of it.
    pub(crate) fn primary_key(&self) -> Vec<usize> {
        let Some(e) = &self.edit else { return self.key.clone() };
        let key: Vec<usize> = (0..self.rows.columns().len()).filter(|c| matches!(self.column_role(*c), Some(Role::Key(_)))).collect();
        if key.len() == e.info.primary_key.len() { key } else { Vec::new() }
    }

    /// Its first page (with `columns`) or a later one; whether more can be fetched and held.
    pub(crate) fn page(&mut self, columns: Option<Vec<Column>>, rows: Vec<Vec<Value>>, more: bool, changes: Option<u64>, elapsed: Duration) -> bool {
        if let Some(columns) = columns {
            self.rows = Arc::new(Rows::new(columns));
            (self.state, self.elapsed, self.changes) = (State::Done, Some(elapsed), changes);
        } else {
            self.fetched = Some(self.fetched.unwrap_or_default() + elapsed);
            self.fetching = false;
        }
        let keep = Arc::make_mut(&mut self.rows).add(rows, more);
        self.reorder();
        keep
    }

    /// A fetch that failed or was stopped: the rows fetched stay. What to say of it.
    pub(crate) fn fetch_failed(&mut self, error: &str) -> String {
        (self.fetching, self.fetch_all) = (false, false);
        self.end_rows();
        match crate::restarted(error) {
            Some(why) => format!("Stopped fetching; the rows fetched stay; {why}"),
            None if error.contains("interrupt") => "Stopped fetching; the rows fetched stay".to_owned(),
            None => error.to_owned(),
        }
    }

    /// Why what needs the session of the user's own run cannot reach its table, if not.
    pub(crate) fn unlinked(&self) -> Option<&'static str> { if self.diff.is_some() { Some(COMPARED) } else if self.plan.is_some() { Some(PLANNED) } else if self.earlier { Some(EARLIER) } else { self.answer.as_ref().map(|_| ANSWERED) } }

    /// Recomputes [`Statement::order`] after the rows or the view changed, keeping the cursor in it.
    pub(crate) fn reorder(&mut self) {
        // Out of the plan's order its rows are no tree.
        if let Some(tab) = &mut self.plan {
            let tree = self.view == View::default();
            if tab.tree != tree { self.rows = Arc::new(tab.rows(tree)); }
        }
        self.order = match &self.diff { Some(diff) => diff.order(&self.view), None => self.view.order(&self.rows) };
        // Rows to insert follow the fetched ones, whatever the order.
        self.order.extend(self.rows.len()..self.rows.len() + self.edits.added.len());
        self.cursor.0 = self.cursor.0.min(self.order.len().saturating_sub(1));
        if self.plot.is_some() { self.replot(); }
    }

    /// Draws [`Statement::chart`] from the rows in the view.
    pub(crate) fn replot(&mut self) {
        self.plot = self.chart.as_ref().map(|c| Arc::new(c.plot(&self.rows, &self.order)));
        // Other rows or settings may leave other places there; a pivot's cell keeps its mark where it goes.
        if let Some((mark, name)) = &mut self.mark && mark.from == mark.to && let Some(crate::chart::Plot { shape: crate::chart::Shape::Table(t), .. }) = self.plot.as_deref()
            && let Some(there) = t.find(name) { *mark = there; }
        let plot = self.plot.as_ref();
        self.mark.take_if(|(mark, name)| plot.and_then(|p| p.mark_name(mark)).as_ref() != Some(name));
    }

    /// Marks places on the chart, or none.
    pub(crate) fn set_mark(&mut self, mark: Option<Marked>) {
        self.mark = mark.and_then(|m| Some((m, self.plot.as_ref()?.mark_name(&m)?)));
    }

    /// Shows the table with the rows behind the mark alone.
    pub(crate) fn show_marked(&mut self) {
        let (Some((mark, name)), Some(plot), Some(chart)) = (&self.mark, &self.plot, &self.chart) else { return };
        let rows = crate::mark::rows_behind(chart, plot, mark, &self.rows, &self.order);
        self.view.only = Some(Only { name: name.clone(), rows: rows.into() });
        (self.plot, self.cursor, self.anchor) = (None, (0, 0), None);
        self.reorder();
    }

    /// What a cell writes of its value. A plan's numbers are to be read: their digits in groups, and nothing where a step
    /// has none.
    pub fn written<'a>(&self, value: &'a Value) -> std::borrow::Cow<'a, str> {
        match value {
            Value::Null if self.plan.is_some() => "".into(),
            Value::Integer(n) if self.plan.is_some() && *n >= 0 => crate::diff::grouped(*n as usize).into(),
            _ => value.display(),
        }
    }

    /// The value fetched row `row` shows in column `column`: an edit staged on it, else as fetched.
    pub fn shown_value(&self, row: usize, column: usize) -> Option<&Value> {
        if let Some(diff) = &self.diff { return diff.value(row, column); }
        if let Some(added) = row.checked_sub(self.rows.len()) { return self.edits.added.get(added)?.get(column); }
        self.edits.cells.get(&(row, column)).or_else(|| self.rows.rows().get(row)?.get(column))
    }

    /// The value a comparison's changed cell had before, shown as `before → after`.
    pub fn was(&self, row: usize, column: usize) -> Option<&Value> { self.diff.as_ref()?.was(row, column) }

    /// What fetched row `row` holds in `column` as a value to copy: a changed cell has both of its values.
    pub(crate) fn copied_value(&self, row: usize, column: usize) -> Option<std::borrow::Cow<'_, Value>> {
        let value = self.shown_value(row, column)?;
        Some(match self.was(row, column) { Some(was) => std::borrow::Cow::Owned(Value::Text(format!("{} → {}", was.display(), value.display()))), None => std::borrow::Cow::Borrowed(value) })
    }

    /// What it is, in full, for its tab under the pointer: its text on one line, or the results it compares.
    pub fn tip(&self) -> String { if self.diff.is_some() { self.title() } else { self.sql.split_whitespace().collect::<Vec<_>>().join(" ") } }

    /// The tab's title: an answer's, its table's name for a plain SELECT of one table, else its text on one line.
    pub fn title(&self) -> String {
        if let Some(answer) = &self.answer { return format!("{} {}", answer.mark, answer.title); }
        if let Some(diff) = &self.diff { return diff.title(); }
        if self.plan.is_some() { return format!("Plan · {}", self.text().split_whitespace().take(12).collect::<Vec<_>>().join(" ")); }
        if let Some(saved) = self.saved.as_ref().filter(|s| !s.title.is_empty()) { return saved.title.clone(); }
        if let Some(source) = &self.source { return source.table.name().to_owned(); }
        self.sql.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// What the database is sent for it.
    pub(crate) fn sent(&self) -> String { match &self.plan { Some(tab) => crate::meta::plan_query(tab.kind, &self.sql, tab.measured), None => self.sql.clone() } }

    /// Its text as its file has it.
    pub(crate) fn text(&self) -> &str { self.written.as_deref().unwrap_or(&self.sql) }

    /// The line above its rows, if something is to be said of them: an answer's, which opens in full, or why the chart its
    /// file holds is not drawn.
    pub fn strip(&self) -> Option<(String, Option<crate::Command>)> {
        if let Some(answer) = &self.answer { return Some((answer.line(), Some(crate::Command::AboutAnswer))); }
        let why = self.saved.as_ref()?.problem.as_ref()?;
        Some((format!("The saved chart is not drawn: {why}"), None))
    }

    /// Its chart as a file's line, while it draws one.
    pub(crate) fn chart_line(&self) -> Option<String> {
        let (plot, chart) = (self.plot.as_ref().filter(|p| p.problem.is_none())?, self.chart.as_ref()?);
        Some(crate::saved::line(chart, self.rows.columns(), &chart.settings(plot)))
    }

    /// Draws the chart its file holds, once its first rows came.
    pub(crate) fn draw_saved(&mut self) {
        let Some(mut saved) = self.saved.take() else { return };
        match saved.wish.clone().and_then(|w| w.on(self)) {
            Ok(chart) => { self.chart = Some(chart); self.replot(); }
            Err(why) => saved.problem = Some(why),
        }
        self.saved = Some(saved);
    }

    /// What result column `column` is to its table, once the table was described.
    pub fn column_role(&self, column: usize) -> Option<Role> {
        let e = self.edit.as_ref()?;
        let Some(name) = e.column_name(column) else { return Some(Role::Computed) };
        if let Some(at) = e.info.primary_key.iter().position(|k| k == name) { return Some(Role::Key(at + 1)); }
        if let Some(fk) = e.info.foreign_keys.iter().find(|f| f.columns.iter().any(|c| c == name)) { return Some(Role::Reference(fk.table.clone())); }
        Some(Role::Column)
    }

    /// Whether column `column` names rows rather than measures them: its table's key or a reference, else, when no table
    /// says so (a join, a computed result), a name such as `id` or `customer_id`.
    pub(crate) fn is_key(&self, column: usize) -> bool {
        match self.column_role(column) {
            Some(Role::Key(_) | Role::Reference(_)) => true,
            Some(Role::Column) => false,
            Some(Role::Computed) | None => self.rows.columns().get(column).is_some_and(|c| {
                let name = c.name.to_lowercase();
                // `customerId` and `customerID`, not `PAID`.
                let camel = c.name.strip_suffix("Id").or_else(|| c.name.strip_suffix("ID")).is_some_and(|rest| rest.ends_with(|c: char| c.is_lowercase()));
                name == "id" || name == "uuid" || name.ends_with("_id") || camel
            }),
        }
    }

    /// The chart a result opens with: its measures, without the columns that only name rows, unless it has no other.
    pub(crate) fn first_chart(&self) -> crate::chart::Chart {
        let mut chart = crate::chart::Chart::guess(&self.rows);
        if chart.ys.iter().any(|&y| !self.is_key(y)) { chart.ys.retain(|&y| !self.is_key(y)); }
        chart
    }

    /// Its pivot table when it is shown.
    pub(crate) fn pivot(&self) -> Option<&crate::pivot::Table> { match &self.plot.as_ref()?.shape { crate::chart::Shape::Table(t) => Some(t), _ => None } }

    pub(crate) fn pivoted(&self) -> bool { self.pivot().is_some() }

    /// What folds the marked line, or the one it is in, or sorts by the marked column.
    pub(crate) fn pivot_mark(&self, fold: bool) -> Option<crate::pivot::Set> {
        let crate::chart::Spot::Cell(column, line) = self.mark.as_ref().filter(|_| self.pivoted())?.0.to else { return None };
        let table = self.pivot()?;
        Some(if fold { crate::pivot::Set::Fold(table.folding(line).unwrap_or(line)) } else { crate::pivot::Set::Order(column) })
    }

    /// The pivot table for a file, every line open.
    pub(crate) fn pivot_rows(&self, totals: bool) -> Option<(Vec<String>, Vec<Vec<Value>>)> {
        let mut chart = self.chart.clone().filter(|_| self.pivoted())?;
        chart.pivot.closed.clear();
        chart.pivot.bare = !totals;
        Some(chart.table(&self.rows, &self.order).0.rows(totals))
    }

    /// The pivot table a result opens with: its measures by the columns that repeat.
    pub(crate) fn first_pivot(&self) -> crate::chart::Chart {
        crate::chart::Chart::first_pivot(&self.rows, &self.order, self.first_chart().ys)
    }

    /// Changes the shown chart, or makes it a pivot table.
    pub(crate) fn set_chart(&mut self, command: &Command) {
        use crate::chart::Kind;
        match command {
            Command::ShowPivot | Command::ChartKind(Kind::Pivot) => {
                // A chart nobody changed yet was only a proposal.
                if self.chart.as_ref().is_none_or(|c| *c == self.first_chart()) { self.chart = Some(self.first_pivot()); }
                if let Some(chart) = &mut self.chart { chart.set(&Command::ChartKind(Kind::Pivot)); }
                if self.view.only.take().is_some() { self.reorder(); }
            }
            Command::FoldLine | Command::SortLines => if let Some(set) = self.pivot_mark(*command == Command::FoldLine) {
                // A closed line takes the mark that was inside it, so the same key opens it again.
                if let (crate::pivot::Set::Fold(line), Some((mark, _))) = (&set, &self.mark) && let crate::chart::Spot::Cell(column, at) = mark.to && at != *line {
                    self.set_mark(Some(Marked::at(crate::chart::Spot::Cell(column, *line))));
                }
                return self.set_chart(&Command::Pivot(set));
            },
            Command::Pivot(set) => {
                let table = self.plot.as_ref().and_then(|p| match &p.shape { crate::chart::Shape::Table(t) => Some(t), _ => None });
                if let Some(chart) = &mut self.chart { chart.set_pivot(set, table); }
            }
            command => if let Some(chart) = &mut self.chart { chart.set(command); },
        }
        self.replot();
    }

    /// The selection's numbers summed up, when it holds more than one value: how many, their sum, mean, least and
    /// greatest ("12 selected · Σ 340 · avg 28.3 · min 1 · max 99").
    pub fn selection_stats(&self) -> Option<String> {
        let (rows, columns) = self.selection();
        let cells = rows.len() * columns.len();
        if cells < 2 { return None; }
        // Summing more would cost each paint more than it helps: a selection that large is counted alone.
        if cells > STATS_CELLS { return Some(format!("{cells} selected")); }
        let numbers: Vec<f64> = rows.filter_map(|r| self.order.get(r).copied()).flat_map(|r| columns.clone().map(move |c| (r, c)))
            .filter_map(|(r, c)| match self.shown_value(r, c)? { Value::Integer(i) => Some(*i as f64), Value::Real(x) => Some(*x), Value::Decimal(d) => Some(crate::result::float(d)).filter(|x| x.is_finite()), _ => None }).collect();
        if numbers.is_empty() { return Some(format!("{cells} selected")); }
        let sum: f64 = numbers.iter().sum();
        let (min, max) = numbers.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(*x), b.max(*x)));
        let short = |x: f64| if x.fract() == 0.0 && x.abs() < 1e15 { format!("{x:.0}") } else { format!("{x:.4}").trim_end_matches('0').trim_end_matches('.').to_owned() };
        Some(format!("{cells} selected · Σ {} · avg {} · min {} · max {}", short(sum), short(sum / numbers.len() as f64), short(min), short(max)))
    }

    /// How fetched row `row`'s cell in `column` shows its staged edit.
    pub fn mark(&self, row: usize, column: usize) -> Mark {
        if let Some(diff) = &self.diff { return diff.mark(row, column); }
        if row >= self.rows.len() { Mark::Added } else if self.edits.deleted.contains(&row) { Mark::Deleted }
        else if self.edits.cells.contains_key(&(row, column)) { Mark::Edited } else { Mark::None }
    }

    /// Why its rows do not edit their table, or `None` when they do.
    pub fn read_only(&self) -> Option<&'static str> {
        match (&self.source, &self.edit) {
            _ if self.unlinked().is_some() => self.unlinked(),
            (_, Some(e)) => e.key.as_ref().err().copied(),
            (Some(_), None) => Some(self.edit_error.unwrap_or("Its table is being described")),
            (None, None) => Some(crate::table::NO_SOURCE),
        }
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
        let cell = |r: usize, c: usize| self.order.get(r).and_then(|&r| if self.diff.is_some() { self.copied_value(r, c) } else { self.rows.rows().get(r)?.get(c).map(std::borrow::Cow::Borrowed) }).map_or(String::new(), |v| export::text(&v));
        if !headers && rows.len() == 1 && columns.len() == 1 { return cell(rows.start, columns.start); }
        let field = |text: String| export::field(&text, '\t');
        let names = headers.then(|| columns.clone().map(|c| field(self.rows.columns()[c].name.clone())).collect::<Vec<_>>().join("\t"));
        let lines = rows.filter(|&r| r < self.order.len()).map(|r| columns.clone().map(|c| field(cell(r, c))).collect::<Vec<_>>().join("\t"));
        names.into_iter().chain(lines).collect::<Vec<_>>().join("\n")
    }

    /// The line beside the tabs: the chart's or the table's, after how long ago a kept one ran.
    pub fn line(&self) -> String {
        let kept = if self.kept { format!("Kept, ran {} · ", crate::history::ago(self.at.elapsed().as_secs())) } else { String::new() };
        kept + &self.plot.as_ref().map_or_else(|| self.summary(), |plot| plot.summary())
    }

    /// The line under the result: rows, its client time, and later fetches.
    pub fn summary(&self) -> String {
        if let Some(diff) = self.diff.as_ref().filter(|_| self.state == State::Done) {
            let stats = self.selection_stats().map_or(String::new(), |s| format!(" · {s}"));
            return diff.summary(self.order.len(), !self.view.columns.is_empty() || !self.view.filter.is_empty()) + &stats;
        }
        if let Some(tab) = self.plan.as_ref().filter(|_| matches!(self.state, State::Done | State::Running)) {
            return tab.summary() + &self.selection_stats().map_or(String::new(), |s| format!(" · {s}"));
        }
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
                let more = if self.rows.truncated { " (truncated at the result bound)" } else if self.rows.more { "+" } else if self.rows.cut { " (the first ones)" } else { "" };
                let of = match &self.total { Some(Ok(n)) => format!(" of {n}"), Some(Err(_)) => " of ?".to_owned(), None => String::new() };
                let added = self.edits.added.len();
                let edits = match self.edits.count() - added { 0 => String::new(), 1 => " · 1 row edited".to_owned(), n => format!(" · {n} rows edited") };
                let edits = match added { 0 => edits, 1 => format!("{edits} · 1 row to insert"), n => format!("{edits} · {n} rows to insert") };
                let filters = match self.view.columns.len() { 0 => String::new(), 1 => format!(" · {} shown by 1 column filter", self.order.len()),
                    n => format!(" · {} shown by {n} column filters", self.order.len()) };
                let filters = match &self.view.only { Some(only) => format!(" · {} behind {}{}", self.order.len(), only.name, if self.view.columns.is_empty() { "" } else { ", filtered" }), None => filters };
                let stats = self.selection_stats().map_or(String::new(), |s| format!(" · {s}"));
                format!("{rows}{more}{of} rows · {time} client time{fetched}{edits}{filters}{stats}")
            }
        }
    }
}

/// Seconds with one decimal under a minute, else minutes and seconds.
pub fn seconds(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 60.0 { format!("{s:.1} s") } else { format!("{}:{:02} min", d.as_secs() / 60, d.as_secs() % 60) }
}
