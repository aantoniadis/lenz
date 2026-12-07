//! Lenz SQL's headless core: the state both adapters present, the commands that change it, and each command's
//! availability with the reason it is unavailable. The GUI (`lenz-sql`) and terminal (`lenz-sql-tui`) adapters
//! translate input into [`Command`]s and draw [`Sql`]'s state; neither changes it another way.
#![forbid(unsafe_code)]

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod book;
pub mod connections;
pub mod history;
pub mod notebook;
pub mod result;
pub mod split;
pub mod sqlite;

use code_core::session::{Command as Code, Session};
use code_core::sql_metadata::Catalog;
use lenz_content::theme::{Palette, ThemeOverrides, ThemePaths, ThemeService};

pub use book::{Book, Cell, State, Statement};
pub use connections::Connection;
pub use notebook::CellKind;

pub const APP_NAME: &str = "Lenz SQL";
/// The window's application ID and the desktop entry's `StartupWMClass`.
pub const APP_ID: &str = "lenz-sql";

/// The cell editor: Lenz Code's hosted session. The terminal adapter owns it; the GUI's lives in its editor view,
/// whose own dispatch keeps the view in step.
pub trait Editor {
    fn session(&self) -> &Session;
    /// Runs one of Lenz Code's commands on it.
    fn dispatch(&mut self, command: Code);
}

impl Editor for Session {
    fn session(&self) -> &Session { self }
    fn dispatch(&mut self, command: Code) { Session::dispatch(self, command); }
}

/// The time, for run timers (tests drive it).
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// Where Lenz SQL reads its settings: themes and fonts shared with the other Lenz apps, its own files under
/// `lenz-sql` folders, the cell editor's too.
pub struct Config {
    pub themes: ThemePaths,
    pub overrides: ThemeOverrides,
    /// The desktop's or terminal's appearance, for the System theme.
    pub dark: bool,
    /// The connection list, `$XDG_CONFIG_HOME/lenz-sql/connections.toml`; none without a home folder.
    pub connections: Option<PathBuf>,
    /// Query history, `$XDG_STATE_HOME/lenz-sql/history`; none: kept in memory only.
    pub history: Option<PathBuf>,
    /// The cell editor's settings, under Lenz SQL's folders so Lenz Code's stay its own.
    pub editor: code_core::session::Config,
    pub clock: Clock,
}

impl Config {
    pub fn from_env(dark: bool) -> Self {
        let (config, state, cache) = (dir("XDG_CONFIG_HOME"), dir("XDG_STATE_HOME"), dir("XDG_CACHE_HOME"));
        Self::under(config, state, cache, ThemePaths::shared(), ThemeOverrides::shared_from_env(), dark)
    }

    /// Lenz SQL's files in folders `config`, `state` and `cache` (its own, already ending in `lenz-sql`).
    pub fn under(config: Option<PathBuf>, state: Option<PathBuf>, cache: Option<PathBuf>, themes: ThemePaths, overrides: ThemeOverrides, dark: bool) -> Self {
        // Without a home folder the editor keeps its settings in a temporary folder rather than the working one.
        let fallback = std::env::temp_dir().join(APP_ID);
        let at = |d: &Option<PathBuf>, name: &str| d.clone().unwrap_or_else(|| fallback.clone()).join(name);
        let clock: Clock = Arc::new(Instant::now);
        let editor = code_core::session::Config {
            themes: themes.clone(),
            recent: at(&state, "editor/recent-roots.json"),
            settings: at(&config, "editor/settings.json"),
            providers: at(&config, "editor/providers.json"),
            cache: at(&cache, "editor"),
            idle: code_core::semantics::IDLE,
            clock: Arc::new(Instant::now),
            overrides: overrides.clone(),
            dark,
        };
        Self {
            themes,
            overrides,
            dark,
            connections: config.as_ref().map(|d| d.join("connections.toml")),
            history: state.as_ref().map(|d| d.join("history")),
            editor,
            clock,
        }
    }
}

/// Lenz SQL's own folder under an XDG base directory (`XDG_CONFIG_HOME`, `XDG_STATE_HOME` or `XDG_CACHE_HOME`), or
/// under its default in the home folder. Relative values are ignored, as for the other Lenz apps.
pub fn dir(var: &str) -> Option<PathBuf> {
    let default = match var {
        "XDG_CONFIG_HOME" => ".config",
        "XDG_STATE_HOME" => ".local/state",
        "XDG_CACHE_HOME" => ".cache",
        _ => return None,
    };
    let base = lenz_content::dirs::xdg(var).map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).map(|h| h.join(default)))?;
    Some(base.join(APP_ID))
}

