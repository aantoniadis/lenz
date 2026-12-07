//! The open notebook: its file as read, its cells, which cell is the editor, and saving. A cell's text lives in the
//! hosted Lenz Code session once the cell has been the editor (keeping its undo), and in the cell until then.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use code_core::{session::{Command as Code, Session}, tabs::TabId};

use crate::Editor;
use lenz_content::{
    highlight::Language,
    write::{Snapshot, TargetIdentity, WriteOutcome},
};

use crate::{
    notebook::{self, CellKind, Parsed},
    result::{Rows, View},
};

/// One statement of a run, and what came of it.
#[derive(Debug)]
pub struct Statement {
    /// The transport's identity for it; replies naming another are stale.
    pub id: u64,
    /// Its bytes in the text the run sent ([`Cell::ran`]).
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

pub struct Cell {
    /// Stable while the notebook is open; commands and runs name cells by it.
    pub id: u64,
    pub kind: CellKind,
    /// Its place in the file as read; none for a new cell.
    origin: Option<usize>,
    /// Its text when it is not the editor (the editor's buffer holds the live text).
    text: Arc<str>,
    /// Its buffer in the hosted session, once it has been the editor.
    pub(crate) tab: Option<TabId>,
    /// The last run's statements and the text they came from.
    pub results: Vec<Statement>,
    pub ran: Arc<str>,
    /// The result tab shown.
    pub shown: usize,
    /// Client time of the cell's last run, from its first statement to its last.
    pub total: Option<Duration>,
}

impl Cell {
    /// Its text as of the last time it stopped being the editor; see [`Book::text`].
    pub fn stored(&self) -> &Arc<str> { &self.text }
    pub fn shown(&self) -> Option<&Statement> { self.results.get(self.shown) }

    /// The cell's last run for its header: how many statements ran, of how many, in its client time.
    pub fn ran_summary(&self, total: Duration) -> String {
        let ran = self.results.iter().filter(|s| !matches!(s.state, State::Queued | State::Skipped)).count();
        let n = self.results.len();
        let of = if ran == n { String::new() } else { format!("{ran} of ") };
        format!("{of}{n} statement{} ran in {} client time", if n == 1 { "" } else { "s" }, seconds(total))
    }
    pub(crate) fn shown_mut(&mut self) -> Option<&mut Statement> { self.results.get_mut(self.shown) }
}

pub struct Book {
    path: Option<PathBuf>,
    /// The file as read, for an exact save; none for a file not created yet.
    read: Option<(Snapshot, TargetIdentity)>,
    /// The file's text as read.
    text: String,
    parsed: Vec<Parsed>,
    pub(crate) cells: Vec<Cell>,
    focused: usize,
    serial: u64,
}

impl Book {
    /// An untitled notebook with one empty SQL cell.
    pub fn untitled() -> Self { Self::from(None, None, String::new()) }

    /// The notebook at `path`, a new one if no file is there.
    pub fn open(path: &Path) -> Result<Self, String> {
        if !path.exists() { return Ok(Self::from(Some(path), None, String::new())); }
        let (snapshot, target, decoded) = lenz_content::write::read_exact(path, None).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
        Ok(Self::from(Some(path), Some((snapshot, target)), decoded.text))
    }

    fn from(path: Option<&Path>, read: Option<(Snapshot, TargetIdentity)>, text: String) -> Self {
        let parsed = notebook::parse(&text);
        let cells = parsed.iter().enumerate().map(|(i, p)| Cell {
            id: i as u64 + 1,
            kind: p.kind,
            origin: Some(i),
            text: text.get(p.body.clone()).unwrap_or_default().into(),
            tab: None,
            results: Vec::new(),
            ran: Arc::from(""),
            shown: 0,
            total: None,
        }).collect::<Vec<_>>();
        let serial = cells.len() as u64;
        Self { path: path.map(Path::to_owned), read, text, parsed, cells, focused: 0, serial }
    }

    pub fn path(&self) -> Option<&Path> { self.path.as_deref() }
    pub fn cells(&self) -> &[Cell] { &self.cells }
    pub fn focused(&self) -> usize { self.focused }
    pub fn index(&self, id: u64) -> Option<usize> { self.cells.iter().position(|c| c.id == id) }
    pub(crate) fn cell_mut(&mut self, id: u64) -> Option<&mut Cell> { self.cells.iter_mut().find(|c| c.id == id) }

    /// Cell `i`'s current text: its buffer's when it has one.
    pub fn text(&self, editor: &Session, i: usize) -> Arc<str> {
        let Some(cell) = self.cells.get(i) else { return Arc::from("") };
        match cell.tab.and_then(|tab| editor.state().view(tab)) {
            Some(view) => view.snapshot().copy_range(0..view.snapshot().len_bytes()).map(Arc::from).unwrap_or_else(|| cell.text.clone()),
            None => cell.text.clone(),
        }
    }