/// The commands both adapters offer. Each adapter maps its input to these and handles every [`Effect`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open the command menu.
    ShowCommands,
    /// Choose a connection for the notebook.
    Connect,
    /// Read the connection list and the shared theme again.
    Reload,
    About,
    /// Quit, asking first when the notebook has unsaved changes.
    Quit,
    /// Close the open dialog.
    Dismiss,
    /// Move the open list's selection (command menu, connections, history).
    MenuMove(Move),
    /// Choose the open list's selected row.
    MenuRun,
    /// Select and choose the open list's row at this index (a pointer's choice).
    MenuPick(usize),
    /// Run the focused cell's selection, or the whole cell without one (Ctrl+Enter, F5).
    Run,
    RunCell,
    RunSelection,
    RunAll,
    /// Interrupt the running statement and skip the queued ones.
    Stop,
    /// The shown result's next page.
    FetchMore,
    Save,
    NewSqlCell,
    NewMarkdownCell,
    DeleteCell,
    NextCell,
    PreviousCell,
    /// Make the cell at this index the editor.
    FocusCell(usize),
    /// Show the focused cell's result tab at this index.
    ShowResult(usize),
    /// Sort the shown result by this column: ascending, then descending, then as fetched.
    Sort(usize),
    /// The shown result's filter, or the history list's while it is open.
    Filter(String),
    /// Select a cell of the shown result's grid, by its row in the view and its column; keys go to the grid.
    SelectValue { row: usize, column: usize },
    /// Move the grid's selection, clamped to the view; reaching the last fetched row asks for the next page.
    MoveValue(GridMove),
    /// Keys to the shown result's grid, or back to the cell's editor.
    SwitchArea,
    /// Start typing the shown result's filter ([`Command::Filter`] then changes it).
    EditFilter,
    /// Stop typing the filter, keeping it.
    EndFilter,
    PreviousResult,
    NextResult,
    /// The previous cell, from the editor's first line (Up there), and the next from its last (Down).
    EdgeUp,
    EdgeDown,
    /// Open the selected value in full.
    ViewValue,
    /// The connection's query history.
    History,
    /// Quit without saving (from the unsaved-changes question).
    DiscardAndQuit,
    /// Save, then quit if that worked.
    SaveAndQuit,
}

/// A move of the grid's selection; a page is the rows the adapter shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridMove {
    Up,
    Down,
    Left,
    Right,
    PageUp(usize),
    PageDown(usize),
    First,
    Last,
}

/// Where the notebook's keys go when no dialog is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// The focused cell's editor.
    Editor,
    /// The focused cell's shown result.
    Results,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    First,
    Last,
}

/// The command menu's rows, in order.
pub const MENU: &[Command] = &[
    Command::RunCell, Command::RunSelection, Command::RunAll, Command::Stop, Command::FetchMore, Command::ViewValue,
    Command::Save, Command::NewSqlCell, Command::NewMarkdownCell, Command::DeleteCell, Command::NextCell,
    Command::PreviousCell, Command::Connect, Command::History, Command::Reload, Command::About, Command::Quit,
];

impl Command {
    /// The name both command menus show.
    pub fn label(&self) -> &'static str {
        match self {
            Command::ShowCommands => "Show Commands",
            Command::Connect => "Connect…",
            Command::Reload => "Reload",
            Command::About => "About Lenz SQL",
            Command::Quit => "Quit",
            Command::Dismiss => "Close Dialog",
            Command::MenuMove(_) => "Move in List",
            Command::MenuRun | Command::MenuPick(_) => "Choose",
            Command::Run => "Run",
            Command::RunCell => "Run Cell",
            Command::RunSelection => "Run Selection",
            Command::RunAll => "Run All",
            Command::Stop => "Stop",
            Command::FetchMore => "Fetch More",
            Command::Save => "Save",
            Command::NewSqlCell => "New SQL Cell",
            Command::NewMarkdownCell => "New Markdown Cell",
            Command::DeleteCell => "Delete Cell",
            Command::NextCell => "Next Cell",
            Command::PreviousCell => "Previous Cell",
            Command::FocusCell(_) => "Edit Cell",
            Command::ShowResult(_) => "Show Result",
            Command::Sort(_) => "Sort by Column",
            Command::Filter(_) => "Filter",
            Command::SelectValue { .. } | Command::MoveValue(_) => "Select Value",
            Command::SwitchArea => "Switch Editor and Results",
            Command::EditFilter => "Filter Result…",
            Command::EndFilter => "Done Filtering",
            Command::PreviousResult => "Previous Result",
            Command::NextResult => "Next Result",
            Command::EdgeUp => "Previous Cell",
            Command::EdgeDown => "Next Cell",
            Command::ViewValue => "View Value",
            Command::History => "Query History…",
            Command::DiscardAndQuit => "Quit Without Saving",
            Command::SaveAndQuit => "Save and Quit",
        }
    }
}

/// What the adapter must do after a command, beyond drawing the new state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Close the window or leave the terminal.
    Quit,
}

/// The dialog in front of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// The command menu, with the row index of [`MENU`] selected.
    Commands { selected: usize },
    /// The connection list, to choose the notebook's connection.
    Connections { selected: usize },
    /// The connection's history, newest first, narrowed by `filter`.
    History { selected: usize, filter: String },
    /// A value in full, from the cell viewer.
    Value { title: String, text: String },
    /// Quit with unsaved changes: save, discard or stay.
    Unsaved,
    About,
}

/// The notebook's connection.
struct Link {
    connection: Connection,
    serial: u64,
    db: sqlite::Sqlite,
    /// The schema once open; `None` while opening.
    catalog: Option<Arc<Catalog>>,
    history: history::History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKind {
    Cell,
    Selection,
    All,
}

/// A run in progress.
struct Run {
    kind: RunKind,
    started: Instant,
    /// Cells still to run after the current one (Run All).
    queue: VecDeque<u64>,
    cell: u64,
    cell_started: Instant,
    /// The statement sent and when.
    sent: Option<(u64, Instant)>,
    /// The run's first statement: Stop ends it and every later one.
    first: u64,
    stopping: bool,
    statements: usize,
}

/// The settings Lenz SQL keeps after handing the editor its own.
struct Settings {
    themes: ThemePaths,
    overrides: ThemeOverrides,
    dark: bool,
    connections: Option<PathBuf>,
    history: Option<PathBuf>,
    clock: Clock,
}

pub struct Sql {
    config: Settings,
    themes: ThemeService,
    connections: Vec<Connection>,
    /// Why entries of the connection list were skipped.
    problems: Vec<String>,
    dialog: Option<Dialog>,
    notice: Option<String>,
    book: Book,
    link: Option<Link>,
    run: Option<Run>,
    outbox: async_channel::Sender<sqlite::Event>,
    inbox: async_channel::Receiver<sqlite::Event>,
    serial: u64,
    area: Area,
    /// Whether the shown result's filter is being typed.
    filtering: bool,
}

/// Why a command needs a connection.
const NOT_CONNECTED: &str = "Connect to a database first (Connect…)";
const RUNNING: &str = "A run is in progress: Stop it first";

impl Sql {
    /// Lenz SQL with the notebook at `path` (a new file when nothing is there yet), or an untitled one, and its cell
    /// editor, its first cell shown.
    pub fn new(config: Config, path: Option<&Path>) -> (Self, Session) {
        let Config { themes: theme_paths, overrides, dark, connections: list, history, editor, clock } = config;
        let config = Settings { themes: theme_paths, overrides, dark, connections: list, history, clock };
        let (connections, problems) = connections::load(config.connections.as_deref());
        let mut editor = Session::with_text_input(editor, true);
        let (mut book, notice) = match path.map(Book::open) {
            None => (Book::untitled(), None),
            Some(Ok(book)) => (book, None),
            Some(Err(e)) => (Book::untitled(), Some(e)),
        };
        book.focus(&mut editor, 0);
        let (outbox, inbox) = async_channel::unbounded();
        let notice = notice.or_else(|| problems.first().map(|p| format!("connections.toml: {p}")));
        (Self { themes: themes(&config), config, connections, problems, dialog: None, notice, book, link: None, run: None, outbox, inbox, serial: 0, area: Area::Editor, filtering: false }, editor)
    }

    pub fn connections(&self) -> &[Connection] { &self.connections }
    /// Where the notebook's keys go when no dialog is open.
    pub fn area(&self) -> Area { self.area }
    /// The shown result's filter while it is being typed.
    pub fn filtering(&self) -> Option<&str> {
        self.focused().and_then(Cell::shown).filter(|_| self.filtering).map(|s| s.view.filter.as_str())
    }
    /// Why entries of the connection list were skipped.
    pub fn problems(&self) -> &[String] { &self.problems }

    /// Where to add a connection, for the empty state.
    pub fn connections_hint(&self) -> String {
        match &self.config.connections {
            Some(path) => format!("Add one to {}", path.display()),
            None => "Add one to connections.toml in Lenz SQL's settings folder".to_owned(),
        }
    }

    pub fn dialog(&self) -> Option<&Dialog> { self.dialog.as_ref() }

    /// The last command's outcome or refusal.
    pub fn notice(&self) -> Option<&str> { self.notice.as_deref() }

    pub fn palette(&self) -> Arc<Palette> { self.themes.snapshot().palette }

    pub fn book(&self) -> &Book { &self.book }

    /// The connection in use and whether it is still opening.
    pub fn connection(&self) -> Option<(&str, bool)> {
        self.link.as_ref().map(|l| (l.connection.name.as_str(), l.catalog.is_none()))
    }

    /// The focused cell's line count and the caret's line, to size its editor and to move past its first or last
    /// line into the next cell.
    pub fn editor_lines(&self, editor: &Session) -> Option<(usize, usize)> {
        let tab = self.focused()?.tab?;
        let state = editor.state();
        let snapshot = state.view(tab)?.snapshot().clone();
        let caret = state.active().filter(|t| t.id() == tab).and_then(|_| state.selection()).map_or(0, |s| s.head);
        Some((snapshot.line_count(), snapshot.line_of(caret)))
    }

    /// Cell `i`'s text now.
    pub fn cell_text(&self, i: usize, editor: &Session) -> Arc<str> { self.book.text(editor, i) }

    /// The connection's history, newest first, narrowed by the history list's filter.
    /// The history list's rows, as [`Sql::history`] gives the entries.
    pub fn history_rows(&self) -> Vec<String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.history().iter().map(|e| e.label(now)).collect()
    }

    pub fn history(&self) -> Vec<&history::Entry> {
        let filter = match &self.dialog { Some(Dialog::History { filter, .. }) => filter.to_lowercase(), _ => String::new() };
        self.link.iter().flat_map(|l| l.history.entries()).filter(|e| filter.is_empty() || e.sql.to_lowercase().contains(&filter)).collect()
    }

    /// The running statement: its cell and its bytes in [`Cell::ran`].
    pub fn running(&self) -> Option<(u64, std::ops::Range<usize>)> {
        let run = self.run.as_ref()?;
        let (id, _) = run.sent?;
        let cell = self.book.cells.iter().find(|c| c.id == run.cell)?;
        cell.results.iter().find(|s| s.id == id).map(|s| (cell.id, s.range.clone()))
    }

    /// Whether something is in flight, so the adapter repaints the timer and waits for replies.
    pub fn busy(&self) -> bool {
        self.run.is_some() || self.link.as_ref().is_some_and(|l| l.catalog.is_none())
            || self.book.cells.iter().any(|c| c.results.iter().any(|s| s.fetching))
    }

    /// The status line: a run's progress with its timer, else the last notice.
    pub fn status(&self) -> Option<String> {
        if let Some(run) = &self.run {
            let now = (self.config.clock)();
            let index = self.book.index(run.cell);
            let cell = index.and_then(|i| self.book.cells.get(i));
            let (n, k) = cell.map_or((0, 0), |c| (c.results.len(), c.results.iter().position(|s| s.state == State::Running).map_or(0, |k| k + 1)));
            let time = run.sent.map_or(Duration::ZERO, |(_, at)| now.saturating_duration_since(at));
            let place = if run.kind == RunKind::All { format!("Cell {} · ", index.map_or(0, |i| i + 1)) } else { String::new() };
            let stopping = if run.stopping { "Stopping " } else { "Running " };
            return Some(format!("{place}{stopping}statement {k} of {n} · {}", book::seconds(time)));
        }
        if let Some(link) = &self.link && link.catalog.is_none() { return Some(format!("Connecting to {}…", link.connection.name)); }
        self.notice.clone()
    }