    /// Makes cell `i` the editor: its buffer is created on first focus and shown quietly.
    pub(crate) fn focus(&mut self, editor: &mut dyn Editor, i: usize) -> bool {
        if i >= self.cells.len() { return false; }
        // The cell left keeps its text for its read-only view.
        let left = self.text(editor.session(), self.focused);
        if let Some(cell) = self.cells.get_mut(self.focused) { cell.text = left; }
        self.focused = i;
        self.show(editor);
        true
    }

    /// Shows the focused cell's buffer, creating it from the cell's text the first time.
    fn show(&mut self, editor: &mut dyn Editor) {
        let at = self.focused;
        let Some(cell) = self.cells.get_mut(at) else { return };
        match cell.tab {
            Some(tab) => editor.dispatch(Code::ShowHostBuffer(tab)),
            None => {
                let language = match cell.kind { CellKind::Sql => Language::Sql, CellKind::Markdown => Language::Markdown };
                editor.dispatch(Code::NewHostBuffer { name: format!("Cell {}", at + 1), language: Some(language), text: cell.text.to_string() });
                cell.tab = editor.session().state().active().map(|t| t.id());
            }
        }
    }

    /// Inserts a cell of `kind` with `text` after the focused one; returns its index.
    pub(crate) fn insert(&mut self, kind: CellKind, text: &str) -> usize {
        self.serial += 1;
        let at = (self.focused + 1).min(self.cells.len());
        self.cells.insert(at, Cell { id: self.serial, kind, origin: None, text: text.into(), tab: None, results: Vec::new(), ran: Arc::from(""), shown: 0, total: None });
        if at <= self.focused && self.focused + 1 < self.cells.len() { self.focused += 1; }
        at
    }

    /// Removes cell `i`, discarding its buffer without a prompt; the notebook keeps at least one cell.
    pub(crate) fn remove(&mut self, editor: &mut dyn Editor, i: usize) -> Option<Cell> {
        if self.cells.len() < 2 || i >= self.cells.len() { return None; }
        let cell = self.cells.remove(i);
        if let Some(tab) = cell.tab { editor.dispatch(Code::DiscardHostBuffer(tab)); }
        if self.focused > i || self.focused >= self.cells.len() { self.focused = self.focused.saturating_sub(1); }
        self.show(editor);
        Some(cell)
    }

    /// Whether saving would change the file: a cell's text, or the cells themselves.
    pub fn dirty(&self, editor: &Session) -> bool {
        self.cells.len() != self.parsed.len() || self.cells.iter().enumerate().any(|(i, cell)| {
            let Some(origin) = cell.origin.filter(|&o| o == i).and_then(|o| self.parsed.get(o)) else { return true };
            !same(self.text.get(origin.body.clone()).unwrap_or_default(), &self.text(editor, i))
        })
    }

    /// The notebook's text as it would be saved.
    pub fn render(&self, editor: &Session) -> String {
        let texts: Vec<Arc<str>> = (0..self.cells.len()).map(|i| self.text(editor, i)).collect();
        let out: Vec<notebook::Out> = self.cells.iter().zip(&texts).map(|(cell, text)| {
            let origin = cell.origin.and_then(|o| self.parsed.get(o));
            let kept = origin.is_some_and(|o| same(self.text.get(o.body.clone()).unwrap_or_default(), text));
            notebook::Out { kind: cell.kind, origin, body: (!kept).then_some(&**text) }
        }).collect();
        notebook::write(&self.text, &out)
    }

    /// Writes the notebook if the file is still as read. On success the saved text becomes the baseline.
    pub(crate) fn save(&mut self, editor: &Session) -> Result<(), String> {
        let Some(path) = self.path.clone() else { return Err(NO_FILE.into()) };
        let text = self.render(editor);
        let outcome = match &self.read {
            Some((snapshot, target)) => lenz_content::write::write_exact(snapshot, target, &text),
            None => lenz_content::write::create_exact(&path, "UTF-8", false, &text),
        };
        match outcome {
            WriteOutcome::Saved { snapshot, target } => {
                self.read = Some((snapshot, target));
                self.parsed = notebook::parse(&text);
                // Cells line up with the text just written, one for one.
                if self.parsed.len() == self.cells.len() {
                    for (i, cell) in self.cells.iter_mut().enumerate() { cell.origin = Some(i); }
                } else {
                    for cell in &mut self.cells { cell.origin = None; }
                }
                self.text = text;
                Ok(())
            }
            WriteOutcome::Rejected(lenz_content::write::WriteError::ChangedOnDisk) => Err(format!("Not saved: {} changed on disk since Lenz SQL read it. Your cells are kept here; copy them out, then reopen the file", path.display())),
            WriteOutcome::Rejected(e) => Err(format!("Not saved: {e}")),
            WriteOutcome::Uncertain(e) => Err(format!("The save may be incomplete: {e}. Check {}", path.display())),
        }
    }
}

/// Whether an editor's `text` would save as the file's `stored` body: the editor's Enter gives LF in a CRLF cell.
fn same(stored: &str, text: &str) -> bool {
    stored == text || (stored.contains('\r') && notebook::ended(text, "\r\n") == stored)
}

/// Why an untitled notebook cannot be saved.
pub const NO_FILE: &str = "This notebook has no file: start Lenz SQL with a .sql path to save";