    /// Replies from the database thread, for the adapter to wait on; hand each to [`Sql::receive`].
    pub fn events(&self) -> async_channel::Receiver<sqlite::Event> { self.inbox.clone() }

    /// Applies every reply already waiting; returns whether any arrived.
    pub fn drain(&mut self, editor: &mut dyn Editor) -> bool {
        let mut any = false;
        while let Ok(event) = self.inbox.try_recv() {
            self.receive(event, editor);
            any = true;
        }
        any
    }

    /// The focused cell's selection, when it has text selected.
    fn selection(&self, editor: &Session) -> Option<std::ops::Range<usize>> {
        let tab = self.book.cells.get(self.book.focused())?.tab?;
        let state = editor.state();
        state.active().filter(|t| t.id() == tab)?;
        state.selection().map(|s| s.range()).filter(|r| !r.is_empty())
    }

    fn focused(&self) -> Option<&Cell> { self.book.cells.get(self.book.focused()) }

    /// Whether `command` can run now, else why not.
    pub fn availability(&self, command: &Command, editor: &Session) -> Result<(), &'static str> {
        let list = matches!(self.dialog, Some(Dialog::Commands { .. } | Dialog::Connections { .. } | Dialog::History { .. }));
        match command {
            Command::Quit => Ok(()),
            Command::Stop => self.ready(command, editor),
            Command::Dismiss if self.dialog.is_none() => Err("No dialog is open"),
            Command::Dismiss => Ok(()),
            Command::MenuMove(_) | Command::MenuRun | Command::MenuPick(_) if !list => Err("No list is open"),
            Command::MenuMove(_) => Ok(()),
            Command::MenuRun => match &self.dialog {
                Some(Dialog::Commands { selected }) => MENU.get(*selected).map_or(Err("No such command"), |c| self.ready(c, editor)),
                Some(Dialog::Connections { selected }) => self.connections.get(*selected).map(|_| ()).ok_or("No such connection"),
                Some(Dialog::History { selected, .. }) => self.history().get(*selected).map(|_| ()).ok_or("No such entry"),
                _ => Err("No list is open"),
            },
            Command::MenuPick(i) => match &self.dialog {
                Some(Dialog::Commands { .. }) => MENU.get(*i).map_or(Err("No such command"), |c| self.ready(c, editor)),
                Some(Dialog::Connections { .. }) => self.connections.get(*i).map(|_| ()).ok_or("No such connection"),
                Some(Dialog::History { .. }) => self.history().get(*i).map(|_| ()).ok_or("No such entry"),
                _ => Err("No list is open"),
            },
            Command::Filter(_) if matches!(self.dialog, Some(Dialog::History { .. })) => Ok(()),
            Command::DiscardAndQuit | Command::SaveAndQuit if self.dialog != Some(Dialog::Unsaved) => Err("Nothing is waiting to quit"),
            Command::DiscardAndQuit => Ok(()),
            Command::SaveAndQuit => self.book.path().map(|_| ()).ok_or(book::NO_FILE),
            _ if self.dialog.is_some() => Err("Close the dialog first"),
            _ => self.ready(command, editor),
        }
    }

    /// A command's availability with no dialog open: how the command menu shows its rows.
    pub fn ready(&self, command: &Command, editor: &Session) -> Result<(), &'static str> {
        let shown = self.focused().and_then(Cell::shown);
        let runnable = || -> Result<(), &'static str> {
            match &self.link {
                None => Err(NOT_CONNECTED),
                Some(link) if link.catalog.is_none() => Err("Still connecting"),
                Some(_) if self.run.is_some() => Err(RUNNING),
                Some(_) => Ok(()),
            }
        };
        let sql_cell = || match self.focused() {
            Some(cell) if cell.kind == CellKind::Sql => Ok(()),
            _ => Err("This is a Markdown cell"),
        };
        match command {
            Command::Quit | Command::ShowCommands | Command::Reload | Command::About => Ok(()),
            Command::Connect if self.connections.is_empty() => Err("No connections yet: add one to connections.toml"),
            Command::Connect if self.run.is_some() => Err(RUNNING),
            Command::Connect => Ok(()),
            Command::Run | Command::RunCell => runnable().and_then(|_| sql_cell()),
            Command::RunSelection => runnable().and_then(|_| sql_cell()).and_then(|_| self.selection(editor).map(|_| ()).ok_or("Select text in the focused cell first")),
            Command::RunAll => runnable(),
            Command::Stop if self.run.is_some() || shown.is_some_and(|s| s.fetching) => Ok(()),
            Command::Stop => Err("Nothing is running"),
            Command::FetchMore => match shown {
                _ if self.link.is_none() => Err(NOT_CONNECTED),
                Some(s) if s.fetching => Err("The next page is on its way"),
                Some(s) if s.rows.more => Ok(()),
                Some(s) if s.rows.truncated => Err("This result reached its bound of 200,000 rows or 64 MiB"),
                _ => Err("This result has no more rows"),
            },
            Command::ViewValue => shown.and_then(value).map(|_| ()).ok_or("No value is selected"),
            Command::Save if self.book.path().is_none() => Err(book::NO_FILE),
            Command::Save if !self.book.dirty(editor) => Err("No changes to save"),
            Command::Save => Ok(()),
            Command::NewSqlCell | Command::NewMarkdownCell => Ok(()),
            Command::DeleteCell if self.run.is_some() => Err(RUNNING),
            Command::DeleteCell if self.book.cells.len() < 2 => Err("A notebook keeps at least one cell"),
            Command::DeleteCell => Ok(()),
            Command::NextCell if self.book.focused() + 1 >= self.book.cells.len() => Err("This is the last cell"),
            Command::PreviousCell if self.book.focused() == 0 => Err("This is the first cell"),
            Command::NextCell | Command::PreviousCell => Ok(()),
            Command::FocusCell(i) => self.book.cells.get(*i).map(|_| ()).ok_or("No such cell"),
            Command::ShowResult(i) => self.focused().and_then(|c| c.results.get(*i)).map(|_| ()).ok_or("No such result"),
            Command::Sort(column) => shown.filter(|s| *column < s.rows.columns().len()).map(|_| ()).ok_or("No such column"),
            Command::Filter(_) => shown.filter(|s| !s.rows.columns().is_empty()).map(|_| ()).ok_or("No result to filter"),
            Command::SelectValue { row, column } => shown.filter(|s| *row < s.order.len() && *column < s.rows.columns().len()).map(|_| ()).ok_or("No such value"),
            Command::MoveValue(_) => shown.filter(|s| !s.order.is_empty() && !s.rows.columns().is_empty()).map(|_| ()).ok_or("No value to select"),
            Command::SwitchArea if self.area == Area::Results => Ok(()),
            Command::SwitchArea => shown.map(|_| ()).ok_or("This cell has no result yet"),
            Command::EditFilter => shown.filter(|s| !s.rows.columns().is_empty()).map(|_| ()).ok_or("No result to filter"),
            Command::EndFilter => self.filtering().map(|_| ()).ok_or("No filter is being typed"),
            Command::PreviousResult => self.focused().filter(|c| c.shown > 0 && shown.is_some()).map(|_| ()).ok_or("This is the first result"),
            Command::NextResult => self.focused().filter(|c| c.shown + 1 < c.results.len()).map(|_| ()).ok_or("This is the last result"),
            Command::EdgeUp | Command::EdgeDown if editor.state().completion().is_some() => Err("The completion list takes the keys"),
            Command::EdgeUp => match self.editor_lines(editor) {
                Some((_, 0)) if self.book.focused() > 0 => Ok(()),
                Some((_, 0)) => Err("This is the first cell"),
                _ => Err("The caret is not on the cell's first line"),
            },
            Command::EdgeDown => match self.editor_lines(editor) {
                Some((lines, line)) if line + 1 >= lines && self.book.focused() + 1 < self.book.cells.len() => Ok(()),
                Some((lines, line)) if line + 1 >= lines => Err("This is the last cell"),
                _ => Err("The caret is not on the cell's last line"),
            },
            Command::History if self.link.is_none() => Err(NOT_CONNECTED),
            Command::History => Ok(()),
            Command::Dismiss => Err("No dialog is open"),
            Command::MenuMove(_) | Command::MenuRun | Command::MenuPick(_) => Err("No list is open"),
            Command::DiscardAndQuit | Command::SaveAndQuit => Err("Nothing is waiting to quit"),
        }
    }

    /// Run `command`, or say why it cannot run (also left as the notice); an unavailable command changes nothing else.
    pub fn run(&mut self, command: Command, editor: &mut dyn Editor) -> Result<Effect, &'static str> {
        if let Err(why) = self.availability(&command, editor.session()) {
            self.notice = Some(why.to_owned());
            return Err(why);
        }
        self.notice = None;
        let effect = self.apply(command, editor);
        self.sync_editor(editor);
        self.settle_area();
        Ok(effect)
    }

    fn apply(&mut self, command: Command, editor: &mut dyn Editor) -> Effect {
        match command {
            Command::ShowCommands => self.dialog = Some(Dialog::Commands { selected: 0 }),
            Command::Connect => self.dialog = Some(Dialog::Connections { selected: 0 }),
            Command::History => self.dialog = Some(Dialog::History { selected: 0, filter: String::new() }),
            Command::Reload => {
                let (connections, problems) = connections::load(self.config.connections.as_deref());
                (self.connections, self.problems) = (connections, problems);
                self.themes = themes(&self.config);
                self.notice = Some(match (self.connections.len(), self.problems.first()) {
                    (_, Some(problem)) => format!("Reloaded; connections.toml: {problem}"),
                    (0, None) => "Reloaded: no connections".to_owned(),
                    (n, None) => format!("Reloaded: {n} connections"),
                });
            }
            Command::About => self.dialog = Some(Dialog::About),
            Command::Quit if self.dialog == Some(Dialog::Unsaved) => {}
            Command::Quit if self.book.dirty(editor.session()) => self.dialog = Some(Dialog::Unsaved),
            Command::Quit | Command::DiscardAndQuit => return Effect::Quit,
            Command::SaveAndQuit => {
                self.dialog = None;
                match self.book.save(editor.session()) {
                    Ok(()) => return Effect::Quit,
                    Err(e) => self.notice = Some(e),
                }
            }
            Command::Dismiss => self.dialog = None,
            Command::MenuMove(to) => {
                let rows = match &self.dialog {
                    Some(Dialog::Commands { .. }) => MENU.len(),
                    Some(Dialog::Connections { .. }) => self.connections.len(),
                    Some(Dialog::History { .. }) => self.history().len(),
                    _ => 0,
                };
                if let Some(Dialog::Commands { selected } | Dialog::Connections { selected } | Dialog::History { selected, .. }) = &mut self.dialog {
                    let last = rows.saturating_sub(1);
                    *selected = match to {
                        Move::Up => selected.saturating_sub(1),
                        Move::Down => (*selected + 1).min(last),
                        Move::First => 0,
                        Move::Last => last,
                    };
                }
            }
            Command::MenuRun | Command::MenuPick(_) => {
                let pick = |selected: usize| match command { Command::MenuPick(i) => i, _ => selected };
                match self.dialog.take() {
                    Some(Dialog::Commands { selected }) => {
                        if let Some(chosen) = MENU.get(pick(selected)).cloned() {
                            return match self.run(chosen, editor) { Ok(effect) => effect, Err(_) => Effect::None };
                        }
                    }
                    Some(Dialog::Connections { selected }) => self.connect(pick(selected)),
                    Some(dialog @ Dialog::History { selected, .. }) => {
                        self.dialog = Some(dialog);
                        let sql = self.history().get(pick(selected)).map(|e| e.sql.clone());
                        self.dialog = None;
                        if let Some(sql) = sql {
                            let at = self.book.insert(CellKind::Sql, &sql);
                            self.book.focus(editor, at);
                        }
                    }
                    other => self.dialog = other,
                }
            }
            Command::Run => match self.selection(editor.session()) {
                Some(_) => self.start(RunKind::Selection, editor.session()),
                None => self.start(RunKind::Cell, editor.session()),
            },
            Command::RunCell => self.start(RunKind::Cell, editor.session()),
            Command::RunSelection => self.start(RunKind::Selection, editor.session()),
            Command::RunAll => self.start(RunKind::All, editor.session()),
            Command::Stop => self.stop(editor.session()),
            Command::FetchMore => {
                let focused = self.book.focused();
                self.serial += 1;
                if let (Some(link), Some(s)) = (&self.link, self.book.cells.get_mut(focused).and_then(Cell::shown_mut)) {
                    (s.fetching, s.fetch) = (true, self.serial);
                    link.db.fetch(s.id, s.fetch);
                }
            }
            Command::ViewValue => {
                if let Some((title, text)) = self.focused().and_then(Cell::shown).and_then(value) {
                    self.dialog = Some(Dialog::Value { title, text });
                }
            }
            Command::Save => match self.book.save(editor.session()) {
                Ok(()) => self.notice = Some(format!("Saved {}", self.book.path().map(|p| p.display().to_string()).unwrap_or_default())),
                Err(e) => self.notice = Some(e),
            },
            Command::NewSqlCell | Command::NewMarkdownCell => {
                let kind = if command == Command::NewSqlCell { CellKind::Sql } else { CellKind::Markdown };
                let at = self.book.insert(kind, "");
                self.book.focus(editor, at);
            }
            Command::DeleteCell => {
                if let Some(cell) = self.book.remove(editor, self.book.focused()) { self.close(&cell); }
            }
            Command::NextCell | Command::EdgeDown => { self.book.focus(editor, self.book.focused() + 1); }
            Command::PreviousCell | Command::EdgeUp => { self.book.focus(editor, self.book.focused().saturating_sub(1)); }
            Command::FocusCell(i) => { self.book.focus(editor, i); }
            Command::ShowResult(i) => self.show_result(i),
            Command::PreviousResult => self.show_result(self.focused().map_or(0, |c| c.shown.saturating_sub(1))),
            Command::NextResult => self.show_result(self.focused().map_or(0, |c| c.shown + 1)),
            Command::Sort(column) => self.with_shown(|s| {
                s.view.sort = match s.view.sort {
                    Some((c, true)) if c == column => Some((column, false)),
                    Some((c, false)) if c == column => None,
                    _ => Some((column, true)),
                };
                s.reorder();
            }),
            Command::Filter(text) => match &mut self.dialog {
                Some(Dialog::History { selected, filter }) => { *filter = text; *selected = 0; }
                _ => self.with_shown(|s| { s.view.filter = text; s.reorder(); }),
            },
            Command::SelectValue { row, column } => {
                self.area = Area::Results;
                self.with_shown(|s| s.cursor = (row, column));
                self.fetch_at_end(editor);
            }
            Command::MoveValue(to) => {
                self.with_shown(|s| {
                    let (rows, columns) = (s.order.len().saturating_sub(1), s.rows.columns().len().saturating_sub(1));
                    let (row, column) = s.cursor;
                    let (row, column) = match to {
                        GridMove::Up => (row.saturating_sub(1), column),
                        GridMove::Down => (row + 1, column),
                        GridMove::Left => (row, column.saturating_sub(1)),
                        GridMove::Right => (row, column + 1),
                        GridMove::PageUp(page) => (row.saturating_sub(page.max(1)), column),
                        GridMove::PageDown(page) => (row.saturating_add(page.max(1)), column),
                        GridMove::First => (0, column),
                        GridMove::Last => (rows, column),
                    };
                    s.cursor = (row.min(rows), column.min(columns));
                });
                self.fetch_at_end(editor);
            }
            Command::SwitchArea => {
                self.area = if self.area == Area::Editor { Area::Results } else { Area::Editor };
                self.filtering = false;
            }
            Command::EditFilter => (self.area, self.filtering) = (Area::Results, true),
            Command::EndFilter => self.filtering = false,
        }
        Effect::None
    }

    fn show_result(&mut self, i: usize) {
        let focused = self.book.focused();
        if let Some(cell) = self.book.cells.get_mut(focused) { cell.shown = i; }
    }

    /// Reaching the last fetched row asks for the next page, as scrolling there does.
    fn fetch_at_end(&mut self, editor: &mut dyn Editor) {
        let at_end = self.focused().and_then(Cell::shown).is_some_and(|s| s.cursor.0 + 1 >= s.order.len());
        if at_end && self.ready(&Command::FetchMore, editor.session()).is_ok() { self.apply(Command::FetchMore, editor); }
    }

    /// Keys return to the editor once the focused cell shows no result.
    fn settle_area(&mut self) {
        if self.focused().and_then(Cell::shown).is_none() { (self.area, self.filtering) = (Area::Editor, false); }
    }

    fn with_shown(&mut self, change: impl FnOnce(&mut Statement)) {
        let focused = self.book.focused();
        if let Some(s) = self.book.cells.get_mut(focused).and_then(Cell::shown_mut) { change(s); }
    }

    /// Gives the editor the connection's dialect and schema for the focused cell, once per change.
    fn sync_editor(&mut self, editor: &mut dyn Editor) {
        let Some(cell) = self.focused() else { return };
        let Some(tab) = cell.tab.filter(|_| cell.kind == CellKind::Sql) else { return };
        let (dialect, catalog) = match &self.link {
            Some(link) => (Some(code_core::sql_dialect::Dialect::Sqlite), link.catalog.clone()),
            None => (None, None),
        };
        editor.dispatch(Code::SetHostSql { tab, dialect, catalog });
    }

    /// Opens connection `i` for the notebook; the previous one's open results fetch no more.
    fn connect(&mut self, i: usize) {
        let Some(connection) = self.connections.get(i).cloned() else { return };
        self.disconnect();
        self.serial += 1;
        match sqlite::Sqlite::open(&connection.path, self.serial, self.outbox.clone()) {
            Ok(db) => {
                let history = history::History::open(self.config.history.as_deref(), &connection.name);
                self.link = Some(Link { connection, serial: self.serial, db, catalog: None, history });
            }
            Err(e) => self.notice = Some(format!("Cannot open {}: {e}", connection.name)),
        }
    }

    fn disconnect(&mut self) {
        self.link = None;
        for s in self.book.cells.iter_mut().flat_map(|c| c.results.iter_mut()) {
            s.rows.more = false;
            s.fetching = false;
        }
    }

    /// Closes the cursors of `cell`'s results.
    fn close(&self, cell: &Cell) {
        if let Some(link) = &self.link {
            for s in cell.results.iter().filter(|s| s.rows.more) { link.db.close(s.id); }
        }
    }

    /// Starts a run of the focused cell, its selection, or every SQL cell.
    fn start(&mut self, kind: RunKind, editor: &Session) {
        let now = (self.config.clock)();
        let focused = self.book.focused();
        let mut queue: VecDeque<u64> = match kind {
            RunKind::All => self.book.cells.iter().filter(|c| c.kind == CellKind::Sql).map(|c| c.id).collect(),
            _ => self.book.cells.get(focused).map(|c| c.id).into_iter().collect(),
        };
        let selection = if kind == RunKind::Selection { self.selection(editor) } else { None };
        let Some(first) = queue.pop_front() else { self.notice = Some("No SQL cells to run".into()); return };
        self.run = Some(Run { kind, started: now, queue, cell: first, cell_started: now, sent: None, first: self.serial + 1, stopping: false, statements: 0 });
        self.begin_cell(first, selection, editor);
    }

    /// Prepares cell `id`'s statements (all of them, or those of `selection`) and sends the first.
    fn begin_cell(&mut self, id: u64, selection: Option<std::ops::Range<usize>>, editor: &Session) {
        let Some(index) = self.book.index(id) else { return self.finish() };
        let text = self.book.text(editor, index);
        let (offset, part) = match &selection {
            Some(r) => (r.start, text.get(r.clone()).unwrap_or_default()),
            None => (0, &*text),
        };
        let ranges = split::statements(part);
        let mut statements = Vec::with_capacity(ranges.len());
        for r in ranges {
            self.serial += 1;
            let sql = part.get(r.clone()).unwrap_or_default().to_owned();
            statements.push(Statement::new(self.serial, r.start + offset..r.end + offset, sql));
        }
        if let Some(cell) = self.book.cells.get(index) { self.close(cell); }
        let now = (self.config.clock)();
        if let Some(cell) = self.book.cells.get_mut(index) {
            cell.results = statements;
            cell.ran = text.clone();
            cell.shown = 0;
            cell.total = None;
        }
        if let Some(run) = &mut self.run { run.cell = id; run.cell_started = now; }
        self.send_next(editor);
    }

    /// Sends the running cell's next queued statement; at the cell's end, the next cell or the end of the run.
    fn send_next(&mut self, editor: &Session) {
        let Some(run) = &self.run else { return };
        let (cell_id, stopping) = (run.cell, run.stopping);
        let now = (self.config.clock)();
        let next = self.book.cell_mut(cell_id).and_then(|c| c.results.iter_mut().find(|s| s.state == State::Queued));
        match (next, &self.link) {
            (Some(s), Some(link)) if !stopping => {
                s.state = State::Running;
                link.db.run(s.id, s.sql.clone());
                if let Some(run) = &mut self.run { run.sent = Some((s.id, now)); run.statements += 1; }
            }
            _ => {
                let started = self.run.as_ref().map_or(now, |r| r.cell_started);
                let failed = self.book.cell_mut(cell_id).map(|cell| {
                    for s in cell.results.iter_mut().filter(|s| s.state == State::Queued) { s.state = State::Skipped; }
                    cell.total = Some(now.saturating_duration_since(started));
                    cell.results.iter().any(|s| matches!(s.state, State::Failed(_) | State::Stopped))
                }).unwrap_or(false);
                let next = self.run.as_mut().filter(|r| !failed && !r.stopping).and_then(|r| r.queue.pop_front());
                match next {
                    Some(id) => self.begin_cell(id, None, editor),
                    None => self.finish(),
                }
            }
        }
    }

    fn finish(&mut self) {
        let Some(run) = self.run.take() else { return };
        let total = book::seconds((self.config.clock)().saturating_duration_since(run.started));
        let n = run.statements;
        self.notice = Some(match (run.stopping, n) {
            (true, _) => format!("Stopped after {total}"),
            (false, 1) => format!("Ran 1 statement in {total} client time"),
            (false, n) => format!("Ran {n} statements in {total} client time"),
        });
    }

    fn stop(&mut self, editor: &Session) {
        let Some(run) = &mut self.run else {
            // No run: the shown result's fetch.
            if let (Some(link), Some(s)) = (&self.link, self.focused().and_then(Cell::shown).filter(|s| s.fetching)) { link.db.stop_fetch(s.fetch); }
            return;
        };
        run.stopping = true;
        if let Some(link) = &self.link { link.db.stop(run.first..=self.serial); }
        if run.sent.is_none() { self.send_next(editor); }
    }

    /// Applies a reply from the database thread; a reply for another connection or a statement no longer shown is
    /// dropped.
    pub fn receive(&mut self, event: sqlite::Event, editor: &mut dyn Editor) {
        self.apply_event(event, editor);
        self.settle_area();
    }

    fn apply_event(&mut self, event: sqlite::Event, editor: &mut dyn Editor) {
        let serial = match &event {
            sqlite::Event::Opened { connection, .. } | sqlite::Event::Page { connection, .. } | sqlite::Event::Failed { connection, .. } => *connection,
        };
        if self.link.as_ref().is_none_or(|l| l.serial != serial) { return; }
        let sent = self.run.as_ref().and_then(|r| r.sent).map(|(id, _)| id);
        match event {
            sqlite::Event::Opened { catalog, .. } => match catalog {
                Ok(catalog) => {
                    if let Some(link) = &mut self.link { link.catalog = Some(catalog); }
                    self.notice = self.link.as_ref().map(|l| format!("Connected to {} (read-only)", l.connection.name));
                    self.sync_editor(editor);
                }
                Err(e) => {
                    self.notice = Some(format!("Cannot open {}: {e}", self.link.as_ref().map(|l| l.connection.name.as_str()).unwrap_or_default()));
                    self.link = None;
                }
            },
            sqlite::Event::Page { statement, columns, rows, more, changes, elapsed, .. } => {
                let Some(s) = self.find(statement) else { return };
                let first = columns.is_some();
                if let Some(columns) = columns {
                    s.rows = result::Rows::new(columns);
                    s.state = State::Done;
                    s.elapsed = Some(elapsed);
                    s.changes = changes;
                } else {
                    s.fetched = Some(s.fetched.unwrap_or_default() + elapsed);
                    s.fetching = false;
                }
                let keep = s.rows.add(rows, more);
                s.reorder();
                let (count, sql) = (s.changes.unwrap_or(s.rows.len() as u64), s.sql.clone());
                // A result past its bound, or one Stop already closed, ends its cursor.
                if more && !keep && let Some(link) = &self.link { link.db.close(statement); }
                if first { self.remember(sql, elapsed, Some(count), history::Outcome::Done); }
                if sent == Some(statement) { self.statement_ended(editor.session()); }
            }
            sqlite::Event::Failed { statement, error, elapsed, .. } => {
                let stopping = self.run.as_ref().is_some_and(|r| r.stopping);
                let running = sent == Some(statement);
                let Some(s) = self.find(statement) else { return };
                if !running {
                    // A fetch that failed or was stopped: the rows fetched stay.
                    s.fetching = false;
                    s.rows.more = false;
                    self.notice = Some(if error.contains("interrupt") { "Stopped fetching; the rows fetched stay".to_owned() } else { error });
                    return;
                }
                s.state = if stopping { State::Stopped } else { State::Failed(error) };
                s.elapsed = Some(elapsed);
                let sql = s.sql.clone();
                // The cell stops at its first failure.
                if let Some(cell) = self.run.as_ref().map(|r| r.cell).and_then(|id| self.book.cell_mut(id)) {
                    for s in cell.results.iter_mut().filter(|s| s.state == State::Queued) { s.state = State::Skipped; }
                }
                self.remember(sql, elapsed, None, if stopping { history::Outcome::Stopped } else { history::Outcome::Failed });
                self.statement_ended(editor.session());
            }
        }
    }

    fn statement_ended(&mut self, editor: &Session) {
        if let Some(run) = &mut self.run { run.sent = None; }
        self.send_next(editor);
    }

    fn find(&mut self, statement: u64) -> Option<&mut Statement> {
        self.book.cells.iter_mut().flat_map(|c| c.results.iter_mut()).find(|s| s.id == statement)
    }

    fn remember(&mut self, sql: String, elapsed: Duration, rows: Option<u64>, outcome: history::Outcome) {
        let Some(link) = &mut self.link else { return };
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let millis = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        if let Err(e) = link.history.add(history::Entry { at, sql, millis, rows, outcome }) {
            self.notice = Some(format!("History not saved: {e}"));
        }
    }
}

/// The selected value of `s` with a title naming its column and row.
fn value(s: &Statement) -> Option<(String, String)> {
    let (row, column) = s.cursor;
    let index = *s.order.get(row)?;
    let value = s.rows.rows().get(index)?.get(column)?;
    let name = s.rows.columns().get(column).map_or("", |c| c.name.as_str());
    Some((format!("{name} · row {}", index + 1), value.full()))
}

fn themes(config: &Settings) -> ThemeService {
    // Deferred: startup colours only, no theme thread or saved selection; Reload reads the shared settings again.
    ThemeService::new_deferred(config.themes.clone(), config.overrides.clone(), config.dark)
}

#[cfg(test)]
mod tests;
