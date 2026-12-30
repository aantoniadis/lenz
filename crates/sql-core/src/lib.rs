//! Lenz SQL's headless core: the state both adapters present, the commands that change it, and each command's
//! availability with the reason it is unavailable. Lenz SQL hosts Lenz Code's whole view on the consoles folder; the
//! GUI (`lenz-sql`) and terminal (`lenz-sql-tui`) adapters translate input into [`Command`]s, draw [`Sql`]'s state in
//! the results pane below Lenz Code's view, and call [`Sql::sync`] after Lenz Code's session changed.
#![forbid(unsafe_code)]

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod answer;
pub mod diff;
mod diff_tab;
pub mod chart;
pub mod colors;
pub mod compare;
pub mod connections;
pub mod consoles;
pub mod dash;
pub mod dates;
#[cfg(all(feature = "ai", unix))]
pub mod agent;
#[cfg(not(all(feature = "ai", unix)))]
#[path = "agent_none.rs"]
mod agent;
pub mod db;
pub mod diagram;
pub mod duckdb;
pub mod export;
mod extras;
pub mod format;
pub mod group;
mod gutter;
pub mod highlight;
pub mod history;
pub mod import;
pub mod meta;
pub mod layout;
pub mod panel;
pub mod params;
pub mod pivot;
pub mod plan;
mod plan_tab;
pub mod postgres;
pub mod result;
pub mod saved;
mod secrets;
pub mod split;
pub mod snippets;
pub mod sqlite;
pub mod ssh;
pub mod mark;
pub mod statement;
pub mod table;
pub mod targets;
mod tools;
pub mod wizard;
mod work;

use code_core::session::{Command as Code, CommandId, Session};
use code_core::sql_metadata::Catalog;
use lenz_content::field_edit::Cursor;
use lenz_content::theme::{ThemeOverrides, ThemePaths};

pub use connections::Connection;
pub use db::{Event, Tx};
pub use statement::{State, Statement};
pub use wizard::{Field, Form, Probe, Stop};

pub const APP_NAME: &str = "Lenz SQL";
/// The start screen's title and what it says under it, while there is no connection.
pub const START: (&str, &str) = ("Connect a database", "Lenz SQL opens every database read-only until you allow writes.");
/// The window's application ID and the desktop entry's `StartupWMClass`.
pub const APP_ID: &str = "lenz-sql";

/// Lenz Code's hosted view, as Lenz SQL reaches it. The terminal adapter's is a `code_tui::Editor`; the GUI's lives
/// in its editor view, whose own dispatch keeps the view in step.
pub trait Editor {
    fn session(&self) -> &Session;
    /// Runs one of Lenz Code's commands on it.
    fn dispatch(&mut self, command: Code);
    /// One of Lenz Code's dialogs holds the keys: Lenz SQL opens none of its own meanwhile.
    fn modal(&self) -> bool { false }
}

impl Editor for Session {
    fn session(&self) -> &Session { self }
    fn dispatch(&mut self, command: Code) { Session::dispatch(self, command); }
}

/// What Lenz SQL keeps of Lenz Code's view: editing, find, files, tabs, splits, themes, keymaps, Vim and completion.
/// Version control, language servers, Lenz Code's own SQL dialect and metadata, the user's shells, tests, project
/// tabs, CSV and Markdown tools and its About are hidden from both menus and keys, as are its status items. The agents'
/// panel stays, with tools of Lenz SQL's own ([`agent`]).
pub fn host() -> code_core::host::Host {
    use code_core::actions::CommandGroup as G;
    let mut host = code_core::host::Host {
        hidden_groups: vec![G::Git, G::Run, G::Debug, G::LanguageServers, G::ServerSetup, G::Sql, G::Metadata, G::Dialect, G::Csv,
            G::Annotations, G::Branches, G::GitCompare, G::Changes, G::Projects, G::CodeNavigation],
        hidden: vec![CommandId::About, CommandId::OpenFolder, CommandId::OpenRecent, CommandId::OpenFolderInProjectTab, CommandId::CloseProjectTab,
            CommandId::NewWindow, CommandId::FolderTrust, CommandId::TrustProjectTools, CommandId::UntrustProjectTools, CommandId::MarkdownSource,
            CommandId::OpenInEditor, CommandId::GoToTest, CommandId::CreateTest,
            // Lenz SQL's Database panel takes the explorer's place.
            CommandId::ToggleExplorer, CommandId::LocateFile, CommandId::WidenExplorer, CommandId::NarrowExplorer, CommandId::NewExplorerFile,
            CommandId::NewExplorerFolder, CommandId::RenameExplorerEntry, CommandId::MoveExplorerEntry, CommandId::DeleteExplorerEntry,
            CommandId::DeleteExplorerPermanently, CommandId::CopyExplorerEntry, CommandId::PasteExplorerEntry, CommandId::CancelExplorerCopy,
            CommandId::CopyExplorerFullPath, CommandId::CopyExplorerName, CommandId::CopyExplorerRelativePath, CommandId::ExplorerHistory,
            CommandId::CompareSelected, CommandId::FoldersFirst, CommandId::AlwaysSelectOpenedFile, CommandId::AllByName, CommandId::RunExplorerTests],
        plain: true,
        panel: true,
        #[cfg(all(feature = "ai", unix))]
        agents: None,
    };
    #[cfg(all(feature = "ai", unix))]
    {
        use CommandId as C;
        // Its panel and the commands that start an agent; canvases and walkthroughs are of code.
        let kept = [C::StartClaudeCode, C::StartPi, C::StartAgent, C::ShowAgentPanel, C::MoveAgentPanel, C::AgentPanelLeft, C::AgentPanelRight, C::AgentPanelBottom,
            C::WidenAgentPanel, C::NarrowAgentPanel, C::FocusAgent];
        host.hidden.extend(CommandId::ALL.into_iter().filter(|id| id.is_ai() && !kept.contains(id)));
        host.agents = Some(agent::offered());
    }
    #[cfg(not(all(feature = "ai", unix)))]
    {
        host.hidden_groups.push(G::Terminal);
        host.hidden.extend(CommandId::ALL.into_iter().filter(|id| id.is_ai() || *id == CommandId::AiFeatures));
    }
    host
}

/// The time, for run timers (tests drive it).
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// Where Lenz SQL reads its settings: its own files under `lenz-sql` folders, the hosted editor's too, which also
/// holds the themes shared with the other Lenz apps.
pub struct Config {
    /// The connection list, `$XDG_CONFIG_HOME/lenz-sql/connections.toml`; none without a home folder.
    pub connections: Option<PathBuf>,
    /// Query history, `$XDG_STATE_HOME/lenz-sql/history`; none: kept in memory only.
    pub history: Option<PathBuf>,
    /// The consoles folder, `$XDG_DATA_HOME/lenz-sql/consoles`: Lenz Code's view opens it.
    pub consoles: PathBuf,
    /// The connections picked for other files, `$XDG_STATE_HOME/lenz-sql/files.json`; none: kept in memory only.
    pub files: Option<PathBuf>,
    /// The hosted editor's settings, under Lenz SQL's folders so Lenz Code's stay its own.
    pub editor: code_core::session::Config,
    pub clock: Clock,
    /// The home trash, `$XDG_DATA_HOME/Trash`, where Delete Connection can move a consoles folder.
    pub trash: Option<PathBuf>,
    /// The Database panel's shown state, width and expansion, `$XDG_STATE_HOME/lenz-sql/panel.json`; none: kept in
    /// memory only.
    pub panel: Option<PathBuf>,
    /// The folder Export Result offers first: the home folder.
    pub exports: Option<PathBuf>,
    /// Saved snippets, `$XDG_CONFIG_HOME/lenz-sql/snippets.json`; none: kept in memory only.
    pub snippets: Option<PathBuf>,
    /// Where Compare Schemas writes each side's DDL, `$XDG_CACHE_HOME/lenz-sql/compare`.
    pub compare: PathBuf,
    /// This executable, beside which Lenz Diff is found; the terminal app opens Lenz Diff's terminal app.
    pub exe: Option<PathBuf>,
    /// For adapter tests: a folder to keep AI Features' files in, which turns them on, and Claude Code's program there.
    #[cfg(all(feature = "test-support", feature = "ai", unix))]
    pub claude: Option<(PathBuf, PathBuf)>,
    pub terminal: bool,
}

impl Config {
    pub fn from_env(dark: bool) -> Self {
        let (config, state, cache, data) = (dir("XDG_CONFIG_HOME"), dir("XDG_STATE_HOME"), dir("XDG_CACHE_HOME"), dir("XDG_DATA_HOME"));
        Self::under(config, state, cache, data, ThemePaths::shared(), ThemeOverrides::shared_from_env(), dark)
    }

    /// Lenz SQL's files in folders `config`, `state`, `cache` and `data` (its own, already ending in `lenz-sql`).
    pub fn under(config: Option<PathBuf>, state: Option<PathBuf>, cache: Option<PathBuf>, data: Option<PathBuf>, themes: ThemePaths, overrides: ThemeOverrides, dark: bool) -> Self {
        // Without a home folder the editor keeps its settings in a temporary folder rather than the working one.
        let fallback = std::env::temp_dir().join(APP_ID);
        let at = |d: &Option<PathBuf>, name: &str| d.clone().unwrap_or_else(|| fallback.clone()).join(name);
        let editor = code_core::session::Config {
            themes,
            recent: at(&state, "editor/recent-roots.json"),
            settings: at(&config, "editor/settings.json"),
            providers: at(&config, "editor/providers.json"),
            cache: at(&cache, "editor"),
            idle: code_core::semantics::IDLE,
            clock: Arc::new(Instant::now),
            overrides,
            dark,
        };
        Self {
            connections: config.as_ref().map(|d| d.join("connections.toml")),
            history: state.as_ref().map(|d| d.join("history")),
            consoles: at(&data, "consoles"),
            files: state.as_ref().map(|d| d.join("files.json")),
            editor,
            clock: Arc::new(Instant::now),
            trash: data.as_ref().and_then(|d| d.parent()).map(|d| d.join("Trash")),
            panel: state.as_ref().map(|d| d.join("panel.json")),
            exports: lenz_content::dirs::home().map(PathBuf::from),
            snippets: config.as_ref().map(|d| d.join("snippets.json")),
            compare: at(&cache, "compare"),
            exe: std::env::current_exe().and_then(std::fs::canonicalize).ok(),
            #[cfg(all(feature = "test-support", feature = "ai", unix))]
            claude: None,
            terminal: false,
        }
    }
}

/// Lenz SQL's own folder under an XDG base directory (`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME` or
/// `XDG_DATA_HOME`), or under its default in the home folder. Relative values are ignored, as for the other Lenz apps.
pub fn dir(var: &str) -> Option<PathBuf> {
    let default = match var {
        "XDG_CONFIG_HOME" => ".config",
        "XDG_STATE_HOME" => ".local/state",
        "XDG_CACHE_HOME" => ".cache",
        "XDG_DATA_HOME" => ".local/share",
        _ => return None,
    };
    let base = lenz_content::dirs::xdg(var).map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).map(|h| h.join(default)))?;
    Some(base.join(APP_ID))
}

/// The commands both adapters offer. Each adapter maps its input to these and handles every [`Effect`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open Lenz SQL's command menu.
    ShowCommands,
    /// Choose the connection the active file runs against (a file outside the consoles folder).
    ChooseConnection,
    /// Read the connection list and the shared theme again, and reopen connections that failed.
    Reload,
    About,
    /// Quit through Lenz Code's close, which asks about unsaved files.
    Quit,
    /// Close the open dialog.
    Dismiss,
    /// Move the open list's selection (command menu, connections, history).
    MenuMove(Move),
    /// Choose the open list's selected row.
    MenuRun,
    /// Select and choose the open list's row at this index (a pointer's choice).
    MenuPick(usize),
    /// Select the open list's row at this index without choosing it (a click where choosing takes two).
    MenuSelect(usize),
    /// Run the active file's selection, or the statement at the caret.
    Run,
    /// Run every statement of the active file, top to bottom, stopping at the first error.
    RunFile,
    /// Run the active file's statement whose gutter control is on this 0-based line (a click on its ▶).
    RunStatement(usize),
    /// Interrupt the running statement and skip the queued ones, or stop the shown result's fetch.
    Stop,
    /// The shown result's next page.
    FetchMore,
    /// Show the active file's result tab at this index.
    ShowResult(usize),
    /// Sort the shown result by this column: ascending, then descending, then as fetched.
    Sort(usize),
    /// The shown result's filter, or the history list's while it is open.
    Filter(String),
    /// An edit of the text field taking the keys ([`Sql::text_field`]): typing, a caret move, a selection, a copy.
    Edit(lenz_content::field_edit::Command),
    /// Select a cell of the shown result's grid, by its row in the view and its column; keys go to the grid.
    SelectValue { row: usize, column: usize },
    /// Move the grid's selection, clamped to the view; reaching the last fetched row asks for the next page.
    MoveValue(GridMove),
    /// Move the cursor as [`Command::MoveValue`] does, keeping the other corner: a rectangle of values.
    ExtendSelection(GridMove),
    /// Extend the selection to this cell (a Shift+click).
    ExtendTo { row: usize, column: usize },
    /// Select every value of this row (in the view's order).
    SelectRow(usize),
    /// Select every fetched value of the shown result.
    SelectAllValues,
    /// Put the selected values on the clipboard, tab-separated.
    Copy,
    /// As [`Command::Copy`], with the column names first.
    CopyWithHeaders,
    /// The shown result as its chart, as last set up or else guessed from its columns.
    ShowChart,
    /// Show the shown result's chart and change it in a dialog of rows: its kind, X, series and Y columns.
    ChartResult,
    /// The shown result as its table again, its grid as it was.
    ShowTable,
    /// The shown chart drawn as this kind.
    ChartKind(chart::Kind),
    /// Opens the list of chart kinds.
    ChooseChartKind,
    /// The shown chart's X column.
    ChartX(usize),
    /// The shown chart's column whose values split its rows into series, or none.
    ChartSeries(Option<usize>),
    /// How the chart's rows at one place become one value.
    ChartValue(chart::Measure),
    /// Groups the chart's dates by a calendar period, or not.
    ChartBy(Option<dates::Period>),
    /// Orders a bar chart's categories.
    ChartSort(chart::Sort),
    /// Draws a bar chart's greatest categories, the rest as one, or all of them.
    ChartTop(Option<usize>),
    /// How the chart's series share a place.
    ChartStack(chart::Stack),
    ChartColors(colors::Colors),
    /// The colour of the shown chart's series, bars or slice named so; `None`: the palette's.
    ChartInk { part: String, hue: Option<colors::Hue> },
    /// The palettes and the parts of the shown chart, in a list.
    ChooseColors,
    /// The colours for part `0` of the shown chart, in a list.
    ChooseInk(usize),
    /// The shown result as a pivot table.
    ShowPivot,
    /// Changes a setting only a pivot table has.
    Pivot(pivot::Set),
    /// Closes the marked line of the pivot table over the ones inside it, or opens it.
    FoldLine,
    /// Orders the pivot table's lines by the marked column: the greatest first, then the least, then by name.
    SortLines,
    /// Plot this column on the shown chart, or stop plotting it.
    ChartY(usize),
    /// Write the shown result to a file.
    ExportResult,
    /// Change the selected row's value in the chart or export dialog: the next one, or the previous (`false`).
    MenuCycle(bool),
    /// The export dialog's file path is now this.
    ExportPath(String),
    /// Keys to the results pane's grid, or back to Lenz Code's view.
    SwitchArea,
    /// Start typing the shown result's filter ([`Command::Filter`] then changes it).
    EditFilter,
    /// Stop typing the filter, keeping it.
    EndFilter,
    PreviousResult,
    NextResult,
    /// Open the selected value in full.
    ViewValue,
    /// The active file's connection's query history; choosing an entry inserts it at the caret.
    History,
    /// Open the connection form for a new connection.
    AddConnection,
    /// Choose a connection, then change it in the connection form.
    EditConnection,
    /// Choose a connection, then remove it from the list, keeping or trashing its consoles folder.
    DeleteConnection,
    /// The connection form's next enabled stop (Tab), or its previous one (Shift+Tab).
    FormNext,
    FormPrevious,
    /// Focus this stop of the connection form (a click).
    FormFocus(Stop),
    /// The focused field's whole text is now this.
    FormText(String),
    /// The connection form's kind.
    FormKind(connections::Kind),
    /// Open the form's database read-only once, to see that it works.
    FormTest,
    /// The Database field's dropdown of the server's databases: opened, read from the server first when not yet known.
    ListDatabases,
    /// Move the open Database dropdown's highlight.
    DatabaseMove(Move),
    /// Choose the Database dropdown's row at this index (Enter on the highlighted one, or a click).
    PickDatabase(usize),
    /// Check the form and write it to the connection list.
    FormSave,
    /// Enter: the focused button, else Save.
    FormSubmit,
    /// The Database panel takes the keys, shown first if hidden; with the keys already, it hides.
    FocusPanel,
    /// Show or hide the Database panel.
    TogglePanel,
    /// A tree key in the Database panel, with the rows it shows for Page Up/Down.
    PanelKey(lenz_content::tree::Key, usize),
    /// Select the panel's row at this index (a click).
    PanelSelect(usize),
    /// Expand or collapse the panel's row at this index (a click on its chevron).
    PanelToggle(usize),
    /// Open the panel's row at this index: expand or collapse a node, open a console.
    PanelActivate(usize),
    /// Filter the Database panel's rows by name: the panel takes the keys, shown first if hidden, its filter field
    /// open (all of its text selected when already open). Typing in the field filters as it changes ([`Command::Edit`]).
    FilterPanel,
    /// Close the panel's filter: the tree as it was, the row selected before it selected again.
    ClearPanelFilter,
    /// The panel's width in character cells (a drag of its edge).
    PanelWidth(u16),
    /// The results pane's share of the height under Lenz Code's view, in thousandths (a drag of its edge).
    PaneShare(u16),
    /// The results pane a step taller, or shorter.
    TallerPane,
    ShorterPane,
    /// The results pane at its default height again (a double click on its edge).
    ResetPane,
    /// The chart side bar's width in character cells (a drag of its edge).
    ChartBarWidth(u16),
    /// Show or hide the chart side bar.
    ToggleChartBar,
    /// Maximize the results pane, or return it to its height before.
    MaximizeResults,
    /// The menu of the connection of the panel's row at this index (a right-click, Shift+F10): its row is selected.
    PanelMenu(usize),
    /// Edit the connection of the panel's row at this index, a connection's own row (its Edit mark, F2).
    PanelEdit(usize),
    /// Read the target connection's schema and consoles again.
    RefreshSchema,
    /// Open the target connection read-only: one not opened yet, disconnected, or that failed to open.
    Connect,
    /// Close the target connection until Connect, or something else that asks for it.
    Disconnect,
    /// Why the target connection did not open, in full.
    ConnectionProblem,
    /// Choose which of the target server connection's schemas the Database panel shows, with checkboxes.
    ChooseSchemas,
    /// A new console file in the target connection's folder, opened.
    NewConsole,
    /// Select the active console in the Database panel.
    LocateConsole,
    /// Compare the shown result with another, or a step on the comparison shown.
    Diff(diff::Step),
    /// Compare two connections' schemas, or one with a folder of `.sql` files, in Lenz Diff.
    CompareSchemas,
    /// The compare dialog's folder path is now this.
    ComparePath(String),
    /// Let the target connection write: it opens again for writing, its statements in a transaction until Commit or
    /// Rollback. A Production connection first asks for its name.
    AllowWrites,
    /// The name typed in Allow Writes' question.
    WritesText(String),
    /// Answer Allow Writes' question with the name typed: writes only when it is the connection's.
    ConfirmWrites,
    /// The target connection opens read-only again.
    ReadOnly,
    /// Commit the open write transaction.
    Commit,
    /// Roll back the open write transaction, also an aborted one.
    Rollback,
    /// Open the table or view selected in the Database panel as a table view: its rows, in a file of its own, run.
    OpenTable,
    /// The selected panel table's, or the shown result's table's, columns, keys, indexes and DDL.
    ObjectDetails,
    /// A statement for the selected panel table, inserted at the caret of its connection's console or copied.
    GenerateSql(table::Generate),
    /// Open the rows the cursor's foreign key references, in a table view of the referenced table.
    FollowReference,
    /// Type a new value in the grid's cursor cell.
    EditCell,
    /// Keep the typed value as the cell's staged edit.
    CommitCell,
    /// Stop typing, the cell as it was.
    CancelCell,
    /// Stage NULL in the selected cells.
    SetNull,
    /// Mark the selected rows for deletion, or unmark them.
    DeleteRows,
    /// Drop the staged edits of the selected cells and rows.
    RevertEdits,
    /// Send the shown result's staged edits to its table by its primary key, in the connection's transaction.
    ApplyEdits,
    /// Drop every staged edit of the shown result.
    DiscardEdits,
    /// Count the whole result's rows.
    CountRows,
    /// Fetch every remaining page, up to the result's bound.
    FetchAll,
    /// Choose a format to copy the selected values in: CSV, TSV, JSON, Markdown, HTML or SQL INSERT.
    CopyAs,
    /// The value viewer's next mode: text, JSON, hex.
    ValueMode,
    /// Copy the viewed value in full.
    CopyValue,
    /// Close the viewer and type a new value for its cell.
    EditValue,
    /// The query plan of the selection, or the statement at the caret, as a result tab. Nothing runs.
    ExplainPlan,
    /// Runs it, for a plan with real numbers.
    RunExplain,
    /// On the shown plan.
    Plan(plan::tab::Do),
    /// Format the selection, else the statement at the caret.
    FormatSql,
    /// Keep the selection, else the statement at the caret, as a named snippet.
    SaveSnippet,
    /// The saved snippets; choosing one inserts it at the caret.
    Snippets,
    /// Remove the selected snippet from the list.
    DeleteSnippet,
    /// Find a table, view or column by name in the schemas read so far.
    FindObject,
    /// Import a CSV or TSV file into the selected panel table.
    ImportCsv,
    /// Import a CSV or TSV file as a new table of the target connection.
    ImportCsvTable,
    /// The open form dialog's row `i` takes the keys (a click on a field), or its button is pressed.
    PromptFocus(usize),
    /// The grid's menu at this cell (a right-click): the cell is selected unless the selection holds it.
    GridMenu { row: usize, column: usize },
    /// Close the active file's result tab at this index.
    CloseResult(usize),
    /// Mark places on the shown chart, or none.
    MarkChart(Option<mark::Marked>),
    /// Move the chart's mark by an arrow key; `extend` moves one end of it.
    MoveMark { to: GridMove, extend: bool },
    /// Keep the shown chart with its statement as a file of the connection's charts: asks for its name.
    SaveChart,
    /// What a dashboard can do.
    Dash(dash::Dash),
    /// Move the selected saved chart's file to the trash.
    DeleteChart,
    /// The table with only the rows behind the chart's mark; the chart comes back with its mark.
    ShowTheseRows,
    /// Keep the shown result through later runs of its file, or let it go.
    KeepResult,
    /// Show page `i` of the open paged dialog (Object Details, a plan, pending changes).
    ShowPage(usize),
    /// Stop the queries agents run, and the ones that wait.
    StopAgentQuery,
    /// Let agents read the files of the folder one asked for last.
    AllowFolder,
    /// Which connections agents reach, as a checklist: the active one at first.
    AgentConnections,
    /// Ask Agent About This: the statement, cells, chart or table with the keys goes along with the next prompt.
    AskAgent,
    /// Take back what Ask Agent About This attached.
    DropAbout,
    /// Adds the panel's connection, or the active one, to those agents reach, or takes it from them.
    ToggleAgentConnection,
    /// Show the target connection's rows to agents, or keep them.
    AgentRows,
    /// Bring the agents' answers that wait to the front.
    ShowAnswer,
    /// The shown answer's title, assumptions and SQL, and the queries the agent ran before it.
    AboutAnswer,
    /// Collapse every node of the Database panel but the connections.
    CollapseAll,
    /// A new row in the shown result's table, its values typed then inserted on Apply.
    InsertRow,
    /// A new row holding the selected row's values.
    DuplicateRow,
    /// The statements Apply would send, to read first.
    PreviewChanges,
    /// Narrow the shown result to rows whose cursor column holds the typed text.
    FilterColumn,
    /// Narrow the shown result to rows whose cursor column holds the cursor's value.
    FilterByValue,
    /// Drop every column filter of the shown result.
    ClearColumnFilters,
    /// The server's sessions: their user, database, state, time and query; a session's query cancelled or ended.
    Sessions,
    /// Cancel the selected session's running query.
    CancelSession,
    /// End the selected session.
    TerminateSession,
    /// Compare the selected panel table's rows with the same table on another connection, in Lenz Diff.
    CompareData,
    /// The target connection's tables and the foreign keys between them, as a diagram; again closes it.
    SchemaDiagram,
    /// What the schema diagram in front does.
    Diagram(diagram::Do),
}

/// The most text a dialog highlights ([`Sql::highlight`]).
pub const HIGHLIGHT_BYTES: usize = 256 * 1024;

/// Whether a command can run now, else why not.
pub type Ready = Result<(), &'static str>;

/// The connection rows of a Database panel row's menu ([`Dialog::RowMenu`]), each acting on that row's connection; a
/// table's or view's row has its own first ([`Sql::row_commands`]).
pub const PANEL_MENU: &[Command] = &[
    Command::EditConnection, Command::Connect, Command::Disconnect, Command::NewConsole, Command::RefreshSchema, Command::ChooseSchemas, Command::AllowWrites,
    Command::ReadOnly, Command::DeleteConnection,
];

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

/// Where keys go when no dialog is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// Lenz Code's view.
    Editor,
    /// The results pane's grid.
    Results,
    /// The Database panel.
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    First,
    Last,
}

/// Lenz SQL's command menu rows, in order. Lenz Code's own commands stay in its menus.
pub const MENU: &[Command] = &[
    Command::Run, Command::RunFile, Command::Stop, Command::ExplainPlan, Command::RunExplain, Command::Plan(plan::tab::Do::Notes), Command::Plan(plan::tab::Do::Place), Command::Plan(plan::tab::Do::Every), Command::Plan(plan::tab::Do::Text), Command::FormatSql,
    Command::FetchMore, Command::FetchAll, Command::CountRows, Command::ViewValue, Command::Copy, Command::CopyWithHeaders, Command::CopyAs,
    Command::FilterColumn, Command::FilterByValue, Command::ClearColumnFilters, Command::ShowChart, Command::ChartResult, Command::ChooseChartKind, Command::ChooseColors, Command::ShowPivot, Command::SortLines, Command::FoldLine, Command::ShowTheseRows, Command::ShowTable,
    Command::KeepResult, Command::Diff(diff::Step::With), Command::Diff(diff::Step::Show(None)), Command::Diff(diff::Step::Show(Some(diff::Sign::Changed))), Command::Diff(diff::Step::Show(Some(diff::Sign::New))),
    Command::Diff(diff::Step::Show(Some(diff::Sign::Gone))), Command::Diff(diff::Step::Show(Some(diff::Sign::Same))), Command::Diff(diff::Step::Match), Command::Diff(diff::Step::Under), Command::Diff(diff::Step::About),
    Command::ExportResult, Command::MaximizeResults, Command::TallerPane, Command::ShorterPane, Command::ResetPane, Command::ToggleChartBar,
    Command::EditCell, Command::SetNull, Command::InsertRow, Command::DuplicateRow, Command::DeleteRows, Command::RevertEdits,
    Command::PreviewChanges, Command::ApplyEdits, Command::DiscardEdits, Command::FollowReference,
    Command::OpenTable, Command::ObjectDetails, Command::FindObject, Command::SchemaDiagram, Command::CompareData, Command::Sessions,
    Command::ImportCsv, Command::ImportCsvTable, Command::FocusPanel, Command::TogglePanel, Command::FilterPanel, Command::ClearPanelFilter, Command::CollapseAll,
    Command::NewConsole, Command::LocateConsole, Command::RefreshSchema, Command::ChooseSchemas, Command::CompareSchemas,
    Command::ChooseConnection, Command::AddConnection, Command::EditConnection, Command::DeleteConnection,
    Command::Connect, Command::Disconnect, Command::ConnectionProblem, Command::AllowWrites, Command::ReadOnly, Command::Commit, Command::Rollback, Command::Reload,
    Command::History, Command::Snippets, Command::SaveSnippet, Command::SaveChart, Command::Dash(dash::Dash::AddTo), Command::Dash(dash::Dash::New),
    Command::About, Command::Quit,
];

/// The commands about agents, before [`MENU`]'s last group while AI Features are on.
pub const AGENT_MENU: &[Command] = &[Command::AskAgent, Command::DropAbout, Command::ShowAnswer, Command::AboutAnswer, Command::StopAgentQuery, Command::AgentConnections, Command::ToggleAgentConnection, Command::AgentRows, Command::AllowFolder];

/// The heading [`MENU`]'s commands are grouped under, in the menu's order.
pub fn menu_group(command: &Command) -> &'static str {
    match command {
        Command::Run | Command::RunFile | Command::Stop | Command::ExplainPlan | Command::RunExplain | Command::Plan(_) | Command::FormatSql => "Run",
        Command::EditCell | Command::SetNull | Command::InsertRow | Command::DuplicateRow | Command::DeleteRows | Command::RevertEdits
            | Command::PreviewChanges | Command::ApplyEdits | Command::DiscardEdits | Command::FollowReference => "Edit Rows",
        Command::OpenTable | Command::ObjectDetails | Command::FindObject | Command::SchemaDiagram | Command::CompareData | Command::Sessions
            | Command::ImportCsv | Command::ImportCsvTable | Command::FocusPanel | Command::TogglePanel | Command::FilterPanel | Command::ClearPanelFilter
            | Command::CollapseAll | Command::NewConsole
            | Command::LocateConsole | Command::RefreshSchema | Command::ChooseSchemas | Command::CompareSchemas => "Database",
        Command::ChooseConnection | Command::AddConnection | Command::EditConnection | Command::DeleteConnection | Command::Connect
            | Command::Disconnect | Command::ConnectionProblem | Command::AllowWrites
            | Command::ReadOnly | Command::Commit | Command::Rollback | Command::Reload => "Connections",
        Command::History | Command::Snippets | Command::SaveSnippet | Command::SaveChart | Command::DeleteChart | Command::Dash(dash::Dash::AddTo | dash::Dash::New | dash::Dash::Delete) => "Library",
        Command::Dash(_) => "Dashboard",
        Command::Diagram(_) => "Schema Diagram",
        Command::ShowAnswer | Command::AboutAnswer | Command::StopAgentQuery | Command::AgentRows | Command::AllowFolder | Command::AgentConnections | Command::ToggleAgentConnection | Command::AskAgent | Command::DropAbout => "Agents",
        Command::About | Command::Quit => "Lenz SQL",
        _ => "Results",
    }
}

/// The grid's menu ([`Dialog::GridMenu`]), each on the grid's selection; the last only with AI Features on.
pub const GRID_MENU: &[Command] = &[
    Command::Copy, Command::CopyWithHeaders, Command::CopyAs, Command::ViewValue, Command::FilterByValue, Command::FilterColumn,
    Command::ClearColumnFilters, Command::EditCell, Command::SetNull, Command::InsertRow, Command::DuplicateRow, Command::DeleteRows,
    Command::RevertEdits, Command::FollowReference, Command::KeepResult, Command::Diff(diff::Step::With), Command::ExportResult, Command::AskAgent,
];

impl Command {
    /// The name both command menus show.
    pub fn label(&self) -> &'static str {
        match self {
            Command::ShowCommands => "SQL Commands",
            Command::ChooseConnection => "Choose Connection…",
            Command::Reload => "Reload Connections",
            Command::About => "About Lenz SQL",
            Command::Quit => "Quit",
            Command::Dismiss => "Close",
            Command::MenuMove(_) => "Move in List",
            Command::MenuRun | Command::MenuPick(_) => "Choose",
            Command::MenuSelect(_) => "Select in List",
            Command::Run => "Run Statement",
            Command::RunFile => "Run File",
            Command::RunStatement(_) => "Run This Statement",
            Command::Stop => "Stop",
            Command::FetchMore => "Fetch More",
            Command::ShowResult(_) => "Show Result",
            Command::Sort(_) => "Sort by Column",
            Command::Filter(_) => "Filter",
            Command::Edit(_) => "Edit Field",
            Command::SelectValue { .. } | Command::MoveValue(_) => "Select Value",
            Command::ExtendSelection(_) | Command::ExtendTo { .. } => "Extend Selection",
            Command::SelectRow(_) => "Select Row",
            Command::SelectAllValues => "Select All Values",
            Command::Copy => "Copy",
            Command::CopyWithHeaders => "Copy with Headers",
            Command::ShowChart => "Show Chart",
            Command::ChartResult => "Edit Chart…",
            Command::ShowTable => "Show Table",
            Command::ChartKind(_) => "Chart Kind",
            Command::ChooseChartKind => "Chart Kind…",
            Command::ChartX(_) => "Chart X Column",
            Command::ChartSeries(_) => "Chart Series Column",
            Command::ChartValue(_) => "Chart Value",
            Command::ChartBy(_) => "Chart Dates By",
            Command::ChartSort(_) => "Chart Sort",
            Command::ChartTop(_) => "Chart Top Categories",
            Command::ChartStack(_) => "Chart Stack",
            Command::ChartColors(_) | Command::ChooseColors => "Chart Colors…",
            Command::ChartInk { .. } | Command::ChooseInk(_) => "Color of a Series…",
            Command::ChartY(_) => "Chart Y Column",
            Command::ShowPivot => "Show Pivot Table",
            Command::Pivot(_) => "Pivot Table Setting",
            Command::FoldLine => "Open / Close Pivot Line",
            Command::SortLines => "Sort Pivot by This Column",
            Command::ExportResult => "Export Result…",
            Command::MenuCycle(_) => "Change Value",
            Command::ExportPath(_) => "Type File Path",
            Command::CompareSchemas => "Compare Schemas…",
            Command::ComparePath(_) => "Type Folder Path",
            Command::SwitchArea => "Switch Editor and Results",
            Command::EditFilter => "Filter Result…",
            Command::EndFilter => "Done Filtering",
            Command::PreviousResult => "Previous Result",
            Command::NextResult => "Next Result",
            Command::ViewValue => "View Value",
            Command::History => "Query History…",
            Command::AddConnection => "Add Connection…",
            Command::EditConnection => "Edit Connection…",
            Command::DeleteConnection => "Delete Connection…",
            Command::FormNext => "Next Field",
            Command::FormPrevious => "Previous Field",
            Command::FormFocus(_) => "Focus Field",
            Command::FormText(_) => "Type in Field",
            Command::FormKind(_) => "Choose Kind",
            Command::FormTest => "Test",
            Command::ListDatabases => "List Databases",
            Command::DatabaseMove(_) => "Move in Databases",
            Command::PickDatabase(_) => "Choose Database",
            Command::FormSave => "Save",
            Command::FormSubmit => "Submit",
            Command::FocusPanel => "Database Panel",
            Command::TogglePanel => "Show / Hide Database Panel",
            Command::PanelKey(..) | Command::PanelSelect(_) => "Move in Database Panel",
            Command::PanelToggle(_) => "Expand or Collapse",
            Command::PanelActivate(_) => "Open in Database Panel",
            Command::FilterPanel => "Filter Database Panel…",
            Command::ClearPanelFilter => "Clear Panel Filter",
            Command::PanelWidth(_) => "Resize Database Panel",
            Command::PaneShare(_) => "Resize Results Pane",
            Command::TallerPane => "Taller Results Pane",
            Command::ShorterPane => "Shorter Results Pane",
            Command::ResetPane => "Reset Results Pane Height",
            Command::ChartBarWidth(_) => "Resize Chart Side Bar",
            Command::ToggleChartBar => "Show / Hide Chart Side Bar",
            Command::MaximizeResults => "Maximize / Restore Results",
            Command::PanelMenu(_) => "Connection Menu",
            Command::PanelEdit(_) => "Edit Connection…",
            Command::RefreshSchema => "Refresh Schema",
            Command::Connect => "Connect",
            Command::Disconnect => "Disconnect",
            Command::ConnectionProblem => "Why Not Connected…",
            Command::ChooseSchemas => "Choose Schemas…",
            Command::NewConsole => "New Console",
            Command::LocateConsole => "Select Opened Console",
            Command::AllowWrites => "Allow Writes…",
            Command::WritesText(_) => "Type Connection Name",
            Command::ConfirmWrites => "Allow Writes",
            Command::ReadOnly => "Read-Only",
            Command::Commit => "Commit",
            Command::Rollback => "Rollback",
            Command::OpenTable => "Open Table",
            Command::ObjectDetails => "Object Details",
            Command::GenerateSql(table::Generate::Select) => "Generate SELECT",
            Command::GenerateSql(table::Generate::Insert) => "Generate INSERT",
            Command::GenerateSql(table::Generate::Update) => "Generate UPDATE",
            Command::GenerateSql(table::Generate::Delete) => "Generate DELETE",
            Command::GenerateSql(table::Generate::Ddl) => "Generate DDL",
            Command::FollowReference => "Go to Referenced Row",
            Command::EditCell => "Edit Value",
            Command::CommitCell => "Keep Typed Value",
            Command::CancelCell => "Cancel Typing",
            Command::SetNull => "Set to NULL",
            Command::DeleteRows => "Delete Rows",
            Command::RevertEdits => "Revert Selected Edits",
            Command::ApplyEdits => "Apply Edits",
            Command::DiscardEdits => "Discard All Edits",
            Command::CountRows => "Count Rows",
            Command::FetchAll => "Fetch All",
            Command::CopyAs => "Copy As…",
            Command::ValueMode => "Text / JSON / Hex",
            Command::CopyValue => "Copy Value",
            Command::EditValue => "Edit Value",
            Command::ExplainPlan => "Explain Plan",
            Command::RunExplain => "Run and Explain",
            Command::Plan(what) => match what {
                plan::tab::Do::Text => "Plan as Text",
                plan::tab::Do::Every => "Show Every Step",
                plan::tab::Do::Notes => "Show Plan in the SQL",
                plan::tab::Do::Place => "Go to Step in the SQL",
                plan::tab::Do::Step(_) => "Select Step",
            },
            Command::FormatSql => "Format SQL",
            Command::SaveSnippet => "Save as Snippet…",
            Command::Snippets => "Snippets…",
            Command::DeleteSnippet => "Delete Snippet",
            Command::FindObject => "Find Table or Column…",
            Command::ImportCsv => "Import CSV…",
            Command::ImportCsvTable => "Import CSV as New Table…",
            Command::PromptFocus(_) => "Focus Field",
            Command::GridMenu { .. } => "Grid Menu",
            Command::CloseResult(_) => "Close Result",
            Command::MarkChart(Some(_)) => "Mark on Chart",
            Command::MarkChart(None) => "Clear Chart Mark",
            Command::MoveMark { .. } => "Move Chart Mark",
            Command::SaveChart => "Save Chart…",
            Command::Dash(d) => d.label(),
            Command::DeleteChart => "Move Chart to Trash",
            Command::ShowTheseRows => "Show These Rows",
            Command::KeepResult => "Keep / Let Go of Result",
            Command::Diff(step) => match step {
                diff::Step::With => "Compare with Another Result…",
                diff::Step::Show(None) => "Show Every Difference",
                diff::Step::Show(Some(diff::Sign::Changed)) => "Show Changed Rows",
                diff::Step::Show(Some(diff::Sign::New)) => "Show New Rows",
                diff::Step::Show(Some(diff::Sign::Gone)) => "Show Gone Rows",
                diff::Step::Show(Some(diff::Sign::Same)) => "Show Rows That Are the Same",
                diff::Step::Next => "Show Next Kind of Difference",
                diff::Step::Match => "Match Rows By…",
                diff::Step::Under => "Ignore Differences Under…",
                diff::Step::About => "How It Was Compared",
            },
            Command::AskAgent => "Ask Agent About This",
            Command::DropAbout => "Take Back What Goes with the Prompt",
            Command::ShowAnswer => "Show Agent's Answer",
            Command::AboutAnswer => "About This Answer",
            Command::StopAgentQuery => "Stop Agent Query",
            Command::AllowFolder => "Allow This Folder",
            Command::AgentConnections => "Agent Connections…",
            Command::ToggleAgentConnection => "Add to / Remove from the Agent",
            Command::AgentRows => "Show / Hide Rows from Agents",
            Command::ShowPage(_) => "Show Page",
            Command::CollapseAll => "Collapse All",
            Command::InsertRow => "Insert Row",
            Command::DuplicateRow => "Duplicate Row",
            Command::PreviewChanges => "Preview Pending Changes",
            Command::FilterColumn => "Filter This Column…",
            Command::FilterByValue => "Filter by This Value",
            Command::ClearColumnFilters => "Clear Column Filters",
            Command::Sessions => "Sessions…",
            Command::CancelSession => "Cancel Its Query",
            Command::TerminateSession => "End Session…",
            Command::CompareData => "Compare Data…",
            Command::SchemaDiagram => "Schema Diagram",
            Command::Diagram(d) => d.label(),
        }
    }

    /// The key that runs it, as the menus show it: in a terminal (`terminal`) or the GUI. Lenz SQL looks at these
    /// before Lenz Code's view does; none is bound to a command Lenz Code shows under [`host`].
    pub fn key(&self, terminal: bool) -> Option<&'static str> {
        match self {
            Command::ShowCommands => Some("F7"),
            Command::Run if terminal => Some("F9"),
            Command::Run => Some("Ctrl+Enter"),
            Command::RunFile if terminal => Some("Shift+F9"),
            Command::RunFile => Some("Ctrl+Shift+Enter"),
            Command::Stop => Some("Ctrl+F2"),
            Command::SwitchArea => Some("F6"),
            Command::FocusPanel => Some("Alt+1"),
            // As in Lenz Code.
            Command::AskAgent => Some("Alt+Shift+A"),
            _ => None,
        }
    }

    /// Whether its key is Lenz SQL's too while an agent's terminal has the keys; the run keys are the agent's then, where
    /// Ctrl+Enter may be a new line.
    pub fn from_terminal(&self) -> bool { !matches!(self, Command::Run | Command::RunFile) }

    /// The key that runs it where it applies, the results grid or the Database panel, as the menus show it beside
    /// the label; [`Command::key`]'s keys work everywhere.
    pub fn local_key(&self, terminal: bool) -> Option<&'static str> {
        match self {
            Command::EditCell => Some("Enter / F2 in the grid (Enter, Tab, Up or Down keeps it)"),
            Command::SetNull => Some("n in the grid"),
            Command::DeleteRows => Some("Delete in the grid"),
            Command::RevertEdits => Some("u in the grid"),
            Command::ApplyEdits if terminal => Some("Ctrl+S or F9 in the grid"),
            Command::ApplyEdits => Some("Ctrl+S or Ctrl+Enter in the grid"),
            Command::FollowReference => Some("g in the grid"),
            Command::CountRows => Some("# in the grid"),
            Command::FetchAll => Some("A in the grid"),
            Command::OpenTable => Some("F4 in the panel"),
            Command::InsertRow => Some("Insert in the grid"),
            Command::DuplicateRow => Some("D in the grid"),
            Command::FilterByValue => Some("= in the grid"),
            Command::PreviewChanges => Some("P in the grid"),
            Command::ObjectDetails => Some("F3 in the panel"),
            Command::FilterColumn => Some("F in the grid"),
            Command::KeepResult => Some("k in the grid"),
            Command::Diff(diff::Step::With) => Some("d in the grid"),
            Command::Diff(diff::Step::Next) => Some("d in the comparison"),
            Command::Diff(diff::Step::Match) => Some("m in the comparison"),
            Command::ShowTheseRows => Some("r on the chart"),
            Command::Plan(plan::tab::Do::Place) => Some("g in the plan"),
            Command::Plan(plan::tab::Do::Every) => Some("m in the plan"),
            Command::Plan(plan::tab::Do::Notes) => Some("n in the plan"),
            Command::Plan(plan::tab::Do::Text) => Some("t in the plan"),
            Command::SaveChart => Some("S on the chart"),
            Command::Dash(d) => d.key(),
            Command::Diagram(d) => d.key(),
            _ => None,
        }
    }

    /// Its label on a toolbar button, where room is short: the menu's label without its ellipsis, shortened.
    pub fn toolbar_label(&self) -> &'static str {
        match self {
            Command::ApplyEdits => "Apply",
            Command::DiscardEdits => "Discard",
            Command::PreviewChanges => "Preview",
            Command::AllowWrites => "Allow Writes",
            _ => self.label().trim_end_matches('…'),
        }
    }

    /// The grid's key for it, short, as the grid's menu shows it beside the label.
    pub fn grid_key(&self) -> Option<&'static str> {
        match self {
            Command::Copy => Some("Ctrl+C"),
            Command::CopyWithHeaders => Some("Ctrl+Shift+C"),
            Command::ViewValue => Some("v"),
            Command::FilterByValue => Some("="),
            Command::FilterColumn => Some("F"),
            Command::EditCell => Some("F2"),
            Command::SetNull => Some("n"),
            Command::InsertRow => Some("Insert"),
            Command::DuplicateRow => Some("D"),
            Command::DeleteRows => Some("Delete"),
            Command::RevertEdits => Some("u"),
            Command::FollowReference => Some("g"),
            Command::ExportResult => Some("e"),
            Command::KeepResult => Some("k"),
            Command::Diff(diff::Step::With) => Some("d"),
            Command::PreviewChanges => Some("P"),
            _ => None,
        }
    }

    /// The key the menus show: [`Command::key`], else [`Command::local_key`].
    pub fn shortcut(&self, terminal: bool) -> Option<&'static str> { self.key(terminal).or_else(|| self.local_key(terminal)) }
}

/// What the adapter must do after a command, beyond drawing the new state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Quit through Lenz Code's close, which asks about unsaved files.
    Quit,
}

/// The dialog in front of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// The command menu: [`Sql::menu`]'s rows (the commands whose label holds `filter`), the one at `selected` chosen.
    Commands { selected: usize, filter: String },
    /// The grid's menu ([`GRID_MENU`]) at the right-clicked cell.
    GridMenu { selected: usize },
    /// Text in pages (Object Details: columns, keys and indexes, DDL; a plan; pending changes), page `page` shown.
    Pages { title: String, pages: Vec<Page>, page: usize },

    /// The menu of the panel's selected row's connection, with the row index of [`PANEL_MENU`] selected.
    RowMenu { selected: usize },
    /// The connection list, to choose one `to` use.
    Connections { selected: usize, to: Choose },
    /// The Add or Edit Connection form.
    Form(Form),
    /// Delete Connection's question: keep the consoles folder, trash it, or cancel ([`Sql::delete_choices`]).
    Delete { selected: usize, id: String, name: String },
    /// The connection's history, newest first, narrowed by `filter`.
    History { selected: usize, filter: String },
    /// A value in full, from the cell viewer (`cell`), or text to read: Object Details, a query plan.
    Value { title: String, text: String, cell: Option<Viewer> },
    /// A list to choose from, narrowed by typing ([`Sql::pick`]).
    Pick(Pick),
    /// A few fields and a button ([`Prompt`]): bind parameters, a snippet's name, an import, a question.
    Prompt(Prompt),
    /// The shown chart's settings as rows to choose ([`Sql::choices`]), each change drawn at once; the last one closes.
    Chart { selected: usize },
    /// Where and how to export the shown result, as rows to choose ([`Sql::choices`]), the last one writing it.
    Export(Export),
    /// Compare Schemas' sides, as rows to choose ([`Sql::choices`]), the last one comparing them.
    Compare(Compare),
    /// Allow Writes on a Production connection: its name must be typed first.
    AllowWrites { id: String, name: String, typed: String },
    /// Run Statement's choice, with no selection, between the statement at the caret and the queries nested in it
    /// there ([`targets::targets`]): the statement first. The file's text as it was when asked: an edit since makes
    /// the choice stale.
    RunTargets { selected: usize, file: PathBuf, key: code_core::text::SnapshotKey, targets: Vec<targets::Target> },
    /// Choose Schemas: "All schemas", then a row per schema of the connection, each checked when the panel shows it,
    /// then Done ([`Sql::checklist`]). Choosing a row toggles it; Done closes.
    Schemas { selected: usize, connection: String },
    /// Match Rows By: a row per column two compared results share, checked when rows are matched by it, then what the
    /// boxes come to ([`Sql::checklist`]).
    MatchBy { selected: usize, by: Vec<bool> },
    /// Agent Connections: a row per connection, checked when agents reach it, then Done ([`Sql::checklist`]).
    AgentConnections { selected: usize },
    About,
}

/// A page of a [`Dialog::Pages`]: its tab's label, its text, and how the text is highlighted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub label: String,
    pub text: String,
    pub lang: highlight::Lang,
}

/// The active file's connection, for a top bar: what it is, and whether it can write (`None` while it is not open).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub kind: &'static str,
    pub production: bool,
    pub writes: Option<bool>,
    /// Why it is not open: being opened, or failed.
    pub waits: Option<&'static str>,
}



/// The value viewer's cell: its result, fetched row and column, and how it shows the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewer {
    pub statement: u64,
    pub row: usize,
    pub column: usize,
    pub mode: result::ViewMode,
}

/// What a [`Dialog::Pick`] lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    /// Tables, views and columns of every schema read.
    Objects,
    Snippets,
    /// The formats Copy As writes the selection in.
    CopyAs,
    /// The server's sessions, as Sessions read them.
    Sessions,
    /// The connections to compare the selected table's data with.
    CompareData,
    /// The results to compare the shown one with.
    Compared,
    /// The kinds of chart; Edit Chart… comes back after one is chosen when it asked.
    ChartKind { editing: bool },
    /// The dashboards, to add a saved chart to one.
    Dashboards,
    /// The saved charts, to add one to the dashboard in front.
    DashCharts,
    /// How often the dashboard in front is read again.
    DashEvery,
    /// Palettes, and the parts whose own colour can be chosen.
    Colors(colors::Painted),
    /// Colours for one part; `back`: the list it came from opens again.
    Ink { of: colors::Painted, part: usize, back: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub kind: PickKind,
    pub selected: usize,
    pub filter: String,
}

/// A row of a [`Dialog::Pick`]: its text, a dimmed detail, and why it cannot be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickRow {
    pub label: String,
    pub detail: String,
    pub ready: Ready,
    pub inks: colors::Inks,
}

impl Default for PickRow { fn default() -> Self { Self { label: String::new(), detail: String::new(), ready: Ok(()), inks: colors::Inks::None } } }

/// A run waiting on a [`Prompt`]: its file as it was, and its statements (bytes and text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub file: PathBuf,
    pub key: code_core::text::SnapshotKey,
    pub statements: Vec<(Range<usize>, String)>,
    /// The bind parameters' values, once typed.
    pub values: Option<Vec<(String, String)>>,
    /// The chart the lines above each hold.
    saved: Vec<Option<saved::Saved>>,
    pub(crate) mode: Mode,
}

/// What is asked of the statements sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Run,
    /// Its plan alone: nothing runs.
    Explain,
    /// Its plan with real numbers: it runs, and the plan comes in place of its rows.
    Measure,
}

/// What a [`Dialog::Prompt`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// The values of a run's placeholders, a field each.
    Parameters(Waiting),
    /// Statements that may write, on a Production connection: run them?
    ConfirmRun(Waiting),
    /// Apply the shown result's edits on a Production connection?
    ConfirmApply,
    /// A name for this SQL.
    SaveSnippet { sql: String },
    /// A name for the chart of result `statement` of this file.
    SaveChart { file: PathBuf, statement: u64 },
    /// A file to import into connection `connection`'s `table`, or into a new table.
    Import { connection: String, table: Option<meta::TableRef> },
    /// The text a column of result `statement` must hold.
    ColumnFilter { statement: u64, column: usize },
    /// How small a difference between numbers is none in comparison `statement`.
    Under { statement: u64 },
    /// End session `pid` on link `link`?
    Terminate { link: u64, pid: String },
    /// A name for a new dashboard, with this chart in it.
    NewDashboard { chart: Option<PathBuf> },
    /// The words of the dashboard's text `tile`, or of a new one.
    DashText { tile: Option<usize> },
    /// The values of the dashboard's parameters, a field each.
    DashValues { parameters: Vec<dash::file::Parameter> },
}

/// A dialog of fields, then its button and Cancel: [`Prompt::focus`] counts both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub title: String,
    /// A line or two above the fields, kept current as they change.
    pub note: String,
    pub fields: Vec<PromptField>,
    pub focus: usize,
    /// Its button's label.
    pub submit: &'static str,
}

impl Prompt {
    /// Whether the focus is on its button (`Some(true)`), on Cancel (`Some(false)`), or on a field.
    pub fn button(&self) -> Option<bool> {
        match self.focus.checked_sub(self.fields.len()) { None => None, Some(0) => Some(true), Some(_) => Some(false) }
    }
}

/// A field of a [`Prompt`]: typed text, or one of its choices (Left and Right step through them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptField {
    pub label: String,
    pub value: String,
    pub choices: Vec<String>,
}

/// The export dialog's choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub selected: usize,
    pub path: String,
    pub format: export::Format,
    pub rows: Taken,
    /// The file exists and Export was chosen once: the next replaces it.
    pub replace: bool,
}

/// What an export writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The pivot table's innermost lines.
    Pivot,
    /// With the totals and subtotals.
    PivotTotals,
    Fetched,
    /// Every row: the statement runs again.
    Whole,
}

/// The compare dialog's choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compare {
    pub selected: usize,
    /// The left side's connection, by its index in the list.
    pub left: usize,
    /// The right side's connection; the list's length: a folder of `.sql` files.
    pub right: usize,
    pub folder: String,
}

/// A one-line text field: the one taking the keys is [`Sql::text_field`], and [`Command::Edit`] edits it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextField {
    /// The connection form's focused field, one without choices.
    Form(Field),
    /// Export's file path.
    ExportPath,
    /// Compare Schemas' folder.
    CompareFolder,
    /// The name Allow Writes asks for.
    WritesName,
    /// Query History's filter.
    HistoryFilter,
    /// The shown result's filter, by its statement's id.
    ResultFilter(u64),
    /// The grid cell being typed in, by its result's statement id.
    Cell(u64),
    /// A [`Dialog::Pick`]'s filter.
    PickFilter,
    /// A [`Dialog::Prompt`]'s field.
    Prompt(usize),
    /// The command menu's filter.
    MenuFilter,
    /// The Database panel's filter.
    PanelFilter,
    /// What the schema diagram finds.
    DiagramFind,
}

/// The text field taking the keys, as both adapters draw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextView<'a> {
    pub field: TextField,
    /// Its text as shown: the password as dots.
    pub shown: std::borrow::Cow<'a, str>,
    /// Its caret and selection, as bytes of `shown`.
    pub cursor: Cursor,
    /// Arrows, Home and End move its caret rather than the dialog's selected row; typing reaches it either way.
    pub keys: bool,
}

/// A list dialog's title, rows (each with why it cannot be chosen) and selected row.
pub type Choices = (String, Vec<(String, Result<(), &'static str>)>, usize);

/// A checklist row: its label and whether it is checked, or `None` for a row without a box (Done).
pub type Choice = (String, Option<bool>);

/// What a choice in the connection list does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choose {
    /// `file` runs against it.
    File(PathBuf),
    Edit,
    Delete,
}

impl Choose {
    pub fn title(&self) -> String {
        match self {
            Choose::File(file) => format!("Connection for {}", file.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())),
            Choose::Edit => "Edit Connection".to_owned(),
            Choose::Delete => "Delete Connection".to_owned(),
        }
    }
}

/// An open connection.
struct Link {
    connection: Connection,
    serial: u64,
    db: db::Db,
    /// The schema once open; `None` while opening.
    catalog: Option<Arc<Catalog>>,
    history: history::History,
    /// The Refresh on its way, by number, 0 when none: an older one's schema is dropped.
    schema: u64,
    /// Opened for writing: statements run in a transaction.
    writes: bool,
    tx: Tx,
    /// A Commit (`true`) or Rollback on its way.
    ending: Option<bool>,
    /// Tables described for editing, details and Generate SQL, by their SQL name.
    tables: HashMap<String, work::Described>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunKind {
    /// The statement at the caret, or a choice between it and the queries nested in it there.
    Statement,
    /// This range of the active file, chosen from [`Dialog::RunTargets`].
    Range(Range<usize>),
    /// The statement starting at this offset (its gutter control).
    At(usize),
    Selection,
    File,
}

/// A file's results: one tab per statement of its last run, kept until the file closes.
#[derive(Debug)]
pub struct Results {
    pub statements: Vec<Statement>,
    /// The tab shown.
    pub shown: usize,
    /// The connection's name the run used.
    pub connection: String,
    /// Client time of the whole run, once it ended.
    pub total: Option<Duration>,
}

impl Results {
    pub fn shown(&self) -> Option<&Statement> { self.statements.get(self.shown) }
    fn shown_mut(&mut self) -> Option<&mut Statement> { self.statements.get_mut(self.shown) }
    /// The last run's own, without those kept from earlier ones.
    fn run(&self) -> impl Iterator<Item = &Statement> { self.statements.iter().filter(|s| !s.earlier) }
}

/// A run in progress.
struct Run {
    file: PathBuf,
    /// The link it runs on.
    link: u64,
    started: Instant,
    /// The statement sent and when.
    sent: Option<(u64, Instant)>,
    /// The run's first statement: Stop ends it and every later one.
    first: u64,
    stopping: bool,
    /// A statement failed: the rest are skipped.
    failed: bool,
    statements: usize,
    /// Why Stop restarted the database's session (DuckDB's CLI exits when interrupted; Redshift's query may outlive
    /// cancel).
    restarted: Option<&'static str>,
}

/// The grid cursor after `to`, clamped to the shown result.
fn moved(s: &Statement, to: GridMove) -> (usize, usize) {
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
    (row.min(rows), column.min(columns))
}

/// The settings Lenz SQL keeps after handing the editor its own.
struct Settings {
    connections: Option<PathBuf>,
    history: Option<PathBuf>,
    clock: Clock,
    trash: Option<PathBuf>,
    exports: Option<PathBuf>,
    /// The hosted editor's settings file, where `duckdb_executable` goes.
    editor: PathBuf,
    compare: PathBuf,
    exe: Option<PathBuf>,
    terminal: bool,
}

/// What Lenz SQL last told Lenz Code, so it tells it again only on a change.
#[derive(Default)]
struct Told {
    /// Each file's link serial and the catalog that went with it (by address; 0: none).
    sql: HashMap<PathBuf, (u64, usize)>,
    mark: Option<(PathBuf, Range<usize>)>,
    status: String,
    notice: Option<String>,
    /// The gutter controls told per file, and the count of control clicks acted on.
    runs: HashSet<PathBuf>,
    click: u64,
    /// Whether Search Everywhere was open, what it was given, and the count of choices acted on.
    searching: bool,
    search: Vec<Command>,
    action: u64,
    /// The files told to be warned about: Production connections'.
    warn: Vec<PathBuf>,
    /// The plan whose notes a file has, and the line its statement starts on.
    notes: Option<(PathBuf, u64, usize)>,
    /// The caret as it last selected a plan's step.
    caret: Option<(PathBuf, usize)>,
}

pub struct Sql {
    /// The series, bars and slices an open list of colours names.
    parts: Vec<String>,
    config: Settings,
    consoles: PathBuf,
    connections: Vec<Connection>,
    /// Why entries of the connection list were skipped, or a folder could not be made.
    problems: Vec<String>,
    files: consoles::Files,
    dialog: Option<Dialog>,
    notice: Option<String>,
    /// Copied text the adapter has not put on the clipboard yet.
    clipboard: Option<String>,
    links: Vec<Link>,
    /// Why a connection could not be opened, until Connect or Reload.
    failed: HashMap<String, String>,
    /// The connections Disconnect closed: not opened by the active file or a reload.
    disconnected: HashSet<String>,
    results: HashMap<PathBuf, Results>,
    /// Each open SQL file's run gutter.
    gutters: HashMap<PathBuf, gutter::Gutter>,
    run: Option<Run>,
    /// The running statement's file, range and the file's text identity when the run read it.
    mark: Option<(PathBuf, Range<usize>, code_core::text::SnapshotKey)>,
    /// Where the noted plan's statement stands in this text of the active file.
    standing: Option<(code_core::text::SnapshotKey, plan_tab::Stands)>,
    /// Files whose connection was asked for once already.
    asked: HashSet<PathBuf>,
    told: Told,
    outbox: async_channel::Sender<Event>,
    inbox: async_channel::Receiver<Event>,
    serial: u64,
    area: Area,
    /// Whether the shown result's filter is being typed.
    filtering: bool,
    /// The caret and selection of the text field they were last set in; another field starts at its end.
    field_cursor: Option<(TextField, Cursor)>,
    panel: panel::Panel,
    /// The results pane's height and the chart side bar's width.
    layout: layout::Layout,
    /// The panel's rows need building again (connections, consoles or a schema changed).
    panel_dirty: bool,
    /// The files open at the last sync: a change may have added a console.
    panel_open: HashSet<PathBuf>,
    /// A whole-result export on its way: its number, link and target.
    exporting: Option<(u64, u64, PathBuf)>,
    /// The editor's `duckdb_executable` setting, as of the last sync.
    duckdb: Option<PathBuf>,
    /// Compare Schemas reading its sides.
    comparing: Option<Comparing>,
    /// Lenz Diff to start, for the adapter.
    launch: Option<lenz_content::open::Launch>,
    /// Catalog reads on their way, by number, and what each is for.
    reads: HashMap<u64, work::Reading>,
    /// A table view opened and waiting for its file to load, to run it.
    pending_run: Option<PathBuf>,
    /// A table view's next run sorts its view by this column, as its ORDER BY does.
    next_sort: Option<(PathBuf, usize, bool)>,
    /// Edits being applied.
    applying: Option<work::Applying>,
    /// A CSV import on its way.
    importing: Option<tools::Importing>,
    /// Whether AI Features are on, as of the last sync.
    ai: bool,
    /// Whether a terminal had the keys at the last sync: one that takes them brings them back to Lenz Code's view.
    terminal: bool,
    /// The agents' sessions and what they asked.
    #[cfg(all(feature = "ai", unix))]
    desk: agent::Desk,
    snippets: snippets::Snippets,
    /// The values last typed for bind parameters, by name.
    params: HashMap<String, String>,
    /// SQL Generate SQL wrote, for a console of this connection id: inserted at the next sync.
    insert: Option<(String, String)>,
    /// The sessions Sessions last read: the link and the rows.
    sessions: Option<(u64, db::Table)>,
    /// A schema diagram being read.
    diagramming: Option<work::Diagramming>,
    /// The schema diagram: in front, or as it was left.
    diagram: Option<diagram::Diagram>,
    /// Compare Data on its way.
    data_compare: Option<work::DataCompare>,
    /// What was chosen for the last comparison, with its earlier result.
    wished: Option<(u64, diff::Wish)>,
    /// The open dashboards.
    dash: dash::Desk,
}

/// A schema compare on its way: its number, the connections it reads (each with its link serial, once written its
/// folder) and the folder of `.sql` files it compares with instead of a second connection.
struct Comparing {
    request: u64,
    sides: Vec<(u64, Connection, Option<Written>)>,
    folder: Option<PathBuf>,
}

/// A side's written folder and its object count.
type Written = (PathBuf, usize);

/// Why a command needs a connection.
const NO_CONNECTION: &str = "This file has no connection: choose one (Choose Connection…)";
const NO_FILE: &str = "Open an SQL file first";
const RUNNING: &str = "A run is in progress: Stop it first";
const NOT_OPENED: &str = "The connection could not be opened: fix it, then Connect (right-click it in the Database panel, or F7)";
const DISCONNECTED: &str = "Disconnected: Connect first (right-click the connection in the Database panel, or F7)";
const WORKING: &str = "The connection is at work: wait for it or Stop it first";
const NO_CONNECTIONS: &str = "No connections yet: add one (Add Connection…)";
const NO_FORM: &str = "No connection form is open";
const NO_QUESTION: &str = "Allow Writes is not asking for a name";
/// A password character as both adapters show it.
const DOT: &str = "•";
/// Why Copy and Cut do nothing in the connection form's password field.
pub const NO_PASSWORD_COPY: &str = "The password is never copied";
const PANEL_HIDDEN: &str = "The Database panel is hidden: show it with Alt+1";
const NO_ROW: &str = "No such row in the Database panel";
const EXPORTING: &str = "An export is in progress: Stop it first";
/// Why a chart's settings cannot change: the table is shown.
const NO_MARK: &str = "Nothing is marked on the chart: click it, or use the arrow keys";
const CHART_HIDDEN: &str = "The table is shown: show the chart first";
const COMPARING: &str = "A schema compare is reading its sides: wait for it or Stop it";
const NO_COMPARE: &str = "No schema compare is open";
pub const COMPARE_IN_TRANSACTION: &str = "A side has a write transaction open: Commit or Rollback it first";
/// Why Compare's folder takes no typing while its right side is a connection.
pub const RIGHT_CONNECTION: &str = "The right side is a connection: choose Folder of .sql files to type one";
/// Why a statement exports only its fetched rows.
const NOT_PLAIN: &str = "Only plain reads (SELECT, VALUES, SHOW, EXPLAIN) run again: export the fetched rows";
/// Delete Connection's choices: keep the folder, trash it, cancel.
pub const DELETE_CHOICES: usize = 3;
/// Why a command waits for the end of a write transaction.
pub const IN_TRANSACTION: &str = "A transaction is open: Commit or Rollback first";
/// Why a connection, named beside it, cannot be edited or deleted now.
pub const ITS_TRANSACTION: &str = "Its write transaction is open: Commit or Rollback first";
/// Why only Rollback goes on.
pub const ABORTED: &str = "The transaction was aborted: Rollback first";
/// Why a writable connection's whole result is not run again.
pub const WRITABLE_EXPORT: &str = "Writes are allowed: the statement does not run again; export the fetched rows";
/// Why a statement is not sent in write mode: Commit and Rollback end the transaction.
pub const TX_CONTROL: &str = "Lenz SQL runs writes in its own transaction: use Commit or Rollback, not the statement";
/// Why ATTACH is not sent in write mode.
pub const ATTACH: &str = "Writes are allowed on this connection's database only: attach other databases on a read-only connection";

impl Sql {
    /// Lenz SQL: its consoles folder with one folder per connection, and the editor's session for Lenz Code's view,
    /// with the host profile set. The adapter opens the view on [`Sql::consoles`].
    pub fn new(config: Config) -> (Self, Session) {
        let Config { connections: list, history, consoles: root, files, editor, clock, trash, panel, exports, snippets, compare, exe, terminal,
            #[cfg(all(feature = "test-support", feature = "ai", unix))]
            claude } = config;
        let config = Settings { connections: list, history, clock, trash, exports, editor: editor.settings.clone(), compare, exe, terminal };
        let (connections, mut problems) = connections::load(config.connections.as_deref()).unwrap_or_else(|e| (Vec::new(), vec![e]));
        problems.extend(consoles::ensure(&root, &connections));
        let mut editor = Session::with_text_input(editor, true);
        editor.dispatch(Code::SetHost(Some(host())));
        #[cfg(all(feature = "test-support", feature = "ai", unix))]
        if let Some((runtime, program)) = claude {
            editor.set_claude_folders(code_core::session::ClaudeFolders { claude: None, runtime });
            editor.set_claude_program(program);
        }
        let (outbox, inbox) = async_channel::unbounded();
        let notice = problems.first().map(|p| format!("connections: {p}"));
        let sql = Self {
            parts: Vec::new(),
            config, consoles: root, connections, problems, files: consoles::Files::load(files), dialog: None, notice, clipboard: None,
            links: Vec::new(), failed: HashMap::new(), disconnected: HashSet::new(), results: HashMap::new(), gutters: HashMap::new(), run: None, mark: None, standing: None, asked: HashSet::new(), told: Told::default(),
            outbox, inbox, serial: 0, area: Area::Editor, filtering: false, field_cursor: None, panel: panel::Panel::load(panel), layout: layout::Layout::default(), panel_dirty: true,
            panel_open: HashSet::new(), exporting: None, duckdb: editor.state().duckdb_executable().map(Path::to_owned),
            comparing: None, launch: None, reads: HashMap::new(), pending_run: None, next_sort: None, applying: None, importing: None, ai: false, terminal: false,
            #[cfg(all(feature = "ai", unix))]
            desk: agent::Desk::default(),
            snippets: snippets::Snippets::load(snippets), params: HashMap::new(), insert: None, sessions: None, diagramming: None, diagram: None, data_compare: None, wished: None, dash: dash::Desk::default(),
        };
        let mut sql = sql;
        sql.panel.read_consoles(&sql.consoles);
        let schemas: Vec<String> = sql.panel.schemas_shown().map(str::to_owned).collect();
        for id in schemas { sql.open(&id); }
        sql.rebuild();
        (sql, editor)
    }

    /// The folder Lenz Code's view opens.
    pub fn consoles(&self) -> &Path { &self.consoles }
    pub fn connections(&self) -> &[Connection] { &self.connections }
    /// Why entries of the connection list were skipped.
    pub fn problems(&self) -> &[String] { &self.problems }
    /// Where keys go when no dialog is open.
    pub fn area(&self) -> Area { self.area }
    pub fn dialog(&self) -> Option<&Dialog> { self.dialog.as_ref() }
    /// The last command's outcome or refusal.
    pub fn notice(&self) -> Option<&str> { self.notice.as_deref() }
    /// The Database panel: its rows, selection, search, shown state and width.
    pub fn panel(&self) -> &panel::Panel { &self.panel }

    /// The results pane's height and the chart side bar's width.
    pub fn layout(&self) -> &layout::Layout { &self.layout }

    /// The panel's rows again from the connections, their consoles and schemas.
    fn rebuild(&mut self) {
        let (links, failed, disconnected) = (&self.links, &self.failed, &self.disconnected);
        let schema = |id: &str| match (links.iter().find(|l| l.connection.id == id), failed.get(id)) {
            // The reason stands on a row of its own, under the connection.
            (_, Some(_)) => panel::Schema::Failed("Not connected"),
            (None, None) if disconnected.contains(id) => panel::Schema::Failed("Disconnected"),
            (Some(l), None) => l.catalog.as_deref().map_or(panel::Schema::Loading, panel::Schema::Ready),
            (None, None) => panel::Schema::Closed,
        };
        let problems = |c: &Connection| failed.get(&c.id).cloned();
        self.panel.build(&self.connections, problems, &self.consoles, schema);
        // A described table's columns say which are its key and which reference another table.
        let mut table: Option<(usize, Arc<meta::TableInfo>)> = None;
        let links = &self.links;
        let connections = &self.connections;
        for row in self.panel.rows_mut() {
            match &row.item {
                panel::Item::Relation(name) | panel::Item::View(name) => {
                    table = connections.iter().find(|c| c.id == row.connection).and_then(|c| {
                        let sql = meta::TableRef::of_catalog(c.kind, name)?.sql;
                        match links.iter().find(|l| l.connection.id == c.id)?.tables.get(&sql)? { work::Described::Ready(info) => Some((row.depth, info.clone())), _ => None }
                    });
                }
                panel::Item::Column(_) => if let Some((depth, info)) = table.as_ref().filter(|(d, _)| row.depth > *d) {
                    let _ = depth;
                    let note = if info.primary_key.contains(&row.label) { Some("PK".to_owned()) } else {
                        info.foreign_keys.iter().find(|f| f.columns.contains(&row.label)).map(|f| format!("→ {}", f.table))
                    };
                    if let Some(note) = note { row.detail = format!("{note} · {}", row.detail); }
                },
                _ => table = None,
            }
        }
        self.panel_dirty = false;
    }

    /// The connection Refresh Schema and New Console act on: the panel's selected row's while the panel has the keys,
    /// else the active file's, else the panel's selected row's.
    fn target(&self, editor: &Session) -> Option<&Connection> {
        let selected = || self.panel.selected_row().filter(|_| self.panel.shown).and_then(|r| self.connections.iter().find(|c| c.id == r.connection));
        if self.area == Area::Panel { return selected(); }
        active_file(editor).and_then(|f| self.connection_of(&f)).or_else(selected)
    }

    /// Closes the panel's filter on its row `i`: the nodes above it expanded and it selected, then a node expanded and a
    /// console opened.
    fn reveal_match(&mut self, i: usize, editor: &mut dyn Editor) -> Effect {
        let Some(row) = self.panel.rows().get(i).filter(|r| r.item != panel::Item::Note).cloned() else { return Effect::None };
        let ancestors = self.panel.ancestors(i);
        self.panel.close_filter(false);
        self.panel.select_id(row.id.clone(), &ancestors);
        self.panel.read_consoles(&self.consoles);
        self.rebuild();
        let Some(at) = self.panel.selected() else { return Effect::None };
        match row.item {
            _ if row.expanded.is_some() => { if !self.panel.is_expanded(&row.id) { self.panel_toggle(at); } }
            panel::Item::Console(_) | panel::Item::Chart(_) | panel::Item::Dashboard(_) => return self.apply(Command::PanelActivate(at), editor),
            _ => {}
        }
        Effect::None
    }

    /// Expands or collapses panel row `i`; an expanded Schema opens its connection, an expanded Consoles reads its files.
    fn panel_toggle(&mut self, i: usize) {
        let row = self.panel.rows().get(i).cloned();
        if let Some(id) = self.panel.toggle(i) {
            // An expanded table is described too, so its key and references show on its columns.
            if let Some(row) = &row && let panel::Item::Relation(name) | panel::Item::View(name) = &row.item
                && let Some(c) = self.connections.iter().find(|c| c.id == row.connection)
                && let Some(table) = meta::TableRef::of_catalog(c.kind, name)
                && let Some(link) = self.links.iter().find(|l| l.connection.id == c.id && l.catalog.is_some()).map(|l| l.serial) {
                self.describe(link, table, work::Then::Nothing);
            }
            if let Some(c) = id.strip_suffix("/schema") { self.open(c); }
            if id == dash::FOLDER || id.ends_with("/consoles") || id.ends_with("/charts") || self.connections.iter().any(|c| c.id == id) { self.panel.read_consoles(&self.consoles); }
        }
        self.panel_dirty = true;
    }

    /// Where to add a connection, for the empty state.
    pub fn connections_hint(&self) -> String {
        match &self.config.connections {
            Some(_) => "Add one with Add Connection… (F7)".to_owned(),
            None => "Add one to connections.toml in Lenz SQL's settings folder".to_owned(),
        }
    }

    /// The active file's results, for the results pane.
    pub fn results(&self, editor: &Session) -> Option<&Results> { self.results.get(&active_file(editor)?) }

    /// The shown result's filter while it is being typed.
    pub fn filtering(&self, editor: &Session) -> Option<&str> {
        self.results(editor).and_then(Results::shown).filter(|_| self.filtering).map(|s| s.view.filter.as_str())
    }

    /// The connection `file` runs against, by its folder or the user's pick.
    pub fn connection_of(&self, file: &Path) -> Option<&Connection> {
        let id = consoles::folder_of(&self.consoles, file).or_else(|| self.files.get(file).map(str::to_owned))?;
        self.connections.iter().find(|c| c.id == id)
    }

    /// The history list's rows, as [`Sql::history`] gives the entries.
    pub fn history_rows(&self, editor: &Session) -> Vec<history::Row> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.history(editor).iter().map(|(e, runs)| e.row(now, *runs)).collect()
    }

    /// The statements run on the active file's connection, the newest run of each and how often it ran, newest first,
    /// narrowed by the history list's filter.
    pub fn history(&self, editor: &Session) -> Vec<(&history::Entry, usize)> {
        let filter = match &self.dialog { Some(Dialog::History { filter, .. }) => filter.to_lowercase(), _ => String::new() };
        self.active_link(editor).map_or_else(Vec::new, |l| l.history.statements(|sql| filter.is_empty() || sql.to_lowercase().contains(&filter)))
    }

    /// The running statement: its file and its bytes there.
    pub fn running(&self) -> Option<(&Path, Range<usize>)> {
        let run = self.run.as_ref()?;
        let (id, _) = run.sent?;
        self.results.get(&run.file)?.statements.iter().find(|s| s.id == id).map(|s| (run.file.as_path(), s.range.clone()))
    }

    /// Whether something is in flight, so the adapter repaints the timer and waits for replies.
    pub fn busy(&self) -> bool {
        self.run.is_some() || self.links.iter().any(|l| l.catalog.is_none() || l.ending.is_some())
            || self.results.values().any(|r| r.statements.iter().any(|s| s.fetching))
            || !self.reads.is_empty() || self.applying.is_some() || self.importing.is_some() || self.pending_run.is_some()
            || self.diagramming.is_some() || self.data_compare.is_some() || self.diff_busy() || self.plan_busy() || self.agent_busy() || self.dash_busy()
    }

    /// Lenz SQL's status item in Lenz Code's status bar: a run's progress with its timer, else the active file's
    /// connection and its state.
    pub fn status(&self, editor: &Session) -> String {
        if let Some(running) = self.running_status().or_else(|| self.agent_status()) { return running; }
        let Some(file) = active_file(editor) else { return String::new() };
        if !is_sql(&file) { return String::new(); }
        let Some(c) = self.connection_of(&file) else { return "No connection".to_owned() };
        // The tag in words as well as colour.
        let tag = if c.production { " · Production" } else { "" };
        match self.links.iter().find(|l| l.connection.id == c.id) {
            _ if self.not_open(&c.id).is_some() => format!("{}{tag} · not connected", c.name),
            Some(l) if l.catalog.is_none() => format!("Connecting to {}…{tag}", c.name),
            Some(l) => {
                let mode = match (l.writes, l.tx) {
                    (false, _) => "read-only",
                    (true, Tx::None) => "writes allowed",
                    (true, Tx::Open) => "transaction open: Commit or Rollback",
                    (true, Tx::Aborted) => "transaction aborted: Rollback",
                };
                format!("{} · {}{tag} · {mode}", c.name, c.kind.label())
            }
            None => format!("{} · {}{tag}", c.name, c.kind.label()),
        }
    }

    /// A run's progress with its timer, while something runs.
    pub fn running_status(&self) -> Option<String> {
        let run = self.run.as_ref()?;
        let now = (self.config.clock)();
        let (n, k) = self.results.get(&run.file).map_or((0, 0), |r| (r.run().filter(|s| s.id >= run.first).count(), r.run().filter(|s| s.id >= run.first).position(|s| s.state == State::Running).map_or(0, |k| k + 1)));
        let time = run.sent.map_or(Duration::ZERO, |(_, at)| now.saturating_duration_since(at));
        Some(format!("{} statement {k} of {n} · {}", if run.stopping { "Stopping" } else { "Running" }, statement::seconds(time)))
    }

    /// The active file's connection in parts, as [`Sql::status`] says them in one line.
    pub fn place(&self, editor: &Session) -> Option<Place> {
        let c = active_file(editor).filter(|f| is_sql(f)).and_then(|f| self.connection_of(&f))?;
        let failed = self.not_open(&c.id).is_some();
        let link = self.links.iter().find(|l| l.connection.id == c.id);
        let writes = link.filter(|l| l.catalog.is_some() && !failed).map(|l| l.writes);
        let waits = if failed { Some("Not connected") } else { link.filter(|l| l.catalog.is_none()).map(|_| "Connecting…") };
        Some(Place { name: c.name.clone(), kind: c.kind.label(), production: c.production, writes, waits })
    }

    /// What a top bar calls the active file's place: its connection's name, else whether there is one to choose.
    pub fn place_title(&self, editor: &Session) -> String {
        self.place(editor).map_or_else(|| if self.connections.is_empty() { "No connection" } else { APP_NAME }.to_owned(), |p| p.name)
    }

    /// Connection `id`'s colour, if it has one: both adapters draw its panel row in it.
    pub fn color(&self, id: &str) -> Option<connections::Color> { self.connections.iter().find(|c| c.id == id).and_then(|c| c.color) }

    /// The colour of the active file's connection, if it has one: both adapters mark the results pane with it.
    /// The results bar's control for staged edits: Apply Edits, or Allow Writes… while the result's connection is
    /// read-only and could write.
    pub fn apply_control(&self, editor: &Session) -> Command {
        let read_only = self.result_link(editor).is_some_and(|l| !l.writes);
        if read_only && self.ready(&Command::AllowWrites, editor).is_ok() { Command::AllowWrites } else { Command::ApplyEdits }
    }

    /// The highlighted spans of a dialog's `text` in `lang`, SQL in the active connection's dialect; none for text past
    /// [`HIGHLIGHT_BYTES`], whose spans would cost more than they help.
    pub fn highlight(&self, text: &str, lang: highlight::Lang, editor: &Session) -> Vec<(Range<usize>, highlight::Class)> {
        if text.len() > HIGHLIGHT_BYTES { return Vec::new(); }
        let kind = self.target(editor).map_or(connections::Kind::Sqlite, |c| c.kind);
        highlight::spans(text, lang, kind)
    }

    pub fn active_color(&self, editor: &Session) -> Option<connections::Color> { active_file(editor).and_then(|f| self.connection_of(&f)).and_then(|c| c.color) }

    /// Whether connection `id` is tagged Production: both adapters colour its panel row.
    pub fn production(&self, id: &str) -> bool { self.connections.iter().any(|c| c.id == id && c.production) }

    /// The write transaction Commit and Rollback end, which both adapters keep in view with them while it lasts: its
    /// connection's name and state.
    pub fn transaction(&self, editor: &Session) -> Option<(&str, Tx)> { self.tx_link(editor).map(|l| (l.connection.name.as_str(), l.tx)) }

    /// The write transaction Commit and Rollback act on: the target connection's when it has one, else any.
    fn tx_link(&self, editor: &Session) -> Option<&Link> {
        let open = |l: &&Link| l.tx != Tx::None;
        self.target(editor).and_then(|c| self.links.iter().find(|l| l.connection.id == c.id)).filter(open).or_else(|| self.links.iter().find(open))
    }

    /// Whether the target connection can open again for writing (`writes`) or read-only, else why not.
    fn switchable(&self, editor: &Session, writes: bool) -> Result<(), &'static str> {
        let c = self.target(editor).ok_or("Open a file with a connection, or select one in the Database panel, first")?;
        if self.failed.contains_key(&c.id) { return Err(NOT_OPENED); }
        if self.run.is_some() { return Err(RUNNING); }
        if self.exporting.is_some() { return Err(EXPORTING); }
        // Reopening would drop a side's link and its reply.
        if self.comparing.is_some() { return Err(COMPARING); }
        if self.results.values().any(|r| r.statements.iter().any(|s| s.fetching)) { return Err("A page is on its way: wait for it or Stop it first"); }
        match self.links.iter().find(|l| l.connection.id == c.id) {
            Some(l) if l.catalog.is_none() => Err("Still connecting"),
            Some(l) if l.writes == writes => Err(if writes { "Writes are allowed already" } else { "The connection is read-only already" }),
            Some(l) if l.tx != Tx::None => Err(IN_TRANSACTION),
            None if !writes => Err("The connection is read-only already"),
            _ => Ok(()),
        }
    }

    /// Whether Commit (`commit`) or Rollback can end a write transaction, else why not.
    fn endable(&self, editor: &Session, commit: bool) -> Result<(), &'static str> {
        let l = self.tx_link(editor).ok_or("No transaction is open")?;
        if l.ending.is_some() { return Err("A Commit or Rollback is on its way"); }
        if self.run.as_ref().is_some_and(|r| r.link == l.serial) { return Err(RUNNING); }
        if commit && l.tx == Tx::Aborted { return Err(ABORTED); }
        Ok(())
    }

    /// Replies from the database threads, for the adapter to wait on; hand each to [`Sql::receive`].
    pub fn events(&self) -> async_channel::Receiver<Event> { self.inbox.clone() }

    /// Applies every reply already waiting; returns whether any arrived.
    pub fn drain(&mut self, editor: &mut dyn Editor) -> bool {
        let mut any = false;
        while let Ok(event) = self.inbox.try_recv() {
            self.apply_event(event);
            any = true;
        }
        if any { self.sync(editor); }
        any
    }

    fn active_link(&self, editor: &Session) -> Option<&Link> {
        let id = &self.connection_of(&active_file(editor)?)?.id;
        self.links.iter().find(|l| &l.connection.id == id)
    }

    /// The open link the active file's results came from: its pages and a whole export are its, also after Choose
    /// Connection gave the file another.
    fn result_link(&self, editor: &Session) -> Option<&Link> {
        let results = self.results(editor)?;
        if results.shown().is_some_and(|s| s.unlinked().is_some()) { return None; }
        let name = &results.connection;
        self.links.iter().find(|l| &l.connection.name == name)
    }

    /// Why connection `id` stays closed until Connect: it could not be opened, or Disconnect closed it.
    fn not_open(&self, id: &str) -> Option<&'static str> {
        if self.failed.contains_key(id) { Some(NOT_OPENED) } else { self.disconnected.contains(id).then_some(DISCONNECTED) }
    }

    /// Whether Disconnect can close the target connection now, else why not. While it is still connecting only a
    /// compare can wait on it.
    fn closable(&self, editor: &Session) -> Ready {
        let c = self.target(editor).ok_or("Select a connection in the Database panel first")?;
        let l = self.links.iter().find(|l| l.connection.id == c.id).ok_or("The connection is not open")?;
        if l.tx != Tx::None { return Err(IN_TRANSACTION); }
        if self.comparing.is_some() || self.data_compare.is_some() { return Err(WORKING); }
        if l.catalog.is_some() && (self.run.is_some() || self.exporting.is_some() || !self.reads.is_empty() || self.applying.is_some()
            || self.importing.is_some() || self.diagramming.is_some() || self.results.values().any(|r| r.statements.iter().any(|s| s.fetching && s.answer.is_none()))) { return Err(WORKING); }
        Ok(())
    }

    /// Whether the active file can run a statement now, else why not.
    fn runnable(&self, editor: &Session) -> Result<(), &'static str> {
        let file = active_file(editor).filter(|f| is_sql(f)).ok_or(NO_FILE)?;
        let connection = self.connection_of(&file).ok_or(NO_CONNECTION)?;
        if self.run.is_some() { return Err(RUNNING); }
        if self.exporting.is_some() { return Err(EXPORTING); }
        if let Some(why) = self.not_open(&connection.id) { return Err(why); }
        match self.links.iter().find(|l| l.connection.id == connection.id) {
            Some(l) if l.tx == Tx::Aborted => Err(ABORTED),
            Some(l) if l.catalog.is_some() => Ok(()),
            _ => Err("Still connecting"),
        }
    }

    /// Whether Run Statement's open choice can run: the file can run and is as it was when the choice was offered.
    fn run_target_ready(&self, editor: &Session) -> Result<(), &'static str> {
        self.runnable(editor)?;
        match &self.dialog {
            Some(Dialog::RunTargets { file, key, .. }) if active_file(editor).as_ref() == Some(file) && self.snapshot_key(editor) == Some(*key) => Ok(()),
            _ => Err(STALE_TARGETS),
        }
    }

    /// The active file's text version.
    fn snapshot_key(&self, editor: &Session) -> Option<code_core::text::SnapshotKey> {
        let state = editor.state();
        state.active().and_then(|t| state.view(t.id())).map(|v| v.snapshot().key())
    }

    /// Run Statement's open choice: its rows' labels, cut to `width` characters, and the row selected.
    pub fn run_targets(&self, editor: &Session, width: usize) -> Option<(Vec<String>, usize)> {
        let Some(Dialog::RunTargets { selected, file, targets, .. }) = &self.dialog else { return None };
        let state = editor.state();
        let tab = state.tabs().iter().find(|t| t.source() == file.as_path())?;
        let snapshot = state.view(tab.id())?.snapshot();
        let text = snapshot.copy_range(0..snapshot.len_bytes())?;
        Some((targets.iter().map(|t| t.label(&text, width)).collect(), *selected))
    }

    /// Whether `command` can run now, else why not.
    pub fn availability(&self, command: &Command, editor: &Session) -> Result<(), &'static str> {
        let list = matches!(self.dialog, Some(Dialog::Commands { .. } | Dialog::RowMenu { .. } | Dialog::Connections { .. } | Dialog::History { .. }
            | Dialog::Delete { .. } | Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_) | Dialog::RunTargets { .. } | Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. }
            | Dialog::Pick(_) | Dialog::Prompt(_) | Dialog::GridMenu { .. }));
        match command {
            Command::Quit => Ok(()),
            Command::Stop => self.ready(command, editor),
            Command::Dismiss if self.dialog.is_none() => Err("No dialog is open"),
            Command::Dismiss => Ok(()),
            Command::MenuMove(_) | Command::MenuRun | Command::MenuPick(_) | Command::MenuSelect(_) if !list => Err("No list is open"),
            Command::MenuMove(_) | Command::MenuSelect(_) => Ok(()),
            Command::MenuRun | Command::MenuPick(_) => {
                let pick = match (command, &self.dialog) {
                    (Command::MenuPick(i), _) => *i,
                    (_, Some(Dialog::Commands { selected, .. } | Dialog::RowMenu { selected } | Dialog::GridMenu { selected } | Dialog::Connections { selected, .. } | Dialog::History { selected, .. }
                        | Dialog::Delete { selected, .. } | Dialog::Chart { selected, .. } | Dialog::Export(Export { selected, .. }) | Dialog::Compare(Compare { selected, .. })
                        | Dialog::RunTargets { selected, .. } | Dialog::Schemas { selected, .. } | Dialog::AgentConnections { selected } | Dialog::MatchBy { selected, .. } | Dialog::Pick(Pick { selected, .. }) | Dialog::Prompt(Prompt { focus: selected, .. }))) => *selected,
                    _ => 0,
                };
                match &self.dialog {
                    Some(Dialog::Commands { .. }) => self.menu(editor).get(pick).map_or(Err("No such command"), |(_, ready)| *ready),
                    Some(Dialog::GridMenu { .. }) => self.grid_menu().get(pick).map_or(Err("No such command"), |c| self.ready(c, editor)),

                    Some(Dialog::RowMenu { .. }) => self.row_commands().get(pick).map_or(Err("No such command"), |c| self.ready(c, editor)),
                    Some(Dialog::Pick(_)) => self.pick(editor).and_then(|(_, rows, _)| rows.get(pick).map(|r| r.ready)).unwrap_or(Err("No such row")),
                    Some(Dialog::Prompt(p)) => match pick.checked_sub(p.fields.len()) {
                        None if pick >= p.fields.len() => Err("No such field"),
                        Some(1) => Ok(()),
                        Some(n) if n > 1 => Err("No such button"),
                        _ if matches!(command, Command::MenuPick(_)) && pick < p.fields.len() => Ok(()),
                        _ => self.prompt_ready(editor),
                    },
                    Some(Dialog::Connections { .. }) => self.connection_choices().get(pick).map_or(Err("No such connection"), |(_, ready)| *ready),
                    Some(Dialog::History { .. }) => self.history(editor).get(pick).map(|_| ()).ok_or("No such entry"),
                    Some(Dialog::Delete { .. }) => self.delete_choices(editor).get(pick).map_or(Err("No such choice"), |(_, ready)| *ready),
                    Some(Dialog::RunTargets { targets, .. }) => targets.get(pick).map_or(Err("No such choice"), |_| self.run_target_ready(editor)),
                    Some(Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. }) => self.checklist(editor).filter(|(_, rows)| pick < rows.len()).map(|_| ()).ok_or("No such choice"),
                    Some(Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_)) =>
                        self.choices(editor).and_then(|(_, rows, _)| rows.get(pick).map(|r| r.1)).unwrap_or(Err("No such choice")),
                    _ => Err("No list is open"),
                }
            }
            Command::WritesText(_) | Command::ConfirmWrites if matches!(self.dialog, Some(Dialog::AllowWrites { .. })) => Ok(()),
            Command::WritesText(_) | Command::ConfirmWrites => Err(NO_QUESTION),
            Command::Filter(_) if matches!(self.dialog, Some(Dialog::History { .. })) => Ok(()),
            Command::ExportPath(_) if matches!(self.dialog, Some(Dialog::Export(_))) => Ok(()),
            Command::ExportPath(_) => Err("No export is open"),
            Command::ComparePath(_) => match &self.dialog {
                Some(Dialog::Compare(c)) if c.right == self.connections.len() => Ok(()),
                Some(Dialog::Compare(_)) => Err(RIGHT_CONNECTION),
                _ => Err(NO_COMPARE),
            },
            Command::MenuCycle(_) if let Some(Dialog::Prompt(p)) = &self.dialog => match p.fields.get(p.focus) {
                Some(f) if !f.choices.is_empty() => Ok(()),
                _ => Err("Nothing to change here"),
            },
            Command::PromptFocus(i) => match &self.dialog {
                Some(Dialog::Prompt(p)) if *i < p.fields.len() + 2 => Ok(()),
                Some(Dialog::Prompt(_)) => Err("No such field"),
                _ => Err("No form is open"),
            },
            Command::ValueMode | Command::CopyValue | Command::EditValue => match &self.dialog {
                Some(Dialog::Value { cell: Some(_), .. }) if *command == Command::EditValue => self.viewer_edit_ready(editor),
                Some(Dialog::Value { cell: Some(_), .. }) => Ok(()),
                _ => Err("No value is open"),
            },
            Command::ShowPage(i) => match &self.dialog {
                Some(Dialog::Pages { pages, .. }) if *i < pages.len() => Ok(()),
                Some(Dialog::Pages { .. }) => Err("No such page"),
                _ => Err("No pages are open"),
            },
            Command::CancelSession | Command::TerminateSession => match &self.dialog {
                Some(Dialog::Pick(Pick { kind: PickKind::Sessions, selected, .. })) => self.session_ready(*selected, *command == Command::TerminateSession),
                _ => Err("Sessions is not open"),
            },
            Command::DeleteSnippet => match &self.dialog {
                Some(Dialog::Pick(Pick { kind: PickKind::Snippets, selected, .. })) if *selected < self.snippet_rows().len() => Ok(()),
                Some(Dialog::Pick(Pick { kind: PickKind::Snippets, .. })) => Err("No snippet is selected"),
                _ => Err("Snippets is not open"),
            },
            Command::MenuCycle(_) => match (&self.dialog, self.choices(editor)) {
                (Some(Dialog::Chart { .. }), Some((_, rows, at)))
                    if self.results(editor).and_then(Results::shown).and_then(|s| Some(at < s.chart.as_ref()?.settings(s.plot.as_ref()?).len())).unwrap_or(false) => rows[at].1,
                (Some(Dialog::Compare(_)), Some((_, rows, at))) if at < 2 => rows[at].1,
                (Some(Dialog::Export(_)), Some((_, rows, at))) if (1..3).contains(&at) => rows[at].1,
                _ => Err("Nothing to change here"),
            },
            Command::FormNext | Command::FormPrevious | Command::FormFocus(_) | Command::FormText(_) | Command::FormKind(_) | Command::FormTest
                | Command::FormSave | Command::FormSubmit | Command::ListDatabases | Command::DatabaseMove(_) | Command::PickDatabase(_) => {
                let Some(Dialog::Form(form)) = &self.dialog else { return Err(NO_FORM) };
                match command {
                    Command::FormFocus(stop) => form.stop_ready(*stop),
                    Command::FormText(text) => match form.focus {
                        Stop::Field(field) => form.field_ready(field).and_then(|()| form.accepts(field, text)),
                        _ => Err("No field has the focus"),
                    },
                    Command::FormTest => form.stop_ready(Stop::Test),
                    Command::FormSave => form.stop_ready(Stop::Save),
                    Command::ListDatabases => form.list_ready(),
                    Command::DatabaseMove(_) => form.picking.map(|_| ()).ok_or("The Database dropdown is closed"),
                    Command::PickDatabase(_) if form.picking.is_none() => Err("The Database dropdown is closed"),
                    Command::PickDatabase(i) => form.databases.get(*i).map(|_| ()).ok_or("No such database"),
                    Command::FormSubmit => match form.focus { Stop::Cancel => Ok(()), Stop::Test => form.stop_ready(Stop::Test), _ => form.stop_ready(Stop::Save) },
                    _ => Ok(()),
                }
            }
            Command::Edit(edit) => self.edit_ready(edit, editor),
            _ if self.dialog.is_some() => Err("Close the dialog first"),
            _ => self.ready(command, editor),
        }
    }

    /// A command's availability with no dialog open: how the command menu shows its rows.
    pub fn ready(&self, command: &Command, editor: &Session) -> Result<(), &'static str> {
        self.diagram_gate(command)?;
        let results = self.results(editor);
        let shown = results.and_then(Results::shown);
        let runnable = || self.runnable(editor);
        match command {
            Command::Quit | Command::ShowCommands | Command::Reload | Command::About => Ok(()),
            Command::ChooseConnection if self.connections.is_empty() => Err(NO_CONNECTIONS),
            Command::AddConnection | Command::EditConnection | Command::DeleteConnection if self.config.connections.is_none() => Err("Lenz SQL has no settings folder for connections.toml"),
            Command::AddConnection => Ok(()),
            // From the Database panel they act on the selected row's connection, else on one chosen from the list.
            Command::EditConnection | Command::DeleteConnection => self.change_ready((self.area == Area::Panel).then(|| self.panel.selected_row()).flatten()
                .map(|r| r.connection.as_str()).filter(|id| self.connections.iter().any(|c| c.id == *id))),
            Command::FormNext | Command::FormPrevious | Command::FormFocus(_) | Command::FormText(_) | Command::FormKind(_) | Command::FormTest
                | Command::FormSave | Command::FormSubmit | Command::ListDatabases | Command::DatabaseMove(_) | Command::PickDatabase(_) => Err(NO_FORM),
            Command::ChooseConnection => match active_file(editor) {
                None => Err(NO_FILE),
                Some(f) if consoles::folder_of(&self.consoles, &f).is_some() => Err("A console's connection is its folder"),
                Some(_) if self.run.is_some() => Err(RUNNING),
                Some(_) => Ok(()),
            },
            Command::Run | Command::RunFile => runnable(),
            Command::RunStatement(line) => runnable().and_then(|()| {
                let file = active_file(editor).unwrap_or_default();
                self.gutters.get(&file).and_then(|g| g.at(*line)).map(|_| ()).ok_or("No statement starts on this line")
            }),
            Command::Stop if self.run.is_some() || self.exporting.is_some() || self.comparing.is_some() || shown.is_some_and(|s| s.fetching)
                || shown.and_then(|s| s.diff.as_ref()).is_some_and(|d| d.working.is_some()) || self.draining().next().is_some() || self.applying.is_some() || self.importing.is_some() || shown.is_some_and(|s| s.fetch_all) => Ok(()),
            Command::Stop => Err("Nothing is running"),
            Command::StopAgentQuery | Command::AllowFolder | Command::AgentRows | Command::ShowAnswer | Command::AboutAnswer | Command::AgentConnections | Command::ToggleAgentConnection | Command::AskAgent | Command::DropAbout => self.agent_ready(command, editor),
            Command::FetchMore => match shown {
                Some(s) if s.fetching => Err("The next page is on its way"),
                Some(s) if s.rows.more && (s.answer.is_some() || self.result_link(editor).is_some()) => Ok(()),
                Some(s) if s.earlier && s.rows.cut => Err(statement::EARLIER),
                Some(s) if s.rows.cut => Err("The database stopped reading this result: run it again"),
                Some(s) if s.rows.truncated => Err("This result reached its bound of 200,000 rows or 64 MiB"),
                _ => Err("This result has no more rows"),
            },
            Command::ViewValue => shown.and_then(value).map(|_| ()).ok_or("No value is selected"),
            Command::ShowResult(i) => results.and_then(|r| r.statements.get(*i)).map(|_| ()).ok_or("No such result"),
            Command::Sort(column) => shown.filter(|s| *column < s.rows.columns().len()).map(|_| ()).ok_or("No such column"),
            Command::Filter(_) => shown.filter(|s| !s.rows.columns().is_empty()).map(|_| ()).ok_or("No result to filter"),
            Command::SelectValue { row, column } => shown.filter(|s| *row < s.order.len() && *column < s.rows.columns().len()).map(|_| ()).ok_or("No such value"),
            Command::MoveValue(_) | Command::ExtendSelection(_) | Command::SelectAllValues => shown.filter(|s| !s.order.is_empty() && !s.rows.columns().is_empty()).map(|_| ()).ok_or("No value to select"),
            Command::ExtendTo { row, column } => shown.filter(|s| *row < s.order.len() && *column < s.rows.columns().len()).map(|_| ()).ok_or("No such value"),
            Command::SelectRow(row) => shown.filter(|s| *row < s.order.len() && !s.rows.columns().is_empty()).map(|_| ()).ok_or("No such row"),
            Command::Copy | Command::CopyWithHeaders => shown.filter(|s| !s.order.is_empty() && !s.rows.columns().is_empty()).map(|_| ()).ok_or("No result rows to copy"),
            Command::Diff(step) => self.diff_ready(*step, editor),
            Command::ShowChart | Command::ChartResult | Command::ChooseChartKind | Command::ShowPivot if shown.is_some_and(|s| s.diff.is_some()) => Err("A comparison has no chart: show one of its results first"),
            Command::ShowChart | Command::ChartResult | Command::ChooseChartKind | Command::ShowPivot if shown.is_some_and(|s| s.plan.is_some()) => Err("A plan has no chart: show a result first"),
            Command::ShowChart | Command::ChartResult | Command::ChooseChartKind => {
                let s = shown.filter(|s| !s.order.is_empty() && !s.rows.columns().is_empty()).ok_or("No result rows to chart")?;
                if *command == Command::ShowChart && s.plot.is_some() { return Err("The chart is shown"); }
                if s.chart.is_some() { Ok(()) } else { chart::chartable(&s.rows) }
            }
            Command::ShowPivot => {
                let s = shown.filter(|s| !s.order.is_empty() && !s.rows.columns().is_empty()).ok_or("No result rows for a pivot table")?;
                if s.plot.as_ref().is_some_and(|p| p.kind == chart::Kind::Pivot) { Err("The pivot table is shown") } else { Ok(()) }
            }
            Command::FoldLine | Command::SortLines => {
                let s = shown.filter(|s| s.plot.as_ref().is_some_and(|p| p.kind == chart::Kind::Pivot)).ok_or("No pivot table is shown")?;
                let (plot, chart) = s.plot.as_ref().zip(s.chart.as_ref()).ok_or(CHART_HIDDEN)?;
                let set = s.pivot_mark(*command == Command::FoldLine).ok_or("Select a cell of the pivot table first")?;
                chart.setting_ready(&Command::Pivot(set), &s.rows, plot)
            }
            Command::ChooseColors | Command::ChooseInk(_) => {
                let (plot, chart) = shown.and_then(|s| Some((s.plot.as_ref()?, s.chart.as_ref()?))).ok_or(CHART_HIDDEN)?;
                if let Command::ChooseInk(i) = command && *i >= plot.parts().len() { return Err("There is no such series"); }
                if chart.colored() { Ok(()) } else { Err("A number alone has no colors") }
            }
            Command::ShowTable => shown.filter(|s| s.plot.is_some()).map(|_| ()).ok_or("The table is shown"),
            Command::ChartKind(_) | Command::ChartX(_) | Command::ChartSeries(_) | Command::ChartY(_) | Command::ChartValue(_) | Command::ChartBy(_)
            | Command::ChartSort(_) | Command::ChartTop(_) | Command::ChartStack(_) | Command::ChartColors(_) | Command::ChartInk { .. } | Command::Pivot(_) => {
                let (s, plot, chart) = shown.and_then(|s| Some((s, s.plot.as_ref()?, s.chart.as_ref()?))).ok_or(CHART_HIDDEN)?;
                chart.setting_ready(command, &s.rows, plot)
            }
            Command::ExportResult if self.exporting.is_some() => Err(EXPORTING),
            Command::ExportResult => shown.filter(|s| !s.rows.columns().is_empty()).map(|_| ()).ok_or("No result to export"),
            Command::MenuCycle(_) => Err("Nothing to change here"),
            Command::ExportPath(_) => Err("No export is open"),
            Command::CompareSchemas if self.connections.is_empty() => Err(NO_CONNECTIONS),
            Command::CompareSchemas if self.comparing.is_some() => Err(COMPARING),
            Command::CompareSchemas => Ok(()),
            Command::ComparePath(_) => Err(NO_COMPARE),
            Command::SwitchArea if self.area != Area::Editor => Ok(()),
            Command::SwitchArea => shown.map(|_| ()).ok_or("This file has no result yet"),
            Command::EditFilter => shown.filter(|s| !s.rows.columns().is_empty()).map(|_| ()).ok_or("No result to filter"),
            Command::EndFilter => self.filtering(editor).map(|_| ()).ok_or("No filter is being typed"),
            Command::PreviousResult => results.filter(|r| r.shown > 0 && shown.is_some()).map(|_| ()).ok_or("This is the first result"),
            Command::NextResult => results.filter(|r| r.shown + 1 < r.statements.len()).map(|_| ()).ok_or("This is the last result"),
            Command::History if self.active_link(editor).is_none() => Err("Open a file with a connection first"),
            Command::History => editor.state().active().and_then(|t| editor.state().view(t.id())).and_then(|v| v.edit_disabled()).map_or(Ok(()), Err),
            Command::Dismiss => Err("No dialog is open"),
            Command::MenuMove(_) | Command::MenuRun | Command::MenuPick(_) | Command::MenuSelect(_) => Err("No list is open"),
            Command::FocusPanel | Command::TogglePanel | Command::PanelWidth(_) | Command::PaneShare(_) | Command::ChartBarWidth(_) | Command::MaximizeResults => Ok(()),
            Command::TallerPane => self.layout.step(true).map(|_| ()),
            Command::ShorterPane => self.layout.step(false).map(|_| ()),
            Command::ResetPane => if self.layout.share.is_some() || self.layout.maximized() { Ok(()) } else { Err("The results pane has its default height") },
            Command::ToggleChartBar => shown.filter(|s| s.plot.is_some()).map(|_| ()).ok_or("No chart is shown"),
            Command::FilterPanel => Ok(()),
            Command::ClearPanelFilter => self.panel.filter().map(|_| ()).ok_or("The Database panel has no filter"),
            Command::PanelKey(..) | Command::PanelSelect(_) | Command::PanelToggle(_) | Command::PanelActivate(_)
                | Command::PanelMenu(_) | Command::PanelEdit(_) if !self.panel.shown => Err(PANEL_HIDDEN),
            Command::PanelKey(..) => Ok(()),
            Command::PanelSelect(i) => self.panel.rows().get(*i).map(|_| ()).ok_or(NO_ROW),
            Command::PanelMenu(i) => match self.panel.rows().get(*i) {
                None => Err(NO_ROW),
                Some(r) if r.connection.is_empty() && !matches!(r.item, panel::Item::Dashboards | panel::Item::Dashboard(_)) => Err("This row belongs to no connection"),
                Some(_) => Ok(()),
            },
            Command::PanelEdit(i) => match self.panel.rows().get(*i) {
                None => Err(NO_ROW),
                Some(r) if !r.is_connection() => Err("Only a connection's row edits it"),
                Some(_) if self.config.connections.is_none() => Err("Lenz SQL has no settings folder for connections.toml"),
                Some(r) => self.change_ready(Some(&r.connection)),
            },
            Command::PanelToggle(i) => match self.panel.rows().get(*i) {
                None => Err(NO_ROW),
                Some(r) if r.expanded.is_none() => Err("This row holds no others"),
                Some(_) => Ok(()),
            },
            Command::PanelActivate(i) => match self.panel.rows().get(*i) {
                None => Err(NO_ROW),
                Some(r) if r.expanded.is_some() => Ok(()),
                Some(r) => match r.item {
                    panel::Item::Console(_) | panel::Item::Chart(_) | panel::Item::Dashboard(_) | panel::Item::Problem => Ok(()),
                    panel::Item::AddConnection => self.ready(&Command::AddConnection, editor),
                    panel::Item::Column(_) => Err("A column has nothing to open"),
                    _ => Err("Nothing to open here"),
                },
            },
            Command::RefreshSchema | Command::NewConsole => match self.target(editor) {
                None => Err("Select a connection in the Database panel first"),
                Some(c) if command == &Command::RefreshSchema && self.links.iter().any(|l| l.connection.id == c.id && l.tx == Tx::Aborted) => Err(ABORTED),
                Some(_) => Ok(()),
            },
            Command::Connect => match self.target(editor) {
                None => Err("Select a connection in the Database panel first"),
                Some(c) => match self.links.iter().find(|l| l.connection.id == c.id) {
                    Some(l) if l.catalog.is_none() => Err("Still connecting"),
                    Some(_) => Err("The connection is open already"),
                    None => Ok(()),
                },
            },
            Command::Disconnect => self.closable(editor),
            Command::ConnectionProblem => match self.target(editor) {
                Some(c) if self.failed.contains_key(&c.id) => Ok(()),
                _ => Err("The connection has no problem to show"),
            },
            Command::ChooseSchemas => match self.target(editor) {
                None => Err("Select a connection in the Database panel first"),
                Some(c) if c.kind.file() => Err("Only a server's connection has schemas to choose"),
                Some(c) => match self.schemas_of(&c.id) {
                    None => Err("Expand its Schema first, to read it"),
                    Some(schemas) if schemas.is_empty() => Err("It has no schemas with tables or views"),
                    Some(_) => Ok(()),
                },
            },
            Command::LocateConsole => match active_file(editor) {
                Some(f) if consoles::folder_of(&self.consoles, &f).is_some() => Ok(()),
                _ => Err("The active file is not a console"),
            },
            Command::AllowWrites => self.switchable(editor, true),
            Command::ReadOnly => self.switchable(editor, false),
            Command::Commit => self.endable(editor, true),
            Command::Rollback => self.endable(editor, false),
            Command::WritesText(_) | Command::ConfirmWrites => Err(NO_QUESTION),
            Command::Edit(edit) => self.edit_ready(edit, editor),
            Command::ValueMode | Command::CopyValue | Command::EditValue => Err("No value is open"),
            Command::ShowPage(_) => Err("No pages are open"),
            Command::CancelSession | Command::TerminateSession => Err("Sessions is not open"),
            Command::GridMenu { row, column } => shown.filter(|s| *row < s.order.len() && *column < s.rows.columns().len()).map(|_| ()).ok_or("No such value"),
            Command::CloseResult(i) => match results {
                None => Err("This file has no results"),
                Some(r) if *i >= r.statements.len() => Err("No such result"),
                Some(_) if self.run.as_ref().is_some_and(|run| Some(&run.file) == active_file(editor).as_ref()) => Err(RUNNING),
                Some(_) if self.applying.is_some() => Err(work::APPLYING),
                Some(_) => Ok(()),
            },
            Command::MarkChart(None) => shown.filter(|s| s.mark.is_some() && s.plot.is_some()).map(|_| ()).ok_or(NO_MARK),
            Command::MarkChart(Some(m)) => shown.and_then(|s| s.plot.as_ref()).ok_or(CHART_HIDDEN)?.mark_name(m).map(|_| ()).ok_or("Nothing to mark there"),
            Command::MoveMark { to, extend } => {
                let (s, plot) = shown.and_then(|s| Some((s, s.plot.as_ref()?))).ok_or(CHART_HIDDEN)?;
                plot.step(s.mark.as_ref().map(|m| m.0), *to, *extend).map(|_| ()).ok_or("Nothing to mark on this chart")
            }
            Command::SaveChart => {
                let s = shown.filter(|s| s.plot.is_some()).ok_or(CHART_HIDDEN)?;
                if s.plot.as_ref().is_some_and(|p| p.problem.is_some()) { return Err("This chart draws nothing yet"); }
                active_file(editor).and_then(|f| self.connection_of(&f)).map(|_| ()).ok_or("This file has no connection")
            }
            Command::Dash(d) => self.dash_ready(d, editor),
            Command::Diagram(d) => self.diagram_ready(d),
            Command::DeleteChart => {
                let Some(panel::Item::Chart(file)) = self.panel.selected_row().map(|r| &r.item) else { return Err("Select a saved chart in the Database panel first") };
                if !cfg!(target_os = "linux") { return Err("This platform has no trash Lenz SQL can use"); }
                if editor.state().tabs().iter().any(|t| t.is_file() && t.source() == file.as_path()) { Err("Close its tab first") } else { Ok(()) }
            }
            Command::ShowTheseRows => shown.filter(|s| s.plot.is_some()).ok_or(CHART_HIDDEN)?.mark.as_ref().map(|_| ()).ok_or(NO_MARK),
            Command::KeepResult => match shown {
                None => Err("This file has no result yet"),
                Some(s) if s.kept => Ok(()),
                Some(s) if s.rows.columns().is_empty() || s.state != State::Done => Err("Only a result with rows is kept"),
                Some(s) => {
                    if self.kept_bytes() + s.rows.held() > statement::MAX_KEPT { Err("Kept results may take 256 MiB: close one first") } else { Ok(()) }
                }
            },
            Command::CollapseAll => if self.panel.shown { Ok(()) } else { Err(PANEL_HIDDEN) },
            Command::InsertRow | Command::DuplicateRow | Command::PreviewChanges | Command::FilterColumn | Command::FilterByValue
                | Command::ClearColumnFilters | Command::Sessions | Command::CompareData | Command::SchemaDiagram => self.work_ready(command, editor),
            Command::DeleteSnippet => Err("Snippets is not open"),
            Command::PromptFocus(_) => Err("No form is open"),
            Command::OpenTable | Command::ObjectDetails | Command::GenerateSql(_) | Command::FollowReference | Command::EditCell | Command::CommitCell
                | Command::CancelCell | Command::SetNull | Command::DeleteRows | Command::RevertEdits | Command::ApplyEdits | Command::DiscardEdits
                | Command::CountRows | Command::FetchAll | Command::CopyAs | Command::FormatSql | Command::SaveSnippet
                | Command::Snippets | Command::FindObject | Command::ImportCsv | Command::ImportCsvTable => self.work_ready(command, editor),
            Command::ExplainPlan => self.explain_ready(Mode::Explain, editor),
            Command::RunExplain => self.explain_ready(Mode::Measure, editor),
            Command::Plan(what) => self.plan_ready(*what, editor),
        }
    }

    /// Run `command`, or say why it cannot run (also left as the notice); an unavailable command changes nothing else.
    pub fn run(&mut self, command: Command, editor: &mut dyn Editor) -> Result<Effect, &'static str> {
        if let Err(why) = self.availability(&command, editor.session()) {
            self.notice = Some(why.to_owned());
            self.tell(editor);
            return Err(why);
        }
        self.notice = None;
        // A field's whole new text puts its caret at the end.
        if matches!(command, Command::FormText(_) | Command::ExportPath(_) | Command::ComparePath(_) | Command::WritesText(_) | Command::Filter(_)) {
            self.field_cursor = None;
        }
        let effect = self.apply(command, editor);
        self.sync(editor);
        // Another field, or none, takes the keys now: its caret starts at its end.
        if let Some((field, _)) = self.field_cursor && self.text_target(editor.session()).ok().map(|t| t.0) != Some(field) { self.field_cursor = None; }
        Ok(effect)
    }

    fn apply(&mut self, command: Command, editor: &mut dyn Editor) -> Effect {
        match command {
            Command::ShowCommands => self.dialog = Some(Dialog::Commands { selected: 0, filter: String::new() }),
            // From the Database panel, Edit and Delete act on the selected row's connection.
            Command::EditConnection | Command::DeleteConnection if self.area == Area::Panel
                && let Some(selected) = self.panel.selected_row().and_then(|r| self.connections.iter().position(|c| c.id == r.connection)) => {
                let to = if command == Command::EditConnection { Choose::Edit } else { Choose::Delete };
                self.dialog = Some(Dialog::Connections { selected, to });
                return self.apply(Command::MenuRun, editor);
            }
            Command::ChooseConnection | Command::EditConnection | Command::DeleteConnection => {
                let file = active_file(editor.session()).unwrap_or_default();
                let selected = self.connection_of(&file).and_then(|c| self.connections.iter().position(|x| x.id == c.id)).unwrap_or(0);
                let to = match command { Command::EditConnection => Choose::Edit, Command::DeleteConnection => Choose::Delete, _ => Choose::File(file) };
                self.dialog = Some(Dialog::Connections { selected, to });
            }
            Command::AddConnection => self.dialog = Some(Dialog::Form(Form::add().with_agents(self.ai))),
            Command::StopAgentQuery | Command::AllowFolder | Command::AgentRows | Command::ShowAnswer | Command::AboutAnswer | Command::AgentConnections | Command::ToggleAgentConnection | Command::DropAbout => self.agent_run(&command, editor.session()),
            Command::AskAgent => self.agent_ask_about(editor),
            Command::FormNext | Command::FormPrevious | Command::FormFocus(_) | Command::FormText(_) | Command::FormKind(_) => {
                let Some(Dialog::Form(form)) = &mut self.dialog else { return Effect::None };
                match command {
                    Command::FormNext => form.step(true),
                    Command::FormPrevious => form.step(false),
                    Command::FormFocus(stop) => form.focus = stop,
                    Command::FormText(text) => form.type_text(text),
                    Command::FormKind(kind) => form.set_kind(kind),
                    _ => {}
                }
            }
            Command::FormTest => self.test_form(),
            Command::ListDatabases => {
                if let Some(Dialog::Form(form)) = &mut self.dialog && !form.databases.is_empty() { form.open_databases(); }
                else { self.list_databases(); }
            }
            Command::DatabaseMove(to) => if let Some(Dialog::Form(form)) = &mut self.dialog && let Some(at) = &mut form.picking {
                let last = form.databases.len().saturating_sub(1);
                *at = match to { Move::Up => at.saturating_sub(1), Move::Down => (*at + 1).min(last), Move::First => 0, Move::Last => last };
            },
            Command::PickDatabase(i) => if let Some(Dialog::Form(form)) = &mut self.dialog { form.pick_database(i); },
            Command::FormSave => self.save_form(),
            Command::FormSubmit => match &self.dialog {
                Some(Dialog::Form(form)) if form.focus == Stop::Cancel => self.dialog = None,
                Some(Dialog::Form(form)) if form.focus == Stop::Test => self.test_form(),
                _ => self.save_form(),
            },
            Command::History => self.dialog = Some(Dialog::History { selected: 0, filter: String::new() }),
            Command::Reload => self.reload(),
            Command::About => self.dialog = Some(Dialog::About),
            Command::Quit => return Effect::Quit,
            // An open Database dropdown closes first, the form staying.
            Command::Dismiss if matches!(&self.dialog, Some(Dialog::Form(form)) if form.picking.is_some()) => {
                if let Some(Dialog::Form(form)) = &mut self.dialog { form.picking = None; }
            }
            Command::Dismiss => {
                if let Some(Dialog::AllowWrites { name, .. }) = self.dialog.take() { self.notice = Some(format!("{name} stays read-only")); }
            }
            Command::AllowWrites => {
                let Some(c) = self.target(editor.session()).cloned() else { return Effect::None };
                // A Production connection asks for its name first.
                if c.production { self.dialog = Some(Dialog::AllowWrites { id: c.id, name: c.name, typed: String::new() }); } else { self.reopen(&c, true); }
            }
            Command::WritesText(text) => if let Some(Dialog::AllowWrites { typed, .. }) = &mut self.dialog { *typed = text; },
            Command::ConfirmWrites => if let Some(Dialog::AllowWrites { id, name, typed }) = self.dialog.take() {
                match self.connections.iter().find(|c| c.id == id).cloned() {
                    Some(c) if typed == name => self.reopen(&c, true),
                    _ => self.notice = Some(format!("The name does not match: {name} stays read-only")),
                }
            },
            Command::ReadOnly => if let Some(c) = self.target(editor.session()).cloned() { self.reopen(&c, false); },
            Command::Commit | Command::Rollback => {
                let commit = command == Command::Commit;
                let Some(serial) = self.tx_link(editor.session()).map(|l| l.serial) else { return Effect::None };
                let Some(link) = self.links.iter_mut().find(|l| l.serial == serial) else { return Effect::None };
                link.ending = Some(commit);
                link.db.end(commit);
                let name = link.connection.name.clone();
                self.end_cursors(&name);
                self.notice = Some(format!("{} {name}…", if commit { "Committing" } else { "Rolling back" }));
            }
            Command::MenuMove(_) | Command::MenuSelect(_) => {
                let rows = match &self.dialog {
                    Some(Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_)) => self.choices(editor.session()).map_or(0, |c| c.1.len()),
                    Some(Dialog::Commands { .. }) => self.menu(editor.session()).len(),
                    Some(Dialog::GridMenu { .. }) => self.grid_menu().len(),

                    Some(Dialog::RowMenu { .. }) => self.row_commands().len(),
                    Some(Dialog::Pick(_)) => self.pick(editor.session()).map_or(0, |p| p.1.len()),
                    Some(Dialog::Prompt(p)) => p.fields.len() + 2,
                    Some(Dialog::Connections { .. }) => self.connections.len(),
                    Some(Dialog::Delete { .. }) => DELETE_CHOICES,
                    Some(Dialog::RunTargets { targets, .. }) => targets.len(),
                    Some(Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. }) => self.checklist(editor.session()).map_or(0, |(_, rows)| rows.len()),
                    Some(Dialog::History { .. }) => self.history(editor.session()).len(),
                    _ => 0,
                };
                if let Some(Dialog::Commands { selected, .. } | Dialog::RowMenu { selected } | Dialog::GridMenu { selected } | Dialog::Connections { selected, .. } | Dialog::History { selected, .. }
                    | Dialog::Delete { selected, .. } | Dialog::Chart { selected, .. } | Dialog::Export(Export { selected, .. }) | Dialog::Compare(Compare { selected, .. })
                    | Dialog::RunTargets { selected, .. } | Dialog::Schemas { selected, .. } | Dialog::AgentConnections { selected } | Dialog::MatchBy { selected, .. } | Dialog::Pick(Pick { selected, .. }) | Dialog::Prompt(Prompt { focus: selected, .. }))
                    = &mut self.dialog {
                    let last = rows.saturating_sub(1);
                    *selected = match command {
                        Command::MenuSelect(i) => i.min(last),
                        Command::MenuMove(Move::Up) => selected.saturating_sub(1),
                        Command::MenuMove(Move::Down) => (*selected + 1).min(last),
                        Command::MenuMove(Move::First) => 0,
                        _ => last,
                    };
                }
            }
            Command::MenuRun | Command::MenuPick(_) if matches!(self.dialog, Some(Dialog::Pick(_))) => {
                if let (Command::MenuPick(i), Some(Dialog::Pick(p))) = (&command, &mut self.dialog) { p.selected = *i; }
                self.choose_pick(editor);
            }
            Command::MenuRun | Command::MenuPick(_) if matches!(self.dialog, Some(Dialog::Prompt(_))) => {
                let Some(Dialog::Prompt(p)) = &mut self.dialog else { return Effect::None };
                if let Command::MenuPick(i) = command { p.focus = i; }
                match p.button() {
                    Some(false) => self.dialog = None,
                    // A click on a field focuses it; Enter in one, or the button, submits.
                    None if matches!(command, Command::MenuPick(_)) => {}
                    _ => self.submit_prompt(editor),
                }
            }
            Command::MenuRun | Command::MenuPick(_) if matches!(self.dialog, Some(Dialog::Schemas { .. })) => {
                if let (Command::MenuPick(i), Some(Dialog::Schemas { selected, .. })) = (&command, &mut self.dialog) { *selected = *i; }
                self.choose_schema();
            }
            Command::MenuRun | Command::MenuPick(_) if matches!(self.dialog, Some(Dialog::MatchBy { .. })) => {
                if let (Command::MenuPick(i), Some(Dialog::MatchBy { selected, .. })) = (&command, &mut self.dialog) { *selected = *i; }
                self.choose_match(editor.session());
            }
            Command::MenuRun | Command::MenuPick(_) if matches!(self.dialog, Some(Dialog::AgentConnections { .. })) => {
                if let (Command::MenuPick(i), Some(Dialog::AgentConnections { selected })) = (&command, &mut self.dialog) { *selected = *i; }
                let Some(Dialog::AgentConnections { selected }) = self.dialog else { return Effect::None };
                match self.connections.get(selected).map(|c| c.id.clone()) {
                    Some(id) => self.agent_reach_toggle(&id, editor.session()),
                    None => self.dialog = None,
                }
            }
            Command::MenuRun | Command::MenuPick(_) if matches!(self.dialog, Some(Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_))) => {
                if let (Command::MenuPick(i), Some(Dialog::Chart { selected, .. } | Dialog::Export(Export { selected, .. }) | Dialog::Compare(Compare { selected, .. })))
                    = (&command, &mut self.dialog) { *selected = *i; }
                self.choose(None, editor);
            }
            Command::MenuRun | Command::MenuPick(_) => {
                let pick = |selected: usize| match command { Command::MenuPick(i) => i, _ => selected };
                match self.dialog.take() {
                    Some(dialog @ Dialog::Commands { selected, .. }) => {
                        self.dialog = Some(dialog);
                        let chosen = self.menu(editor.session()).get(pick(selected)).map(|(c, _)| c.clone());
                        self.dialog = None;
                        if let Some(chosen) = chosen {
                            return self.run(chosen, editor).unwrap_or(Effect::None);
                        }
                    }
                    Some(Dialog::RowMenu { selected }) => {
                        if let Some(chosen) = self.row_commands().get(pick(selected)).cloned() {
                            return self.run(chosen, editor).unwrap_or(Effect::None);
                        }
                    }
                    Some(Dialog::GridMenu { selected }) => {
                        if let Some(chosen) = self.grid_menu().get(pick(selected)).cloned() {
                            return self.run(chosen, editor).unwrap_or(Effect::None);
                        }
                    }

                    Some(Dialog::Connections { selected, to }) => {
                        let Some(connection) = self.connections.get(pick(selected)).cloned() else { return Effect::None };
                        match to {
                            Choose::File(file) => self.pick_connection(file, &connection),
                            Choose::Edit => {
                                let path = self.config.connections.as_deref().and_then(|list| connections::written_path(list, &connection.id));
                                let path = path.unwrap_or_else(|| connection.path.to_string_lossy().into_owned());
                                self.dialog = Some(Dialog::Form(Form::edit(&connection, &path).with_agents(self.ai)));
                            }
                            Choose::Delete => self.dialog = Some(Dialog::Delete { selected: 0, id: connection.id, name: connection.name }),
                        }
                    }
                    Some(Dialog::RunTargets { selected, file, key, targets }) => {
                        let fresh = active_file(editor.session()).is_some_and(|f| f == file) && self.snapshot_key(editor.session()) == Some(key);
                        if let (true, Some(target)) = (fresh, targets.get(pick(selected))) { self.start(RunKind::Range(target.range.clone()), editor.session()); }
                        else { self.notice = Some(STALE_TARGETS.into()); }
                    }
                    Some(Dialog::Delete { selected, id, name }) => match pick(selected) {
                        0 => self.delete(&id, &name, false),
                        1 => self.delete(&id, &name, true),
                        _ => {}
                    },
                    Some(dialog @ Dialog::History { selected, .. }) => {
                        self.dialog = Some(dialog);
                        let sql = self.history(editor.session()).get(pick(selected)).map(|(e, _)| e.sql.clone());
                        self.dialog = None;
                        if let Some(sql) = sql { editor.dispatch(Code::InsertText { text: sql, kind: code_core::text::EditKind::Paste }); }
                    }
                    other => self.dialog = other,
                }
            }
            Command::Run | Command::RunFile => {
                // A completion list open while typing has nothing left to complete once the statement runs.
                editor.dispatch(Code::CloseCompletion);
                // A preview tab that ran is kept: the next file opened beside it, rather than in it, keeps its results.
                if let Some(tab) = editor.session().state().active().map(|t| t.id()) { editor.dispatch(Code::Pin(tab)); }
                let kind = match command { Command::RunFile => RunKind::File, _ if selection(editor.session()).is_some() => RunKind::Selection, _ => RunKind::Statement };
                self.start(kind, editor.session());
            }
            Command::RunStatement(line) => {
                editor.dispatch(Code::CloseCompletion);
                if let Some(tab) = editor.session().state().active().map(|t| t.id()) { editor.dispatch(Code::Pin(tab)); }
                let at = active_file(editor.session()).and_then(|f| self.gutters.get(&f)?.at(line)).map(|(start, _)| start);
                let Some(at) = at else { return Effect::None };
                self.start(RunKind::At(at), editor.session());
            }
            Command::Stop => self.stop(editor.session()),
            Command::FetchMore => {
                self.serial += 1;
                let serial = self.serial;
                let link = self.result_link(editor.session()).map(|l| l.serial);
                if let Some(s) = self.shown_mut(editor.session()) {
                    (s.fetching, s.fetch) = (true, serial);
                    let (id, fetch, session) = (s.id, s.fetch, s.answer.as_ref().map(|a| a.session));
                    if let Some(session) = session { self.agent_fetch(session, id, fetch); }
                    else if let Some(link) = link.and_then(|serial| self.links.iter().find(|l| l.serial == serial)) { link.db.fetch(id, fetch); }
                }
            }
            Command::ViewValue => self.open_viewer(editor.session()),
            Command::ShowResult(i) => self.show_result(editor.session(), |_| i),
            Command::PreviousResult => self.show_result(editor.session(), |r| r.shown.saturating_sub(1)),
            Command::NextResult => self.show_result(editor.session(), |r| r.shown + 1),
            Command::Sort(column) if self.sort_on_server(column, editor) => {}
            Command::Sort(column) => self.with_shown(editor.session(), |s| {
                s.view.sort = match s.view.sort {
                    Some((c, true)) if c == column => Some((column, false)),
                    Some((c, false)) if c == column => None,
                    _ => Some((column, true)),
                };
                // A sorted view puts other rows under the selection: it narrows to the cursor's value.
                s.anchor = None;
                s.reorder();
            }),
            Command::Edit(edit) => self.edit_field(edit, editor),
            Command::Filter(text) => match &mut self.dialog {
                Some(Dialog::History { selected, filter }) => { *filter = text; *selected = 0; }
                _ => self.with_shown(editor.session(), |s| { s.view.filter = text; s.anchor = None; s.reorder(); }),
            },
            Command::SelectValue { row, column } => {
                self.area = Area::Results;
                self.with_shown(editor.session(), |s| (s.cursor, s.anchor) = ((row, column), None));
                self.fetch_at_end(editor);
            }
            Command::ExtendTo { row, column } => {
                self.area = Area::Results;
                self.with_shown(editor.session(), |s| { s.anchor.get_or_insert(s.cursor); s.cursor = (row, column); });
                self.fetch_at_end(editor);
            }
            Command::MoveValue(to) | Command::ExtendSelection(to) => {
                let extend = matches!(command, Command::ExtendSelection(_));
                self.with_shown(editor.session(), |s| {
                    if extend { s.anchor.get_or_insert(s.cursor); } else { s.anchor = None; }
                    s.cursor = moved(s, to);
                });
                self.fetch_at_end(editor);
            }
            Command::SelectRow(row) => {
                self.area = Area::Results;
                self.with_shown(editor.session(), |s| (s.anchor, s.cursor) = (Some((row, 0)), (row, s.rows.columns().len() - 1)));
            }
            Command::SelectAllValues => self.with_shown(editor.session(), |s| (s.anchor, s.cursor) = (Some((0, 0)), (s.order.len() - 1, s.rows.columns().len() - 1))),
            Command::ShowChart | Command::ChartResult | Command::ChooseChartKind => {
                self.with_shown(editor.session(), |s| {
                    if s.chart.is_none() { s.chart = Some(s.first_chart()); }
                    // The chart a mark's rows were shown from is of all of them.
                    if s.view.only.take().is_some() { s.reorder(); }
                    s.replot();
                });
                if command == Command::ChartResult { self.dialog = Some(Dialog::Chart { selected: 0 }); }
                if command == Command::ChooseChartKind { self.choose_chart_kind(false, editor.session()); }
            }
            Command::ChartKind(_) | Command::ChartX(_) | Command::ChartSeries(_) | Command::ChartY(_) | Command::ChartValue(_) | Command::ChartBy(_)
            | Command::ChartSort(_) | Command::ChartTop(_) | Command::ChartStack(_) | Command::ChartColors(_) | Command::ChartInk { .. }
            | Command::ShowPivot | Command::Pivot(_) | Command::FoldLine | Command::SortLines => {
                self.with_shown(editor.session(), |s| s.set_chart(&command));
                self.rewrite_chart(editor);
            }
            Command::ChooseColors => self.choose_colors(colors::Painted::Shown, editor.session()),
            Command::ChooseInk(part) => self.choose_ink(part, editor.session()),
            Command::ShowTable => self.with_shown(editor.session(), |s| s.plot = None),
            Command::ExportResult => {
                let file = active_file(editor.session()).unwrap_or_default();
                let n = self.results(editor.session()).map_or(1, |r| r.shown + 1);
                let stem = file.file_stem().map_or_else(|| "result".into(), |s| s.to_string_lossy().into_owned());
                let path = self.config.exports.as_ref().map(|d| d.join(format!("{stem}-{n}.csv")).to_string_lossy().into_owned()).unwrap_or_default();
                let pivot = self.results(editor.session()).and_then(Results::shown).is_some_and(Statement::pivoted);
                self.dialog = Some(Dialog::Export(Export { selected: 3, path, format: export::Format::Csv, rows: if pivot { Taken::Pivot } else { Taken::Fetched }, replace: false }));
            }
            Command::ExportPath(text) => if let Some(Dialog::Export(e)) = &mut self.dialog { (e.path, e.replace) = (text, false); },
            Command::CompareSchemas => {
                // The active console's connection on the left, the next one on the right; Enter compares them.
                let left = active_file(editor.session()).and_then(|f| self.connection_of(&f)).and_then(|c| self.connections.iter().position(|o| o.id == c.id)).unwrap_or(0);
                let right = if self.connections.len() > 1 { (left + 1) % self.connections.len() } else { self.connections.len() };
                self.dialog = Some(Dialog::Compare(Compare { selected: 3, left, right, folder: String::new() }));
            }
            Command::ComparePath(text) => if let Some(Dialog::Compare(c)) = &mut self.dialog { c.folder = text; },
            Command::MenuCycle(forward) if matches!(self.dialog, Some(Dialog::Prompt(_))) => self.cycle_prompt(forward),
            Command::MenuCycle(forward) => self.choose(Some(forward), editor),
            Command::Copy | Command::CopyWithHeaders => {
                let headers = matches!(command, Command::CopyWithHeaders);
                if let Some(s) = self.results(editor.session()).and_then(Results::shown) {
                    let (rows, columns) = s.selection();
                    let n = rows.len() * columns.len();
                    let copied = s.pivot().map(|t| (t.copied(s.mark.as_ref().map(|m| &m.0)), s.mark.as_ref().map_or_else(|| "Copied the pivot table".to_owned(), |m| format!("Copied {}", m.1))));
                    let pivot = copied.as_ref().map(|c| c.1.clone());
                    self.clipboard = Some(copied.map_or_else(|| s.copy_text(headers), |c| c.0));
                    self.notice = pivot.or(Some(if n == 1 { "Copied 1 value".to_owned() } else { format!("Copied {} × {} values", rows.len(), columns.len()) }));
                }
            }
            Command::SwitchArea => {
                self.area = if self.area == Area::Editor { Area::Results } else { Area::Editor };
                self.filtering = false;
            }
            Command::FocusPanel if self.area == Area::Panel => { self.panel.set_shown(false); self.area = Area::Editor; }
            Command::FocusPanel => {
                if !self.panel.shown { self.panel.set_shown(true); }
                if self.panel.selected().is_none() { self.panel.select(0); }
                (self.area, self.filtering) = (Area::Panel, false);
            }
            Command::TogglePanel => {
                self.panel.set_shown(!self.panel.shown);
                if !self.panel.shown && self.area == Area::Panel { self.area = Area::Editor; }
            }
            Command::PanelKey(key, page) => {
                self.area = Area::Panel;
                let at = self.panel.selected().unwrap_or(0);
                // Enter on a match ends the filter there: the row shown in the whole tree, then opened as there.
                if key == lenz_content::tree::Key::Enter && self.panel.filter().is_some_and(|f| !f.is_empty()) { return self.reveal_match(at, editor); }
                match lenz_content::tree::action(self.panel.rows().iter(), at, key, page) {
                    lenz_content::tree::Action::Select(i) | lenz_content::tree::Action::Parent(i) => self.panel.select(i),
                    lenz_content::tree::Action::Toggle(i) => self.panel_toggle(i),
                    lenz_content::tree::Action::Open(i) => return self.run(Command::PanelActivate(i), editor).unwrap_or(Effect::None),
                    lenz_content::tree::Action::Nothing => {}
                }
            }
            Command::PanelSelect(i) => { self.area = Area::Panel; self.panel.select(i); }
            Command::PanelToggle(i) => { self.area = Area::Panel; self.panel.select(i); self.panel_toggle(i); }
            Command::PanelActivate(i) => {
                self.area = Area::Panel;
                self.panel.select(i);
                let Some(row) = self.panel.rows().get(i).cloned() else { return Effect::None };
                match row.item {
                    _ if row.expanded.is_some() => self.panel_toggle(i),
                    panel::Item::Console(path) => {
                        editor.dispatch(Code::Open(path));
                        self.area = Area::Editor;
                    }
                    panel::Item::Chart(path) => self.open_chart(&row.connection, path, editor),
                    panel::Item::Dashboard(path) => self.dash_open(path, None, editor),
                    panel::Item::AddConnection => return self.apply(Command::AddConnection, editor),
                    panel::Item::Problem => return self.apply(Command::ConnectionProblem, editor),
                    _ => {}
                }
            }
            Command::FilterPanel => {
                if !self.panel.shown { self.panel.set_shown(true); }
                (self.area, self.filtering) = (Area::Panel, false);
                match self.panel.filter() {
                    Some(text) => self.field_cursor = Some((TextField::PanelFilter, Cursor { anchor: Some(0), caret: Some(text.len()) })),
                    None => {
                        self.panel.open_filter();
                        self.panel.read_consoles(&self.consoles);
                    }
                }
                self.panel_dirty = true;
            }
            Command::ClearPanelFilter => {
                self.panel.close_filter(true);
                self.panel.read_consoles(&self.consoles);
                self.panel_dirty = true;
            }
            Command::PanelWidth(width) => self.panel.set_width(width),
            Command::PaneShare(share) => self.layout.set_share(share),
            Command::TallerPane | Command::ShorterPane => {
                if let Ok(share) = self.layout.step(command == Command::TallerPane) { self.layout.set_share(share); }
            }
            Command::ResetPane => self.layout.reset(),
            Command::ChartBarWidth(cells) => self.layout.set_bar(cells),
            Command::ToggleChartBar => self.layout.bar_shown = !self.layout.bar_shown,
            Command::MaximizeResults => self.layout.toggle_maximized(),
            Command::PanelMenu(i) => {
                self.area = Area::Panel;
                self.panel.select(i);
                self.dialog = Some(Dialog::RowMenu { selected: 0 });
            }
            Command::PanelEdit(i) => {
                self.area = Area::Panel;
                self.panel.select(i);
                return self.apply(Command::EditConnection, editor);
            }
            Command::RefreshSchema => {
                let Some(c) = self.target(editor.session()).cloned() else { return Effect::None };
                self.panel.read_consoles(&self.consoles);
                self.panel_dirty = true;
                self.serial += 1;
                let request = self.serial;
                match self.links.iter_mut().find(|l| l.connection.id == c.id) {
                    Some(link) => { link.schema = request; link.db.catalog(request); }
                    None => { self.failed.remove(&c.id); self.open(&c.id); }
                }
                self.notice = Some(format!("Refreshing {}…", c.name));
            }
            Command::Connect => {
                let Some(c) = self.target(editor.session()).cloned() else { return Effect::None };
                self.failed.remove(&c.id);
                self.open(&c.id);
                if self.links.iter().any(|l| l.connection.id == c.id) { self.notice = Some(format!("Connecting to {}…", c.name)); }
                self.panel_dirty = true;
            }
            Command::Disconnect => {
                let Some(c) = self.target(editor.session()).cloned() else { return Effect::None };
                self.links.retain(|l| l.connection.id != c.id);
                self.end_cursors(&c.name);
                self.disconnected.insert(c.id);
                self.notice = Some(format!("Disconnected {}", c.name));
                self.panel_dirty = true;
            }
            Command::ConnectionProblem => {
                let Some((c, why)) = self.target(editor.session()).and_then(|c| Some((c, self.failed.get(&c.id)?))) else { return Effect::None };
                self.dialog = Some(Dialog::Value { title: format!("{} is not connected", c.name), text: why.clone(), cell: None });
            }
            Command::ChooseSchemas => {
                let Some(c) = self.target(editor.session()).cloned() else { return Effect::None };
                self.dialog = Some(Dialog::Schemas { selected: 0, connection: c.id });
            }
            Command::NewConsole => {
                let Some(c) = self.target(editor.session()).cloned() else { return Effect::None };
                let name = panel::new_console_name(&self.consoles.join(&c.id));
                editor.dispatch(Code::CreateEntry { kind: code_core::create::Kind::File, dir: c.id.as_str().into(), name: name.clone() });
                self.panel.select_id(format!("{}/consoles/{name}", c.id), &[c.id.clone(), format!("{}/consoles", c.id)]);
                self.panel.read_consoles(&self.consoles);
                self.panel_dirty = true;
                self.area = Area::Editor;
            }
            Command::LocateConsole => {
                let Some(file) = active_file(editor.session()) else { return Effect::None };
                let (Some(id), Some(name)) = (consoles::folder_of(&self.consoles, &file), file.file_name().and_then(|n| n.to_str())) else { return Effect::None };
                let folder = if file.parent().is_some_and(|p| p.ends_with(Path::new(&id).join(saved::CHARTS))) { saved::CHARTS } else { "consoles" };
                self.panel.select_id(format!("{id}/{folder}/{name}"), &[id.clone(), format!("{id}/{folder}")]);
                if !self.panel.shown { self.panel.set_shown(true); }
                self.panel.read_consoles(&self.consoles);
                self.panel_dirty = true;
                self.area = Area::Panel;
            }
            Command::EditFilter => (self.area, self.filtering) = (Area::Results, true),
            Command::EndFilter => self.filtering = false,
            Command::GridMenu { row, column } => {
                self.area = Area::Results;
                let inside = self.results(editor.session()).and_then(Results::shown).is_some_and(|s| s.selected(row, column));
                if !inside { self.with_shown(editor.session(), |s| (s.cursor, s.anchor) = ((row, column), None)); }
                self.dialog = Some(Dialog::GridMenu { selected: 0 });
            }
            Command::MarkChart(mark) => self.with_shown(editor.session(), |s| s.set_mark(mark)),
            Command::MoveMark { to, extend } => self.with_shown(editor.session(), |s| {
                let next = s.plot.as_ref().and_then(|p| p.step(s.mark.as_ref().map(|m| m.0), to, extend));
                if next.is_some() { s.set_mark(next); }
            }),
            Command::SaveChart => self.ask_chart_name(editor.session()),
            Command::DeleteChart => self.delete_chart(),
            Command::Dash(d) => self.dash_run(d, editor),
            Command::Diagram(d) => self.diagram_run(d, editor),
            Command::ShowTheseRows => self.with_shown(editor.session(), Statement::show_marked),
            Command::Diff(step) => self.diff_run(step, editor.session()),
            Command::KeepResult => {
                self.with_shown(editor.session(), |s| s.kept = !s.kept);
                let kept = self.results(editor.session()).and_then(Results::shown).is_some_and(|s| s.kept);
                self.notice = Some(if kept { "Kept: it stays when this file runs again" } else { "Not kept: the next run of this file replaces it" }.to_owned());
            }
            Command::CloseResult(i) => {
                let Some(file) = active_file(editor.session()) else { return Effect::None };
                let Some(r) = self.results.get_mut(&file) else { return Effect::None };
                let s = r.statements.remove(i);
                if r.statements.is_empty() { self.results.remove(&file); if self.area == Area::Results { self.area = Area::Editor; } }
                else if r.shown >= i && r.shown > 0 { r.shown -= 1; }
                if s.rows.more { self.close_cursor(s.id); }
            }
            Command::ShowPage(i) => if let Some(Dialog::Pages { page, .. }) = &mut self.dialog { *page = i; },
            Command::CollapseAll => { self.panel.collapse_all(); self.panel_dirty = true; }
            Command::CancelSession | Command::TerminateSession | Command::InsertRow | Command::DuplicateRow | Command::PreviewChanges
                | Command::FilterColumn | Command::FilterByValue | Command::ClearColumnFilters | Command::Sessions | Command::CompareData
                | Command::SchemaDiagram => self.work_apply(command, editor),
            Command::PromptFocus(i) => {
                let Some(Dialog::Prompt(p)) = &mut self.dialog else { return Effect::None };
                p.focus = i;
                match p.button() {
                    Some(true) => self.submit_prompt(editor),
                    Some(false) => self.dialog = None,
                    None => {}
                }
            }
            Command::ValueMode | Command::CopyValue | Command::EditValue | Command::DeleteSnippet | Command::OpenTable | Command::ObjectDetails
                | Command::GenerateSql(_) | Command::FollowReference | Command::EditCell | Command::CommitCell | Command::CancelCell | Command::SetNull
                | Command::DeleteRows | Command::RevertEdits | Command::ApplyEdits | Command::DiscardEdits | Command::CountRows | Command::FetchAll
                | Command::CopyAs | Command::FormatSql | Command::SaveSnippet | Command::Snippets | Command::FindObject
                | Command::ImportCsv | Command::ImportCsvTable => self.work_apply(command, editor),
            Command::ExplainPlan => self.explain_run(Mode::Explain, editor.session()),
            Command::RunExplain => self.explain_run(Mode::Measure, editor.session()),
            Command::Plan(what) => self.plan_run(what, editor),
        }
        Effect::None
    }

    /// Lenz Code's session changed (a key, a click, a file opened or closed, a reply): opens the active file's
    /// connection, asks for one for a new file outside the consoles folder, drops the results of files that closed,
    /// and tells Lenz Code the files' SQL context, the running statement and the status item, each on a change.
    pub fn sync(&mut self, editor: &mut dyn Editor) {
        let duckdb = editor.session().state().duckdb_executable();
        if self.duckdb.as_deref() != duckdb { self.duckdb = duckdb.map(Path::to_owned); }
        let open: HashSet<PathBuf> = editor.session().state().tabs().iter().filter(|t| t.is_file()).map(|t| t.source().to_path_buf()).collect();
        // Results stay until their file closes; a run in a file that closed ends.
        let closed: Vec<PathBuf> = self.results.keys().filter(|p| !open.contains(*p)).cloned().collect();
        for file in closed {
            if self.run.as_ref().is_some_and(|r| r.file == file) { self.abandon(); }
            if let Some(results) = self.results.remove(&file) { self.close(&results); }
        }
        if let Some(file) = active_file(editor.session()).filter(|f| is_sql(f)) {
            match self.connection_of(&file).map(|c| c.id.clone()) {
                Some(id) => if !self.disconnected.contains(&id) { self.open(&id); },
                None if consoles::folder_of(&self.consoles, &file).is_none() && !self.connections.is_empty() && self.dialog.is_none()
                    && !editor.modal() && self.asked.insert(file.clone()) => {
                    self.dialog = Some(Dialog::Connections { selected: 0, to: Choose::File(file) });
                }
                None => {}
            }
        }
        // The mark leaves a statement once its file was edited.
        if let Some((file, _, key)) = &self.mark {
            let state = editor.session().state();
            let now = state.tabs().iter().find(|t| t.source() == file.as_path()).and_then(|t| state.view(t.id())).map(|v| v.snapshot().key());
            if now.as_ref() != Some(key) { self.mark = None; }
        }
        if self.area == Area::Results && self.board(editor.session()).is_none() && self.results(editor.session()).and_then(Results::shown).is_none() { (self.area, self.filtering) = (Area::Editor, false); }
        if self.area == Area::Panel && !self.panel.shown { self.area = Area::Editor; }
        // A file opened or closed may be a new console (Save As, Lenz Code's New File).
        if open != self.panel_open {
            self.panel.read_consoles(&self.consoles);
            self.panel_open = open.clone();
            self.panel_dirty = true;
        }
        if self.panel_dirty { self.rebuild(); }
        self.run_pending(editor.session());
        self.deliver_insert(editor);
        self.tell_sql(editor, &open);
        // The question about unsaved files stands over all: no list or form of Lenz SQL's holds the keys before it.
        let asks = editor.session().close_prompt().is_some();
        if asks { self.dialog = None; }
        // Nor does the diagram, which covers Lenz Code's view with whatever it asks; it opens again as it was.
        if (asks || editor.modal()) && let Some(d) = &mut self.diagram { d.front = false; }
        self.click(editor);
        self.tell_search(editor);
        self.tell_runs(editor, &open);
        self.tell_plan(editor);
        // Production connections' open files: their tabs and the status item take the error colour.
        let mut warn: Vec<PathBuf> = open.iter().filter(|p| is_sql(p) && self.connection_of(p).is_some_and(|c| c.production)).cloned().collect();
        warn.sort();
        if warn != self.told.warn {
            editor.dispatch(Code::SetHostWarn(warn.clone()));
            self.told.warn = warn;
        }
        let terminal = editor.session().state().terminal().focused();
        if terminal && !self.terminal && self.dialog.is_none() { (self.area, self.filtering) = (Area::Editor, false); }
        self.terminal = terminal;
        self.agent_sync(editor);
        self.dash_sync(editor);
        self.tell(editor);
    }

    /// Search Everywhere, once each time it opens, gets the command menu's commands as they can run now, and the
    /// dashboards, whose folder is not the one that is open.
    fn tell_search(&mut self, editor: &mut dyn Editor) {
        let state = editor.session().state();
        let searching = state.navigation().is_some_and(|n| !n.scope.standalone());
        if searching && !self.told.searching {
            let menu = self.menu(editor.session());
            let actions = menu.iter().map(|(c, ready)| code_core::host::HostAction { label: c.label(), group: menu_group(c), shortcut: c.shortcut(self.config.terminal), disabled: ready.err() }).collect();
            self.told.search = menu.into_iter().map(|(c, _)| c).collect();
            editor.dispatch(Code::SetHostSearch(code_core::host::HostSearch { actions, files: self.dashboards() }));
        }
        self.told.searching = searching;
    }

    /// The command just chosen in Search Everywhere, for the adapter to run as its menu's.
    pub fn take_chosen(&mut self, editor: &Session) -> Option<Command> {
        let (n, i) = editor.state().host_action().filter(|(n, _)| *n != self.told.action)?;
        self.told.action = n;
        self.told.search.get(i).cloned()
    }

    /// A click on a gutter control: an outcome shows its result tab; ▶ runs its statement.
    fn click(&mut self, editor: &mut dyn Editor) {
        let Some((n, path, line)) = editor.session().state().host_run_click().map(|(n, p, l)| (n, p.to_owned(), l)) else { return };
        if n == self.told.click { return; }
        self.told.click = n;
        if active_file(editor.session()).as_deref() != Some(path.as_path()) { return; }
        let command = match self.gutters.get(&path).and_then(|g| g.at(line)) {
            Some((_, Some(i))) => Command::ShowResult(i),
            Some((_, None)) => Command::RunStatement(line),
            None => return,
        };
        let _ = self.run(command, editor);
    }

    /// Each open SQL file's gutter controls, placed again when its text changed and marked again when its results did.
    fn tell_runs(&mut self, editor: &mut dyn Editor, open: &HashSet<PathBuf>) {
        self.gutters.retain(|p, _| open.contains(p));
        let gone: Vec<PathBuf> = self.told.runs.iter().filter(|p| !open.contains(*p)).cloned().collect();
        for path in gone {
            self.told.runs.remove(&path);
            editor.dispatch(Code::SetHostRuns { path, runs: Vec::new() });
        }
        let state = editor.session().state();
        let mut changed = Vec::new();
        for tab in state.tabs().iter().filter(|t| t.is_file() && is_sql(t.source())) {
            let Some(view) = state.view(tab.id()) else { continue };
            let (path, snapshot) = (tab.source(), view.snapshot());
            let results = self.results.get(path);
            let kind = self.connection_of(path).map_or(connections::Kind::Sqlite, |c| c.kind);
            match self.gutters.get_mut(path) {
                Some(g) if g.key == snapshot.key() && g.kind == kind => {
                    if g.results == gutter::signature(results) { continue; }
                    g.mark(results);
                }
                _ => {
                    let Some(text) = snapshot.copy_range(0..snapshot.len_bytes()) else { continue };
                    self.gutters.insert(path.to_owned(), gutter::Gutter::new(snapshot.key(), kind, &text, results));
                }
            }
            changed.push(path.to_owned());
        }
        for path in changed {
            let runs = self.gutters[&path].runs.clone();
            if runs.is_empty() { self.told.runs.remove(&path); } else { self.told.runs.insert(path.clone()); }
            editor.dispatch(Code::SetHostRuns { path, runs });
        }
    }

    /// Each open file's dialect and catalog, once per change of its link or its schema.
    fn tell_sql(&mut self, editor: &mut dyn Editor, open: &HashSet<PathBuf>) {
        let gone: Vec<PathBuf> = self.told.sql.keys().filter(|p| !open.contains(*p)).cloned().collect();
        for path in gone {
            self.told.sql.remove(&path);
            editor.dispatch(Code::SetHostSql { path, dialect: None, catalog: None });
        }
        for path in open.iter().filter(|p| is_sql(p)) {
            let link = self.connection_of(path).and_then(|c| self.links.iter().find(|l| l.connection.id == c.id));
            let now = link.map(|l| (l.serial, l.catalog.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize)));
            if self.told.sql.get(path).copied() == now { continue; }
            let dialect = |kind: connections::Kind| match kind {
                connections::Kind::Sqlite => code_core::sql_dialect::Dialect::Sqlite,
                connections::Kind::Duckdb => code_core::sql_dialect::Dialect::DuckDb,
                connections::Kind::Postgresql | connections::Kind::Redshift => code_core::sql_dialect::Dialect::PostgreSql,
            };
            let (dialect, catalog) = link.map_or((None, None), |l| (Some(dialect(l.connection.kind)), l.catalog.clone()));
            match now { Some(now) => { self.told.sql.insert(path.clone(), now); } None => { self.told.sql.remove(path); } }
            editor.dispatch(Code::SetHostSql { path: path.clone(), dialect, catalog });
        }
    }

    /// The mark, the status item and a new notice, each once per change.
    fn tell(&mut self, editor: &mut dyn Editor) {
        let mark = self.mark.as_ref().map(|(f, r, _)| (f.clone(), r.clone())).or_else(|| self.lit(editor.session()));
        if mark != self.told.mark {
            let (path, range) = match (&mark, &self.told.mark) {
                (Some((f, r)), _) => (f.clone(), Some(r.clone())),
                (None, Some((f, _))) => (f.clone(), None),
                (None, None) => (PathBuf::new(), None),
            };
            editor.dispatch(Code::SetHostMark { path, range });
            self.told.mark = mark;
        }
        let status = self.status(editor.session());
        if status != self.told.status {
            editor.dispatch(Code::SetHostStatus(status.clone()));
            self.told.status = status;
        }
        if self.notice != self.told.notice {
            if let Some(notice) = &self.notice { editor.dispatch(Code::Notice(notice.clone())); }
            self.told.notice = self.notice.clone();
        }
    }

    fn reload(&mut self) {
        let lost = self.refresh();
        let notice = match (self.connections.len(), self.problems.first()) {
            (_, Some(problem)) => format!("Reloaded; connections: {problem}"),
            (0, None) => "Reloaded: no connections".to_owned(),
            (n, None) => format!("Reloaded: {n} connections"),
        };
        self.notice = Some(match lost.as_slice() {
            [] => notice,
            names => format!("{notice}; changed in the list, {} closed and rolled back its transaction", names.join(", ")),
        });
    }

    /// Reads the connection list again and makes the folders of new connections; the names of connections whose
    /// write transaction closed with them because they changed.
    fn refresh(&mut self) -> Vec<String> {
        let (connections, mut problems) = match connections::load(self.config.connections.as_deref()) {
            Ok(loaded) => loaded,
            // A list that does not read at all (a typo mid-edit) leaves the connections open as they are.
            Err(e) => { self.problems = vec![e]; return Vec::new(); }
        };
        problems.extend(consoles::ensure(&self.consoles, &connections));
        // What an agent may do is not the user's session's business.
        let stays = |l: &Link| connections.iter().any(|c| c.same_session(&l.connection));
        let lost = self.links.iter().filter(|l| l.tx != Tx::None && !stays(l)).map(|l| l.connection.name.clone()).collect();
        // A link whose connection changed or went away closes; a failed one may open now.
        let gone: Vec<String> = self.links.iter().filter(|l| !stays(l)).map(|l| l.connection.name.clone()).collect();
        self.links.retain(stays);
        for l in &mut self.links { if let Some(c) = connections.iter().find(|c| c.id == l.connection.id) { l.connection = c.clone(); } }
        self.link_closed(&gone);
        self.failed.clear();
        self.disconnected.retain(|id| connections.iter().any(|c| c.id == *id));
        (self.connections, self.problems) = (connections, problems);
        self.asked.clear();
        self.panel.read_consoles(&self.consoles);
        let schemas: Vec<String> = self.panel.schemas_shown().map(str::to_owned).collect();
        for id in schemas.iter().filter(|id| !self.disconnected.contains(*id)).collect::<Vec<_>>() { self.open(id); }
        self.panel_dirty = true;
        self.compare_lost();
        lost
    }

    /// `file` runs against `connection` from now on, also after a restart.
    fn pick_connection(&mut self, file: PathBuf, connection: &Connection) {
        if let Err(e) = self.files.set(file, connection.id.clone()) { self.notice = Some(format!("The choice is kept until Lenz SQL quits: {e}")); }
        self.open(&connection.id);
    }

    /// The folder relative paths of the connection list start in.
    fn list_folder(&self) -> PathBuf {
        self.config.connections.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default()
    }

    /// `secrets.toml`, beside the connection list.
    fn secrets(&self) -> PathBuf { self.list_folder().join("secrets.toml") }

    /// The DuckDB CLI to run, or how to get one.
    fn duckdb_cli(&self) -> Result<PathBuf, String> { duckdb::executable(self.duckdb.as_deref(), &self.config.editor) }

    /// Test in the connection form: opens its database read-only on a thread; the reply is [`Probe`]'s. An edited
    /// connection's stored password signs in when none is typed.
    fn test_form(&mut self) {
        let (folder, secrets, cli) = (self.list_folder(), self.secrets(), self.duckdb_cli());
        let Some(Dialog::Form(form)) = &mut self.dialog else { return };
        let server = match form.check_test(&folder) {
            Ok(server) => server,
            Err(e) => { self.notice = Some(e); return; }
        };
        self.serial += 1;
        form.test = Probe::Testing(self.serial);
        match server {
            None if form.kind == connections::Kind::Duckdb => duckdb::test(cli, &form.file(&folder), self.serial, self.outbox.clone()),
            None => sqlite::test(&form.file(&folder), self.serial, self.outbox.clone()),
            Some(server) => {
                let password = match (form.password(), &form.editing, form.stored()) {
                    (Some(typed), _, _) => postgres::Password::Given(Some(typed)),
                    (None, Some(id), Some(stored)) if stored == server.secret => postgres::Password::Stored(id.clone(), secrets),
                    (None, _, _) => postgres::Password::Given(None),
                };
                postgres::test(server, password, form.kind == connections::Kind::Redshift, self.serial, self.outbox.clone());
            }
        }
    }

    /// List Databases in the connection form: signs in as Test does (to the default database while Database is empty)
    /// and opens the dropdown with what the server lists.
    fn list_databases(&mut self) {
        let (folder, secrets) = (self.list_folder(), self.secrets());
        let Some(Dialog::Form(form)) = &mut self.dialog else { return };
        let server = match form.check_list(&folder) {
            Ok(server) => server,
            Err(e) => { self.notice = Some(e); return; }
        };
        self.serial += 1;
        form.test = Probe::Testing(self.serial);
        form.list_after_test = true;
        let password = match (form.password(), &form.editing, form.stored()) {
            (Some(typed), _, _) => postgres::Password::Given(Some(typed)),
            (None, Some(id), Some(stored)) if stored == server.secret => postgres::Password::Stored(id.clone(), secrets),
            (None, _, _) => postgres::Password::Given(None),
        };
        postgres::test(server, password, form.kind == connections::Kind::Redshift, self.serial, self.outbox.clone());
    }

    /// Save in the connection form: the list keeps its comments and other entries; a refused field keeps the form
    /// open with its reason, and the file its bytes.
    fn save_form(&mut self) {
        let (Some(list), folder) = (self.config.connections.clone(), self.list_folder()) else { return };
        let Some(Dialog::Form(form)) = &mut self.dialog else { return };
        form.refused = None;
        let written = match form.check(&self.connections, &folder) {
            Ok(written) => written,
            Err(e) => { self.notice = Some(e); return; }
        };
        // The password first: a list entry never points at a password that was not stored.
        let id = form.editing.clone().unwrap_or_else(|| folder_name_of(&written));
        let secrets = folder.join("secrets.toml");
        let (password, stored) = (form.password(), form.stored());
        let kept = written.server.as_ref().map(|s| s.secret);
        if let (Some(source), Some(password)) = (kept, &password) && let Err(e) = secrets::write(source, &id, &secrets, password) {
            form.refused = Some(e.clone());
            self.notice = Some(e);
            return;
        }
        let saved = match &form.editing {
            Some(id) => connections::edit(&list, id, &written),
            None => connections::add(&list, &written),
        };
        let verb = if form.editing.is_some() { "Saved" } else { "Added" };
        if let Err(e) = saved {
            form.refused = Some(e.clone());
            self.notice = Some(e);
            return;
        }
        // A password moved to another source, or a connection that no longer has one, leaves none behind.
        let mut notice = format!("{verb} {}", written.name);
        if let Some(old) = stored && Some(old) != kept && let Err(e) = secrets::remove(old, &id, &secrets) { notice = format!("{notice}; its old password stays: {e}"); }
        self.dialog = None;
        self.refresh();
        self.notice = Some(notice);
    }

    /// The schemas of connection `id`'s catalog, once read.
    fn schemas_of(&self, id: &str) -> Option<Vec<String>> {
        self.links.iter().find(|l| l.connection.id == id)?.catalog.as_deref().map(panel::schemas)
    }

    /// The open checklist's title and rows, each with whether it is checked, then Done (`None`): Choose Schemas' "All
    /// schemas" (checked when none is hidden) and a row per schema, or Agent Connections' connections.
    pub fn checklist(&self, editor: &Session) -> Option<(String, Vec<Choice>)> {
        if let Some(Dialog::AgentConnections { .. }) = &self.dialog {
            let mut rows: Vec<Choice> = self.connections.iter().map(|c| (self.agent_reach_row(c, editor), Some(self.agent_reaches(&c.id, editor)))).collect();
            rows.push(("Done".to_owned(), None));
            return Some(("Connections the Agent May Use".to_owned(), rows));
        }
        if let Some(Dialog::MatchBy { by, .. }) = &self.dialog { return self.match_rows(editor, by); }
        let Some(Dialog::Schemas { connection, .. }) = &self.dialog else { return None };
        let name = self.connections.iter().find(|c| &c.id == connection)?.name.clone();
        let schemas = self.schemas_of(connection).unwrap_or_default();
        let mut rows = vec![("All schemas".to_owned(), Some(schemas.iter().all(|s| !self.panel.is_hidden(connection, s))))];
        rows.extend(schemas.iter().map(|s| (s.clone(), Some(!self.panel.is_hidden(connection, s)))));
        rows.push(("Done".to_owned(), None));
        Some((format!("Schemas of {name}"), rows))
    }

    /// Choose Schemas' selected row chosen: a schema shown or hidden, all of them, or the dialog closed.
    fn choose_schema(&mut self) {
        let Some(Dialog::Schemas { selected, connection }) = self.dialog.clone() else { return };
        let schemas = self.schemas_of(&connection).unwrap_or_default();
        match selected {
            0 => {
                let all_shown = schemas.iter().all(|s| !self.panel.is_hidden(&connection, s));
                self.panel.set_all_hidden(&connection, &schemas, all_shown);
            }
            i if i <= schemas.len() => {
                let schema = &schemas[i - 1];
                let hidden = self.panel.is_hidden(&connection, schema);
                self.panel.set_hidden(&connection, schema, !hidden);
            }
            _ => self.dialog = None,
        }
        self.panel_dirty = true;
    }

    /// Whether connection `id` (or, with none, some connection) can be edited or deleted now, else why not.
    fn change_ready(&self, id: Option<&str>) -> Ready {
        if self.connections.is_empty() { return Err(NO_CONNECTIONS); }
        // Saving reopens a changed connection, which would end its run or drop a page on its way.
        if self.run.is_some() { return Err(RUNNING); }
        if self.exporting.is_some() { return Err(EXPORTING); }
        if self.comparing.is_some() { return Err(COMPARING); }
        if self.results.values().any(|r| r.statements.iter().any(|s| s.fetching)) { return Err("A page is on its way: wait for it or Stop it first"); }
        // Saving or deleting closes that connection, which would roll its transaction back; others stay open.
        let in_transaction = |id: &str| self.links.iter().any(|l| l.connection.id == id && l.tx != Tx::None);
        match id {
            Some(id) if in_transaction(id) => Err(ITS_TRANSACTION),
            Some(_) => Ok(()),
            None if self.connections.iter().all(|c| in_transaction(&c.id)) => Err(IN_TRANSACTION),
            None => Ok(()),
        }
    }

    /// The connection list's rows, each with whether it can be chosen now: Edit and Delete refuse a connection whose
    /// write transaction is open.
    pub fn connection_choices(&self) -> Vec<(String, Ready)> {
        let changing = matches!(self.dialog, Some(Dialog::Connections { to: Choose::Edit | Choose::Delete, .. }));
        self.connections.iter().map(|c| {
            let ready = if changing { self.change_ready(Some(&c.id)) } else { Ok(()) };
            (format!("{} — {}", c.name, c.path.display()), ready)
        }).collect()
    }

    /// The open row menu's connection name and its rows, each with whether it can run now.
    pub fn row_menu(&self, editor: &Session) -> Option<(String, Vec<(Command, Ready)>)> {
        if !matches!(self.dialog, Some(Dialog::RowMenu { .. })) { return None; }
        let row = self.panel.selected_row()?;
        let name = match &row.item {
            panel::Item::Relation(t) | panel::Item::View(t) => t.clone(),
            _ => self.connections.iter().find(|c| c.id == row.connection)?.name.clone(),
        };
        Some((name, self.row_commands().into_iter().map(|c| { let ready = self.ready(&c, editor); (c, ready) }).collect()))
    }

    /// The command menu's rows as filtered: every word typed must be in the command's label (case ignored), with
    /// whether each can run now. Unfiltered, [`MENU`] in its order, under [`menu_group`]'s headings.
    pub fn menu(&self, editor: &Session) -> Vec<(Command, Ready)> {
        let filter = match &self.dialog { Some(Dialog::Commands { filter, .. }) => filter.to_lowercase(), _ => String::new() };
        let words: Vec<&str> = filter.split_whitespace().collect();
        let (first, last) = MENU.split_at(MENU.iter().position(|c| *c == Command::About).unwrap_or(MENU.len()));
        let agents = if self.ai { AGENT_MENU } else { &[] };
        let page = if self.diagram().is_some() { diagram::MENU } else if self.board(editor).is_some() { dash::MENU } else { &[] };
        page.iter().chain(first).chain(agents).chain(last).filter(|c| { let label = c.label().to_lowercase(); words.iter().all(|w| label.contains(w)) })
            .map(|c| (c.clone(), self.ready(c, editor))).collect()
    }

    /// The selected panel row's menu: a table's or view's own commands first, then its connection's.
    pub fn grid_menu(&self) -> &'static [Command] { if self.ai { GRID_MENU } else { GRID_MENU.split_last().map_or(GRID_MENU, |(_, rest)| rest) } }

    pub fn row_commands(&self) -> Vec<Command> {
        use table::Generate as G;
        let agents: &[Command] = if self.ai { &[Command::AskAgent, Command::ToggleAgentConnection, Command::AgentRows] } else { &[] };
        let own: &[Command] = match self.panel.selected_row().map(|r| &r.item) {
            Some(panel::Item::Relation(_)) => &[Command::OpenTable, Command::ObjectDetails, Command::GenerateSql(G::Select), Command::GenerateSql(G::Insert),
                Command::GenerateSql(G::Update), Command::GenerateSql(G::Delete), Command::GenerateSql(G::Ddl), Command::ImportCsv],
            Some(panel::Item::View(_)) => &[Command::OpenTable, Command::ObjectDetails, Command::GenerateSql(G::Select), Command::GenerateSql(G::Ddl)],
            Some(panel::Item::Chart(_)) => &[Command::Dash(dash::Dash::AddTo), Command::DeleteChart],
            Some(panel::Item::Dashboard(_)) => return vec![Command::Dash(dash::Dash::Delete), Command::Dash(dash::Dash::New)],
            Some(panel::Item::Dashboards) => return vec![Command::Dash(dash::Dash::New)],
            _ => return PANEL_MENU.iter().chain(&[Command::ImportCsvTable]).chain(agents).cloned().collect(),
        };
        own.iter().chain(PANEL_MENU).chain(agents).cloned().collect()
    }

    /// Delete Connection's choices, each with why it cannot be chosen.
    pub fn delete_choices(&self, editor: &Session) -> [(&'static str, Result<(), &'static str>); DELETE_CHOICES] {
        let trash = match &self.dialog {
            _ if !cfg!(target_os = "linux") => Err("This platform has no trash Lenz SQL can use"),
            Some(Dialog::Delete { id, .. }) => {
                let folder = self.consoles.join(id);
                let open = editor.state().tabs().iter().any(|t| t.is_file() && t.source().starts_with(&folder));
                if open { Err("Close its consoles first") } else { Ok(()) }
            }
            _ => Err("No connection is being deleted"),
        };
        [("Delete it; keep its consoles folder", Ok(())), ("Delete it and move its consoles folder to the trash", trash), ("Cancel", Ok(()))]
    }

    /// Removes connection `id` from the list, then trashes its consoles folder when `trash`.
    fn delete(&mut self, id: &str, name: &str, trash: bool) {
        let Some(list) = self.config.connections.clone() else { return };
        if let Err(e) = connections::remove(&list, id) {
            self.notice = Some(e);
            return;
        }
        let folder = self.consoles.join(id);
        let secret = self.connections.iter().find(|c| c.id == id).and_then(|c| c.server.as_ref()).map(|s| s.secret);
        let kept = secret.and_then(|s| secrets::remove(s, id, &self.secrets()).err());
        self.refresh();
        let name = match kept { Some(e) => format!("{name} (its password stays: {e})"), None => name.to_owned() };
        self.notice = Some(match trash && folder.exists() {
            false => format!("Deleted {name}; its consoles stay in {}", folder.display()),
            true => match code_core::trash::trash(&folder, self.config.trash.as_deref()) {
                Ok(_) => format!("Deleted {name}; its consoles folder is in the trash"),
                Err(e) => format!("Deleted {name}; its consoles folder stays: {e}"),
            },
        });
    }

    /// Opens connection `id` read-only unless it is open or failed.
    fn open(&mut self, id: &str) { self.open_with(id, false); }

    /// Opens connection `id` unless it is open or failed, for writing when `writes`.
    fn open_with(&mut self, id: &str, writes: bool) {
        if self.links.iter().any(|l| l.connection.id == id) || self.failed.contains_key(id) { return; }
        let Some(connection) = self.connections.iter().find(|c| c.id == id).cloned() else { return };
        self.disconnected.remove(id);
        self.serial += 1;
        match db::Db::open(&connection, self.serial, &self.secrets(), self.duckdb_cli(), writes, self.outbox.clone()) {
            Ok(db) => {
                let history = history::History::open(self.config.history.as_deref(), &connection.name);
                self.links.push(Link { connection, serial: self.serial, db, catalog: None, history, schema: 0, writes, tx: Tx::None, ending: None, tables: HashMap::new() });
            }
            Err(e) => {
                self.notice = Some(format!("Cannot open {}: {e}", connection.name));
                self.failed.insert(connection.id, e);
                self.panel_dirty = true;
            }
        }
    }

    /// Closes connection `c` and opens it again, for writing when `writes`. Its results keep their rows; their
    /// cursors end.
    fn reopen(&mut self, c: &Connection, writes: bool) {
        // Dropped first: a DuckDB file is free again for the new process.
        self.links.retain(|l| l.connection.id != c.id);
        if writes { self.agent_leaves(&c.id); self.dash_leaves(&c.id); }
        self.end_cursors(&c.name);
        self.failed.remove(&c.id);
        self.open_with(&c.id, writes);
        self.compare_lost();
        self.panel_dirty = true;
        if self.links.iter().any(|l| l.connection.id == c.id) {
            self.notice = Some(if writes { format!("Opening {} for writing…", c.name) } else { format!("Opening {} read-only…", c.name) });
        }
    }

    /// After the links of connections `names` closed with work on them: their replies are dropped, so a run on one
    /// fails at its running statement and ends, and their results fetch no more.
    fn link_closed(&mut self, names: &[String]) {
        for name in names { self.end_cursors(name); }
        let Some(run) = self.run.as_mut().filter(|r| !self.links.iter().any(|l| l.serial == r.link)) else { return };
        run.failed = true;
        let sent = run.sent.take().map(|(id, _)| id);
        let file = run.file.clone();
        if let Some(s) = self.results.get_mut(&file).and_then(|r| r.statements.iter_mut().find(|s| Some(s.id) == sent)) {
            s.state = State::Failed("Its connection closed: it changed in the connection list".into());
        }
        self.finish();
    }

    /// The results run on connection `name` fetch no more: their cursors ended, the rows fetched stay.
    fn end_cursors(&mut self, name: &str) {
        for s in self.results.values_mut().filter(|r| r.connection == name).flat_map(|r| r.statements.iter_mut()).filter(|s| s.answer.is_none()) {
            s.end_rows();
            s.fetching = false;
        }
    }

    fn show_result(&mut self, editor: &Session, to: impl FnOnce(&Results) -> usize) {
        if let Some(r) = active_file(editor).and_then(|f| self.results.get_mut(&f)) { r.shown = to(r).min(r.statements.len().saturating_sub(1)); }
    }

    fn shown_mut(&mut self, editor: &Session) -> Option<&mut Statement> { self.results.get_mut(&active_file(editor)?)?.shown_mut() }

    /// The chart or export dialog's rows: each with why it cannot be chosen.
    pub fn choices(&self, editor: &Session) -> Option<Choices> {
        if let Some(Dialog::Compare(c)) = &self.dialog {
            let folder = c.right == self.connections.len();
            let name = |i: usize| self.connections.get(i).map_or(String::new(), |c| format!("{} ({})", c.name, c.kind.label()));
            let rows = vec![
                (format!("Left: ‹ {} ›", name(c.left)), Ok(())),
                (format!("Right: ‹ {} ›", if folder { "Folder of .sql files".to_owned() } else { name(c.right) }), Ok(())),
                (format!("Folder: {}", c.folder), if folder { Ok(()) } else { Err(RIGHT_CONNECTION) }),
                ("Compare".to_owned(), self.compare_ready(c)),
            ];
            return Some(("Compare Schemas".to_owned(), rows, c.selected));
        }
        let s = self.results(editor).and_then(Results::shown)?;
        let columns = s.rows.columns();
        match self.dialog.as_ref()? {
            Dialog::Chart { selected } => {
                let chart = s.chart.as_ref()?;
                let plot = s.plot.as_ref()?;
                let name = |i: usize| columns.get(i).map_or(String::new(), |c| c.name.clone());
                let mut rows: Vec<(String, Result<(), &'static str>)> = chart.settings(plot).into_iter().map(|setting| {
                    let p = chart.picker(setting, columns, plot);
                    (format!("{}: ‹ {} ›", p.label, p.shown), chart.setting_ready(&p.next, &s.rows, plot))
                }).collect();
                rows.extend((0..columns.len()).map(|i| (format!("[{}] Y: {}", if chart.ys.contains(&i) { "x" } else { " " }, name(i)), chart.y_ready(&s.rows, i))));
                rows.push(("Done".to_owned(), Ok(())));
                Some(("Chart".to_owned(), rows, *selected))
            }
            Dialog::Export(e) => {
                let target = export_target(&e.path, self.config.exports.as_deref()).map(|_| ());
                let whole = if self.result_link(editor).is_some_and(|l| l.writes) { Err(WRITABLE_EXPORT) }
                    else if s.diff.is_some() { Err(statement::COMPARED) } else if s.plan.is_some() { Err(statement::PLANNED) } else if export::plain_read(&s.sql) { Ok(()) } else { Err(NOT_PLAIN) };
                let go = target.and_then(|()| if e.rows != Taken::Whole { Ok(()) } else if self.run.is_some() { Err(RUNNING) }
                    else if let Some(why) = s.unlinked() { Err(why) }
                    else if self.result_link(editor).is_none() { Err("The result's connection is closed: run it again") }
                    else if self.result_link(editor).is_some_and(|l| l.catalog.is_none()) { Err("Still connecting") } else { whole });
                let file = Path::new(&e.path).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let rows = vec![
                    (format!("File: {}", e.path), target),
                    (format!("Format: ‹ {} ›", e.format.label()), Ok(())),
                    match e.rows {
                        Taken::Pivot => ("Rows: ‹ Pivot table ›".to_owned(), Ok(())),
                        Taken::PivotTotals => ("Rows: ‹ Pivot table with totals ›".to_owned(), Ok(())),
                        // The other choices of a pivot are there whether or not the statement runs again.
                        Taken::Fetched => (format!("Rows: ‹ Fetched rows ({}) ›", s.order.len()), if s.pivoted() { Ok(()) } else { whole }),
                        Taken::Whole => ("Rows: ‹ Whole result, run again ›".to_owned(), whole),
                    },
                    (if e.replace { format!("Replace {file}") } else { "Export".to_owned() }, go),
                ];
                Some(("Export Result".to_owned(), rows, e.selected))
            }
            _ => None,
        }
    }

    /// The chart or export dialog's selected row chosen (`None`) or its value changed (`Some(forward)`).
    fn choose(&mut self, cycle: Option<bool>, editor: &mut dyn Editor) {
        if let Some(Dialog::Compare(c)) = &mut self.dialog {
            let n = self.connections.len();
            let step = |at: usize, n: usize| if cycle == Some(false) { (at + n - 1) % n } else { (at + 1) % n };
            match c.selected {
                0 => c.left = step(c.left, n.max(1)),
                // The last choice past the connections: a folder of `.sql` files.
                1 => c.right = step(c.right, n + 1),
                _ if cycle.is_some() => {}
                2 => {}
                _ => self.compare(),
            }
            return;
        }
        let Some(dialog) = &mut self.dialog else { return };
        let Some(s) = active_file(editor.session()).and_then(|f| self.results.get_mut(&f)?.shown_mut()) else { return };
        let width = s.rows.columns().len();
        let step = |at: usize, n: usize| if cycle == Some(false) { (at + n - 1) % n } else { (at + 1) % n };
        match dialog {
            Dialog::Chart { selected } => {
                let (Some(chart), Some(plot)) = (&mut s.chart, &s.plot) else { return };
                let settings = chart.settings(plot);
                match settings.get(*selected) {
                    // Enter on the kind lists them all; the arrows still step through.
                    Some(chart::Setting::Kind) if cycle.is_none() => return self.choose_chart_kind(true, editor.session()),
                    Some(setting) => {
                        let p = chart.picker(*setting, s.rows.columns(), plot);
                        chart.set(if cycle == Some(false) { &p.back } else { &p.next });
                    }
                    None if cycle.is_some() => {}
                    None if *selected < settings.len() + width => chart.toggle_y(*selected - settings.len()),
                    None => {
                        self.dialog = None;
                        self.area = Area::Results;
                    }
                }
                s.replot();
            }
            Dialog::Export(e) => match e.selected {
                1 => {
                    e.format = export::Format::ALL[step(export::Format::ALL.iter().position(|f| *f == e.format).unwrap_or(0), export::Format::ALL.len())];
                    // A path ending in an export's extension takes the new one.
                    if let Some((stem, ext)) = e.path.rsplit_once('.') && export::Format::ALL.iter().any(|f| f.extension() == ext) {
                        e.path = format!("{stem}.{}", e.format.extension());
                        e.replace = false;
                    }
                }
                2 => {
                    let all: &[Taken] = if s.pivoted() { &[Taken::Pivot, Taken::PivotTotals, Taken::Fetched, Taken::Whole] } else { &[Taken::Fetched, Taken::Whole] };
                    e.rows = all[step(all.iter().position(|t| *t == e.rows).unwrap_or(0), all.len())];
                }
                _ if cycle.is_some() => {}
                _ => self.export(editor.session()),
            },
            _ => {}
        }
    }

    /// Whether the compare dialog's sides can be compared now, else why not.
    fn compare_ready(&self, c: &Compare) -> Result<(), &'static str> {
        if self.comparing.is_some() { return Err(COMPARING); }
        let folder = c.right == self.connections.len();
        if !folder && c.left == c.right { return Err("Pick two different sides"); }
        for i in [Some(c.left), (!folder).then_some(c.right)].into_iter().flatten() {
            let connection = self.connections.get(i).ok_or("No such connection")?;
            if self.failed.contains_key(&connection.id) { return Err("A side's connection could not be opened: fix it, then Connect"); }
            // A write transaction's uncommitted changes are not the schema others see; its locks stay out of the read.
            if self.links.iter().any(|l| l.connection.id == connection.id && l.tx != Tx::None) { return Err(COMPARE_IN_TRANSACTION); }
        }
        match folder {
            true if c.folder.trim().is_empty() => Err("Type the folder of .sql files to compare with"),
            true if !self.compare_folder(&c.folder).is_dir() => Err("No such folder"),
            _ => Ok(()),
        }
    }

    /// The compare dialog's folder: `~` is the home folder, a relative path is in the home folder.
    fn compare_folder(&self, text: &str) -> PathBuf {
        let text = text.trim();
        let home = self.config.exports.clone().unwrap_or_default();
        match text.strip_prefix("~/").or((text == "~").then_some("")) {
            Some(rest) => home.join(rest),
            None => home.join(text),
        }
    }

    /// Starts the compare dialog's compare: each connection side's schema is read on its own thread.
    fn compare(&mut self) {
        let Some(Dialog::Compare(c)) = self.dialog.clone() else { return };
        if self.compare_ready(&c).is_err() { return; }
        let folder = (c.right == self.connections.len()).then(|| self.compare_folder(&c.folder));
        let ids: Vec<String> = [Some(c.left), folder.is_none().then_some(c.right)].into_iter().flatten().map(|i| self.connections[i].id.clone()).collect();
        self.serial += 1;
        let request = self.serial;
        let mut sides = Vec::new();
        for id in &ids {
            self.open(id);
            let Some(link) = self.links.iter().find(|l| &l.connection.id == id) else { return };
            let queries = compare::queries(link.connection.kind);
            link.db.read(request, queries);
            sides.push((link.serial, link.connection.clone(), None));
        }
        let names: Vec<String> = sides.iter().map(|s: &(u64, Connection, _)| s.1.name.clone()).chain(folder.iter().map(|f| f.display().to_string())).collect();
        self.notice = Some(format!("Reading the schemas of {}…", names.join(" and ")));
        self.comparing = Some(Comparing { request, sides, folder });
        self.dialog = None;
    }

    /// A side's schema rows arrived: written to its folder, and once every side is in, Lenz Diff opened on them.
    fn compared(&mut self, serial: u64, request: u64, tables: Result<Vec<db::Table>, String>) {
        let Some(c) = self.comparing.as_mut().filter(|c| c.request == request) else { return };
        let Some(side) = c.sides.iter_mut().find(|s| s.0 == serial && s.2.is_none()) else { return };
        let name = side.1.name.clone();
        let written = tables.and_then(|tables| {
            let objects = compare::objects(side.1.kind, &tables);
            let folder = compare::side(&self.config.compare, &side.1.id);
            compare::write(&objects, &folder).map_err(|e| format!("cannot write {}: {e}", folder.display()))?;
            Ok((folder, objects.len()))
        });
        match written {
            Ok(done) => side.2 = Some(done),
            Err(e) => {
                self.comparing = None;
                self.notice = Some(format!("Compare Schemas: {name}: {e}"));
                return;
            }
        }
        if c.sides.iter().any(|s| s.2.is_none()) { return; }
        let Some(c) = self.comparing.take() else { return };
        let mut folders = c.sides.iter().filter_map(|s| s.2.clone().map(|(f, n)| (f, format!("{} ({n} objects)", s.1.name))));
        let Some(left) = folders.next() else { return };
        let Some(right) = folders.next().or(c.folder.map(|f| { let name = f.display().to_string(); (f, name) })) else { return };
        let exe = self.config.exe.clone().unwrap_or_default();
        match code_core::session::lenz_diff_beside(&exe, self.config.terminal, "Compare Schemas", "Lenz SQL") {
            Ok(program) => {
                let args = vec!["--no-index".to_owned(), left.0.to_string_lossy().into_owned(), right.0.to_string_lossy().into_owned()];
                self.launch = Some(lenz_content::open::Launch { program, args, cwd: None });
                self.notice = Some(format!("Comparing {} with {} in Lenz Diff", left.1, right.1));
            }
            Err(e) => {
                // The status bar cuts a long path short: the dialog shows where Lenz looked in full.
                self.dialog = Some(Dialog::Value { title: "Compare Schemas".into(), text: e.clone(), cell: None });
                self.notice = Some(e);
            }
        }
    }

    /// Lenz Diff on a finished schema compare, for the adapter to start: in its own window from the GUI, in this
    /// terminal from the terminal app.
    pub fn take_launch(&mut self) -> Option<lenz_content::open::Launch> { self.launch.take() }

    /// What became of a launch the adapter started, shown as the notice.
    pub fn report(&mut self, notice: String) { self.notice = Some(notice); }

    /// A compare waiting on a connection that closed ends: its reply would never come.
    fn compare_lost(&mut self) {
        let links = &self.links;
        if self.comparing.as_ref().is_some_and(|c| c.sides.iter().any(|s| s.2.is_none() && !links.iter().any(|l| l.serial == s.0))) {
            self.comparing = None;
            self.notice = Some("Compare Schemas stopped: a side's connection closed".into());
        }
    }

    /// Writes the shown result as the export dialog says: the fetched rows at once, the whole result on the
    /// connection's thread. An existing file is replaced only when Export is chosen a second time.
    fn export(&mut self, editor: &Session) {
        let Some(Dialog::Export(e)) = self.dialog.clone() else { return };
        let Ok(target) = export_target(&e.path, self.config.exports.as_deref()) else { return };
        if target.exists() && !e.replace {
            if let Some(Dialog::Export(e)) = &mut self.dialog { e.replace = true; }
            self.notice = Some(format!("{} exists: choose Replace to write over it", target.display()));
            return;
        }
        let Some(s) = self.results(editor).and_then(Results::shown) else { return };
        if e.rows == Taken::Whole {
            let Some(link) = self.result_link(editor) else { return };
            let (id, sql) = (self.serial + 1, s.sql.clone());
            link.db.export(id, sql, e.format, target.clone());
            self.exporting = Some((id, link.serial, target.clone()));
            self.serial = id;
            self.notice = Some(format!("Exporting the whole result to {}… (Stop ends it)", target.display()));
            self.dialog = None;
            return;
        }
        if matches!(e.rows, Taken::Pivot | Taken::PivotTotals) {
            let Some((names, rows)) = s.pivot_rows(e.rows == Taken::PivotTotals) else { return };
            match export::write(&target, e.format, &names, rows.iter().map(Vec::as_slice)) {
                Ok(n) => {
                    self.notice = Some(format!("Exported a pivot table of {n} {} to {}", if n == 1 { "line" } else { "lines" }, target.display()));
                    self.dialog = None;
                }
                Err(error) => self.notice = Some(format!("Cannot export: {error}")),
            }
            return;
        }
        if let Some((names, rows)) = self.diff_table(editor) {
            match export::write(&target, e.format, &names, rows.iter().map(Vec::as_slice)) {
                Ok(n) => {
                    self.notice = Some(format!("Exported a comparison of {n} {} to {}", rows_word(n), target.display()));
                    self.dialog = None;
                }
                Err(error) => self.notice = Some(format!("Cannot export: {error}")),
            }
            return;
        }
        let names: Vec<String> = s.rows.columns().iter().map(|c| c.name.clone()).collect();
        let rows = s.order.iter().filter_map(|&r| s.rows.rows().get(r)).map(Vec::as_slice);
        let only = if export::plain_read(&s.sql) { "" } else { " (only the fetched rows: the statement is not a plain read)" };
        match export::write(&target, e.format, &names, rows) {
            Ok(n) => {
                self.notice = Some(format!("Exported {n} {} to {}{only}", rows_word(n), target.display()));
                self.dialog = None;
            }
            Err(error) => self.notice = Some(format!("Cannot export: {error}")),
        }
    }

    /// Text a copy left for the adapter to put on the clipboard.
    pub fn take_clipboard(&mut self) -> Option<String> { self.clipboard.take() }

    /// The text field taking the keys, if any.
    pub fn text_field(&self, editor: &Session) -> Option<TextView<'_>> {
        let (field, text, keys) = self.text_target(editor).ok()?;
        let cursor = self.cursor_of(field);
        Some(if field == TextField::Form(Field::Password) {
            let shown = |at: Option<usize>| at.map(|at| text.get(..lenz_content::line_edit::clamp(text, at)).unwrap_or_default().chars().count() * DOT.len());
            TextView { field, shown: DOT.repeat(text.chars().count()).into(), cursor: Cursor { caret: shown(cursor.caret), anchor: shown(cursor.anchor) }, keys }
        } else {
            TextView { field, shown: text.into(), cursor, keys }
        })
    }

    /// The text field taking the keys, its text, and whether arrows move its caret; else why none does.
    fn text_target(&self, editor: &Session) -> Result<(TextField, &str, bool), &'static str> {
        match &self.dialog {
            Some(Dialog::Form(form)) => {
                let Stop::Field(field) = form.focus else { return Err("No field has the focus") };
                form.field_ready(field)?;
                if form.choices(field).is_some() { form.accepts(field, "")?; }
                Ok((TextField::Form(field), form.value(field), true))
            }
            Some(Dialog::Export(e)) => Ok((TextField::ExportPath, e.path.as_str(), e.selected == 0)),
            Some(Dialog::Compare(c)) if c.right == self.connections.len() => Ok((TextField::CompareFolder, c.folder.as_str(), c.selected == 2)),
            Some(Dialog::Compare(_)) => Err(RIGHT_CONNECTION),
            Some(Dialog::AllowWrites { typed, .. }) => Ok((TextField::WritesName, typed.as_str(), true)),
            Some(Dialog::History { filter, .. }) => Ok((TextField::HistoryFilter, filter.as_str(), true)),
            Some(Dialog::Pick(p)) if matches!(p.kind, PickKind::Objects | PickKind::Snippets | PickKind::ChartKind { .. } | PickKind::DashCharts | PickKind::Dashboards | PickKind::Colors(_) | PickKind::Ink { .. }) => Ok((TextField::PickFilter, p.filter.as_str(), true)),
            Some(Dialog::Commands { filter, .. }) => Ok((TextField::MenuFilter, filter.as_str(), true)),
            Some(Dialog::Prompt(p)) => match p.fields.get(p.focus) {
                Some(f) if f.choices.is_empty() => Ok((TextField::Prompt(p.focus), f.value.as_str(), true)),
                _ => Err("Nothing to type in here"),
            },
            Some(_) => Err("Nothing to type in here"),
            None if let Some(d) = self.diagram() => if d.finding { Ok((TextField::DiagramFind, d.find.as_str(), true)) } else { Err("Nothing to type in here") },
            None if self.area == Area::Panel && let Some(text) = self.panel.filter() => Ok((TextField::PanelFilter, text, true)),
            None => {
                let shown = self.results(editor).and_then(Results::shown);
                if let Some((s, (_, _, text))) = shown.and_then(|s| Some((s, s.edits.typing.as_ref()?))) { return Ok((TextField::Cell(s.id), text.as_str(), true)); }
                shown.filter(|_| self.filtering).map(|s| (TextField::ResultFilter(s.id), s.view.filter.as_str(), true)).ok_or("No filter is being typed")
            }
        }
    }

    fn cursor_of(&self, field: TextField) -> Cursor {
        self.field_cursor.filter(|(f, _)| *f == field).map_or_else(Cursor::default, |(_, c)| c)
    }

    fn edit_ready(&self, edit: &lenz_content::field_edit::Command, editor: &Session) -> Ready {
        use lenz_content::field_edit::Command as E;
        let (field, ..) = self.text_target(editor)?;
        match edit {
            E::Copy | E::Cut if field == TextField::Form(Field::Password) => Err(NO_PASSWORD_COPY),
            // Only the window reads the clipboard; a terminal pastes through its own keys.
            E::Paste => Err("Paste with the terminal's paste keys (often Ctrl+Shift+V)"),
            _ => Ok(()),
        }
    }

    /// Applies an edit to the text field taking the keys: its text's own setter runs only when the text changed.
    fn edit_field(&mut self, edit: lenz_content::field_edit::Command, editor: &mut dyn Editor) {
        use lenz_content::field_edit::Command as E;
        let Ok((field, text, _)) = self.text_target(editor.session()) else { return };
        let mut text = text.to_owned();
        // The password's dots are three bytes each: a position among them is a character of the text.
        let real = |at: usize| if field == TextField::Form(Field::Password) {
            text.char_indices().nth(at / DOT.len()).map_or(text.len(), |(i, _)| i)
        } else { at };
        let edit = match edit {
            // A paste of several lines joins them on one line.
            E::Insert(value) => E::Insert(value.replace(['\r', '\n'], "")),
            E::Select { anchor, caret } => E::Select { anchor: real(anchor), caret: real(caret) },
            E::Replace { range, text: value, selection } => E::Replace {
                range: real(range.start)..real(range.end), text: value.replace(['\r', '\n'], ""), selection: selection.map(|r| real(r.start)..real(r.end)),
            },
            edit => edit,
        };
        // A click in Export's path or Compare's folder selects its row, so the arrows move its caret.
        if matches!(edit, E::Select { .. }) {
            match &mut self.dialog {
                Some(Dialog::Export(e)) => e.selected = 0,
                Some(Dialog::Compare(c)) => c.selected = 2,
                _ => {}
            }
            if let (Some(Dialog::Prompt(p)), TextField::Prompt(i)) = (&mut self.dialog, field) { p.focus = i; }
        }
        let mut cursor = self.cursor_of(field);
        let outcome = cursor.execute(&mut text, edit);
        self.field_cursor = Some((field, cursor));
        if field != TextField::Form(Field::Password) && let Some(copy) = outcome.copy { self.clipboard = Some(copy); }
        if outcome.changed { self.set_text(field, text, editor); }
    }

    /// A text field's text is now `text`, with what that changes: the form forgets its field's error and Test, Export
    /// asks again before replacing, the lists narrow again.
    fn set_text(&mut self, field: TextField, text: String, editor: &mut dyn Editor) {
        match (field, &mut self.dialog) {
            (TextField::Form(_), Some(Dialog::Form(form))) => form.type_text(text),
            (TextField::ExportPath, Some(Dialog::Export(e))) => (e.path, e.replace) = (text, false),
            (TextField::CompareFolder, Some(Dialog::Compare(c))) => c.folder = text,
            (TextField::WritesName, Some(Dialog::AllowWrites { typed, .. })) => *typed = text,
            (TextField::HistoryFilter, Some(Dialog::History { selected, filter })) => (*filter, *selected) = (text, 0),
            (TextField::PanelFilter, None) => { self.panel.set_filter(text); self.panel_dirty = true; }
            (TextField::DiagramFind, None) => self.set_diagram_find(text),
            (TextField::ResultFilter(_), None) => self.with_shown(editor.session(), |s| { s.view.filter = text; s.anchor = None; s.reorder(); }),
            (TextField::Cell(_), None) => self.with_shown(editor.session(), |s| if let Some(t) = &mut s.edits.typing { t.2 = text; }),
            (TextField::PickFilter, Some(Dialog::Pick(p))) => (p.filter, p.selected) = (text, 0),
            (TextField::MenuFilter, Some(Dialog::Commands { selected, filter })) => (*filter, *selected) = (text, 0),
            (TextField::Prompt(i), Some(Dialog::Prompt(p))) => {
                if let Some(f) = p.fields.get_mut(i) { f.value = text; }
                self.refresh_prompt();
            }
            _ => {}
        }
    }

    fn with_shown(&mut self, editor: &Session, change: impl FnOnce(&mut Statement)) {
        if let Some(s) = self.shown_mut(editor) { change(s); }
    }

    /// Reaching the last fetched row asks for the next page, as scrolling there does.
    fn fetch_at_end(&mut self, editor: &mut dyn Editor) {
        let at_end = self.results(editor.session()).and_then(Results::shown).is_some_and(|s| s.cursor.0 + 1 >= s.order.len());
        if at_end && self.ready(&Command::FetchMore, editor.session()).is_ok() { self.apply(Command::FetchMore, editor); }
    }

    /// Ends the cursors of `results` still open.
    fn close(&self, results: &Results) {
        for s in results.statements.iter().filter(|s| s.rows.more) { self.close_cursor(s.id); }
    }

    fn close_cursor(&self, statement: u64) {
        for link in &self.links { link.db.close(statement); }
        self.agent_close(statement);
    }

    /// Starts a run of the active file: the statement at the caret, the selection, or every statement.
    fn start(&mut self, kind: RunKind, editor: &Session) {
        let now = (self.config.clock)();
        let state = editor.state();
        let Some((file, view)) = state.active().and_then(|t| Some((t.source().to_path_buf(), state.view(t.id())?))) else { return };
        let snapshot = view.snapshot();
        let Some(text) = snapshot.copy_range(0..snapshot.len_bytes()) else { return };
        let (offset, part) = match (&kind, selection(editor)) {
            (RunKind::Selection, Some(r)) => (r.start, text.get(r).unwrap_or_default()),
            _ => (0, text.as_str()),
        };
        let dialect = self.connection_of(&file).map_or(connections::Kind::Sqlite, |c| c.kind);
        let mut ranges = split::statements(part, dialect);
        match kind {
            RunKind::Statement => {
                let caret = state.selection().map_or(0, |s| s.head);
                ranges = at_caret(&ranges, caret).into_iter().collect();
                // Queries nested at the caret: the choice is the user's.
                if let Some(statement) = ranges.first() && self.connection_of(&file).is_some() {
                    let targets = targets::targets(&text, statement.clone(), caret, dialect);
                    if targets.len() > 1 {
                        self.dialog = Some(Dialog::RunTargets { selected: 0, file, key: snapshot.key(), targets });
                        return;
                    }
                }
            }
            RunKind::Range(range) => ranges = text.get(range.clone()).map(|_| range).into_iter().collect(),
            RunKind::At(start) => ranges = gutter::starting(&ranges, start).into_iter().collect(),
            RunKind::Selection | RunKind::File => {}
        }
        if ranges.is_empty() { self.notice = Some("No statement to run here".into()); return; }
        let saved = ranges.iter().map(|r| saved::above(&text, r.start + offset)).collect();
        let statements: Vec<_> = ranges.into_iter().map(|r| (r.start + offset..r.end + offset, part.get(r).unwrap_or_default().to_owned())).collect();
        let _ = now;
        self.launch(Waiting { file, key: snapshot.key(), statements, values: None, saved, mode: Mode::Run }, false);
    }

    /// Runs `waiting`'s statements: first asking for its bind parameters' values, then, on a Production connection
    /// allowing writes, whether to run statements that may write (unless `confirmed`).
    fn launch(&mut self, mut waiting: Waiting, confirmed: bool) {
        let Some(connection) = self.connection_of(&waiting.file).cloned() else { return };
        let Some(link) = self.links.iter().find(|l| l.connection.id == connection.id) else { return };
        if waiting.values.is_none() {
            let names: Vec<String> = waiting.statements.iter().flat_map(|(_, sql)| params::placeholders(sql, connection.kind)).map(|p| p.name).fold(Vec::new(), |mut v, n| {
                if !v.contains(&n) { v.push(n); }
                v
            });
            if !names.is_empty() {
                self.ask_parameters(waiting, names);
                return;
            }
        }
        let mut written = Vec::new();
        if let Some(values) = &waiting.values {
            let kind = connection.kind;
            written = waiting.statements.iter().map(|(_, sql)| Some(sql.clone())).collect();
            for (_, sql) in &mut waiting.statements {
                let found = params::placeholders(sql, kind);
                *sql = params::substitute(sql, &found, |name| values.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()));
            }
        }
        if !confirmed && waiting.mode != Mode::Explain && connection.production && link.writes && waiting.statements.iter().any(|(_, sql)| !export::plain_read(sql)) {
            let n = waiting.statements.len();
            let note = format!("{} is tagged Production and allows writes. {} may change its data.", connection.name,
                if n == 1 { "The statement".to_owned() } else { format!("Some of the {n} statements") });
            self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::ConfirmRun(waiting), title: format!("Run on {}?", connection.name), note,
                fields: Vec::new(), focus: 0, submit: "Run" }));
            return;
        }
        if waiting.mode != Mode::Run {
            let link = link.serial;
            return self.plan_open(waiting, written.into_iter().next().flatten(), link);
        }
        let now = (self.config.clock)();
        let (link, name, kind) = (link.serial, link.connection.name.clone(), connection.kind);
        let first = self.serial + 1;
        let sort = self.next_sort.take().filter(|(f, ..)| *f == waiting.file).map(|(_, c, asc)| (c, asc));
        let statements = waiting.statements.into_iter().enumerate().map(|(i, (range, sql))| {
            self.serial += 1;
            let mut s = Statement::new(self.serial, range, sql, now);
            s.source = table::source_of(&s.sql, kind);
            if i == 0 { s.view.sort = sort; }
            s.written = written.get_mut(i).and_then(Option::take).filter(|w| *w != s.sql);
            s.saved = waiting.saved.get_mut(i).and_then(Option::take).map(Box::new);
            s
        });
        let new: Vec<Statement> = statements.collect();
        let file = waiting.file;
        // Kept results stay before the new ones.
        let mut statements = Vec::new();
        if let Some(mut old) = self.results.remove(&file) {
            self.close(&old);
            old.statements.retain(|s| s.kept);
            old.statements.iter_mut().for_each(Statement::outlive);
            statements = old.statements;
        }
        let shown = statements.len();
        statements.extend(new);
        self.results.insert(file.clone(), Results { statements, shown, connection: name, total: None });
        self.begin(file, waiting.key, link, first);
    }

    /// Starts the run of the statements queued in `file`'s results, from statement `first` on.
    fn begin(&mut self, file: PathBuf, key: code_core::text::SnapshotKey, link: u64, first: u64) {
        self.mark = Some((file.clone(), 0..0, key));
        self.run = Some(Run { file, link, started: (self.config.clock)(), sent: None, first, stopping: false, failed: false, statements: 0, restarted: None });
        self.send_next();
    }

    /// Sends the run's next queued statement; at the end, finishes the run.
    fn send_next(&mut self) {
        let Some(run) = &self.run else { return };
        let (file, link, stop) = (run.file.clone(), run.link, run.stopping || run.failed);
        let now = (self.config.clock)();
        let link = self.links.iter().find(|l| l.serial == link);
        let next = self.results.get_mut(&file).and_then(|r| r.statements.iter_mut().find(|s| s.state == State::Queued));
        match (next, link) {
            (Some(s), Some(link)) if !stop && link.writes && let Some(why) = db::refused_in_writes(&s.sql) => {
                // Not sent: it fails as the database would, and the run stops there.
                s.state = State::Failed(why.to_owned());
                s.elapsed = Some(Duration::ZERO);
                if let Some(run) = &mut self.run { run.failed = true; run.statements += 1; }
                self.send_next();
            }
            (Some(s), Some(link)) if !stop => {
                s.state = State::Running;
                link.db.run(s.id, s.sent());
                let range = s.range.clone();
                if let Some(run) = &mut self.run { run.sent = Some((s.id, now)); run.statements += 1; }
                if let Some((_, r, _)) = &mut self.mark { *r = range; }
            }
            _ => self.finish(),
        }
    }

    fn finish(&mut self) {
        let Some(run) = self.run.take() else { return };
        let now = (self.config.clock)();
        if let Some(results) = self.results.get_mut(&run.file) {
            for s in results.statements.iter_mut().filter(|s| s.state == State::Queued) { s.state = State::Skipped; }
            results.total = Some(now.saturating_duration_since(run.started));
        }
        self.mark = None;
        let total = statement::seconds(now.saturating_duration_since(run.started));
        let n = run.statements;
        let notice = match (run.stopping, run.failed, n) {
            (true, _, _) => match run.restarted {
                Some(why) => format!("Stopped after {total}; {why}"),
                None => format!("Stopped after {total}"),
            },
            (false, true, _) => format!("Failed after {total}"),
            (false, false, 1) => format!("Ran 1 statement in {total} client time"),
            (false, false, n) => format!("Ran {n} statements in {total} client time"),
        };
        // A Stop or an error that aborted the write transaction: only Rollback goes on.
        let aborted = self.links.iter().any(|l| l.serial == run.link && l.tx == Tx::Aborted);
        self.notice = Some(if aborted { format!("{notice}; the transaction was aborted: Rollback") } else { notice });
        if !run.stopping && !run.failed { self.auto_commit(run.link); }
    }

    /// Ends the run at once (its file closed): the running statement is interrupted and the rest skipped.
    fn abandon(&mut self) {
        let Some(run) = &mut self.run else { return };
        run.stopping = true;
        if let Some(link) = self.links.iter().find(|l| l.serial == run.link) { link.db.stop(run.first..=self.serial); }
        self.finish();
    }

    /// DuckDB links that may be reading the rest of an open result before a Commit, Rollback, Refresh or compare:
    /// the CLI takes nothing else meanwhile, and a huge result takes long.
    fn draining(&self) -> impl Iterator<Item = &Link> {
        let comparing = self.comparing.as_ref();
        self.links.iter().filter(move |l| l.connection.kind == connections::Kind::Duckdb
            && (l.ending.is_some() || l.schema != 0 || comparing.is_some_and(|c| c.sides.iter().any(|s| s.0 == l.serial && s.2.is_none()))))
    }

    fn stop(&mut self, editor: &Session) {
        // That read ends instead; their session starts again, and what waited on it says so.
        let serial = self.serial;
        let mut stopped = false;
        for link in self.draining() { link.db.stop(0..=serial); stopped = true; }
        if self.comparing.take().is_some() {
            // Its replies are dropped by their number.
            self.notice = Some("Schema compare stopped".into());
            stopped = true;
        }
        if let Some(id) = self.results(editor).and_then(Results::shown).map(|s| s.id) && self.stop_diff(id) { return; }
        if let Some((id, link, _)) = &self.exporting {
            if let Some(link) = self.links.iter().find(|l| l.serial == *link) { link.db.stop(*id..=*id); }
            self.notice = Some("Stopping the export…".into());
            return;
        }
        if self.stop_work() { return; }
        let Some(run) = &mut self.run else {
            // Nothing else: the shown result's fetch.
            let answer = self.results(editor).and_then(Results::shown).filter(|s| !stopped && s.fetching).and_then(|s| Some((s.answer.as_ref()?.session, s.fetch)));
            if let Some((session, fetch)) = answer { self.agent_stop_fetch(session, fetch); }
            else if !stopped && let (Some(link), Some(s)) = (self.result_link(editor), self.results(editor).and_then(Results::shown).filter(|s| s.fetching)) { link.db.stop_fetch(s.fetch); }
            return;
        };
        run.stopping = true;
        if let Some(link) = self.links.iter().find(|l| l.serial == run.link) { link.db.stop(run.first..=self.serial); }
        if run.sent.is_none() { self.send_next(); }
    }

    /// Applies a reply from a database thread; a reply for a closed connection or a statement no longer shown is
    /// dropped.
    pub fn receive(&mut self, event: Event, editor: &mut dyn Editor) {
        self.apply_event(event);
        self.sync(editor);
    }

    fn apply_event(&mut self, event: Event) {
        let event = match event { Event::Compared { statement, request, made, elapsed } => return self.diff_made(statement, request, *made, elapsed), Event::Planned { statement, request, made, elapsed } => return self.planned(statement, request, *made, elapsed), other => other };
        let Some(event) = self.agent_event(event) else { return };
        let Some(event) = self.dash_event(event) else { return };
        let serial = match &event {
            Event::Opened { connection, .. } | Event::Page { connection, .. } | Event::Failed { connection, .. }
                | Event::Catalog { connection, .. } | Event::Transaction { connection, .. } => *connection,
            Event::Read { .. } => {
                let Event::Read { connection, request, tables } = event else { return };
                if self.reads.contains_key(&request) { self.read_done(connection, request, tables); } else { self.compared(connection, request, tables); }
                return;
            }
            Event::Exported { .. } => {
                let Event::Exported { export, outcome, .. } = event else { return };
                let outcome = match self.data_compare.as_ref().is_some_and(|d| d.sides.iter().any(|s| s.1 == export)) {
                    true => { self.data_compared(export, outcome); return; }
                    false => outcome,
                };
                // Also when its link closed meanwhile: the export ends either way.
                let Some((_, _, target)) = self.exporting.take_if(|e| e.0 == export) else { return };
                self.notice = Some(match outcome {
                    Ok(n) => format!("Exported {n} {} to {}", rows_word(n), target.display()),
                    // SQLite says interrupted; PostgreSQL gives its cancel code.
                    Err(e) => match restarted(&e) {
                        Some(why) => format!("Export stopped: no file written; {why}"),
                        None if e.contains("interrupt") || e.contains("57014") => "Export stopped: no file written".to_owned(),
                        None => format!("Export failed, no file written: {e}"),
                    },
                });
                return;
            }
            Event::Woke | Event::Due | Event::Compared { .. } | Event::Planned { .. } => return,
            Event::Tested { .. } => {
                let Event::Tested { test, outcome, databases } = event else { return };
                // A Test of a path since changed, or of a form since closed, is dropped.
                if let Some(Dialog::Form(form)) = &mut self.dialog && form.test == Probe::Testing(test) {
                    let listing = std::mem::take(&mut form.list_after_test);
                    if !databases.is_empty() { form.databases = databases; }
                    form.test = match outcome {
                        Ok(_) if listing && form.databases.is_empty() => Probe::Failed("The server listed no databases".into()),
                        Ok(_) if listing => { form.open_databases(); Probe::Idle }
                        Ok(text) => Probe::Passed(text),
                        Err(e) => Probe::Failed(e),
                    };
                }
                return;
            }
        };
        let Some(at) = self.links.iter().position(|l| l.serial == serial) else { return };
        // Apply's and an import's own statements.
        let event = match self.work_event(event) { Some(event) => event, None => return };
        let sent = self.run.as_ref().filter(|r| r.link == serial).and_then(|r| r.sent).map(|(id, _)| id);
        match event {
            Event::Catalog { request, catalog, .. } => {
                // A later Refresh's schema is on its way: this one is dropped.
                if self.links[at].schema != request { return; }
                self.links[at].schema = 0;
                let name = self.links[at].connection.name.clone();
                match catalog {
                    Ok(catalog) => { self.links[at].catalog = Some(catalog); self.notice = Some(format!("Refreshed {name}")); }
                    Err(e) => self.notice = Some(format!("Cannot refresh {name}: {e}")),
                }
                self.panel_dirty = true;
            }
            Event::Transaction { tx, done, .. } => {
                let link = &mut self.links[at];
                link.tx = tx;
                let name = link.connection.name.clone();
                match done {
                    Some(done) => {
                        let verb = if link.ending.take() == Some(true) { "Commit" } else { "Rollback" };
                        self.notice = Some(match done {
                            db::Done::Committed => format!("Committed {name}"),
                            db::Done::RolledBack => format!("Rolled back {name}"),
                            db::Done::Failed(e) if tx == Tx::None => format!("{verb} failed: {e}; the transaction was rolled back"),
                            db::Done::Failed(e) => format!("{verb} failed: {e}"),
                        });
                        self.end_cursors(&name);
                    }
                    None if tx == Tx::Aborted => self.notice = Some(format!("The transaction on {name} was aborted: Rollback")),
                    None => {}
                }
            }
            Event::Opened { catalog, .. } => match catalog {
                Ok(catalog) => {
                    self.links[at].catalog = Some(catalog);
                    let name = &self.links[at].connection.name;
                    self.notice = Some(if self.links[at].writes { format!("Connected to {name}: writes allowed, in a transaction until Commit or Rollback") }
                        else { format!("Connected to {name} (read-only)") });
                    self.panel_dirty = true;
                }
                Err(e) => {
                    let link = self.links.remove(at);
                    self.notice = Some(format!("Cannot open {}: {e}", link.connection.name));
                    self.failed.insert(link.connection.id, e);
                    self.panel_dirty = true;
                    self.compare_lost();
                }
            },
            Event::Page { statement, rows, elapsed, .. } if self.results.values().flat_map(|r| &r.statements).any(|s| s.id == statement && s.plan.is_some()) => {
                self.plan_page(statement, serial, rows, elapsed);
                if let Some(sql) = self.find(statement).map(|s| s.sent()) { self.remember(at, sql, elapsed, None, history::Outcome::Done, None); }
                if sent == Some(statement) { self.statement_ended(); }
            }
            Event::Page { statement, columns, rows, more, changes, elapsed, .. } => {
                // What still waits in its run has the session next.
                let last = self.run.as_ref().and_then(|r| self.results.get(&r.file)).is_none_or(|r| !r.statements.iter().any(|s| s.state == State::Queued));
                let Some(s) = self.find(statement) else { return };
                let first = columns.is_some();
                let keep = s.page(columns, rows, more, changes, elapsed);
                if first && s.saved.is_some() {
                    s.draw_saved();
                    // A chart of the first page alone would mislead.
                    s.fetch_all = s.plot.is_some() && more && last;
                }
                let (count, sql) = (s.changes.unwrap_or(s.rows.len() as u64), s.sql.clone());
                let all = s.fetch_all && keep;
                if !keep { s.fetch_all = false; }
                // A result past its bound, or one Stop already closed, ends its cursor.
                if more && !keep { self.links[at].db.close(statement); }
                if first { self.remember(at, sql, elapsed, Some(count), history::Outcome::Done, None); }
                // Its table, described once, makes it editable.
                if first { self.describe_result(at, statement); }
                if all { self.fetch_next(at, statement); }
                if sent == Some(statement) { self.statement_ended(); }
            }
            Event::Tested { .. } | Event::Exported { .. } | Event::Read { .. } | Event::Woke | Event::Due | Event::Compared { .. } | Event::Planned { .. } => {}
            Event::Failed { statement, error, elapsed, .. } => {
                let stopping = self.run.as_ref().is_some_and(|r| r.stopping);
                let running = sent == Some(statement);
                let Some(s) = self.find(statement) else { return };
                if !running {
                    let said = s.fetch_failed(&error);
                    self.notice = Some(said);
                    return;
                }
                if let Some(run) = &mut self.run && stopping { run.restarted = run.restarted.or(restarted(&error)); }
                let Some(s) = self.find(statement) else { return };
                s.state = if stopping { State::Stopped } else { State::Failed(error) };
                s.elapsed = Some(elapsed);
                if let Some(tab) = &mut s.plan { tab.working = None; }
                let sql = s.sent();
                // A run stops at its first failure.
                if let Some(run) = &mut self.run { run.failed |= !stopping; }
                self.remember(at, sql, elapsed, None, if stopping { history::Outcome::Stopped } else { history::Outcome::Failed }, None);
                self.statement_ended();
            }
        }
    }

    fn statement_ended(&mut self) {
        if let Some(run) = &mut self.run { run.sent = None; }
        self.send_next();
    }

    fn find(&mut self, statement: u64) -> Option<&mut Statement> {
        self.results.values_mut().flat_map(|r| r.statements.iter_mut()).find(|s| s.id == statement)
    }

    fn remember(&mut self, link: usize, sql: String, elapsed: Duration, rows: Option<u64>, outcome: history::Outcome, by: Option<&str>) {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let millis = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        if let Err(e) = self.links[link].history.add(history::Entry { at, sql, millis, rows, outcome, by: by.map(str::to_owned) }) {
            self.notice = Some(format!("History not saved: {e}"));
        }
    }
}

/// What a driver's error says its session restarted, to repeat in the notice.
fn restarted(error: &str) -> Option<&'static str> { [duckdb::RESTARTED, postgres::RESTARTED].into_iter().find(|r| error.contains(r)) }

fn rows_word(n: usize) -> &'static str { if n == 1 { "row" } else { "rows" } }

/// The export dialog's path as a file to write: `~/` is the home folder; it must be a full path in a folder that
/// exists, and not a folder itself.
pub fn export_target(path: &str, home: Option<&Path>) -> Result<PathBuf, &'static str> {
    let path = path.trim();
    if path.is_empty() { return Err("Give the file a name"); }
    let path = match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    };
    if !path.is_absolute() { return Err("Give a full path, or one starting with ~/"); }
    if path.is_dir() || path.as_os_str().to_string_lossy().ends_with(std::path::MAIN_SEPARATOR) { return Err("This is a folder: give a file name"); }
    if !path.parent().is_some_and(Path::is_dir) { return Err("No such folder"); }
    Ok(path)
}

/// The id the list gives a written connection: its consoles folder.
fn folder_name_of(written: &connections::Written) -> String {
    written.id.clone().unwrap_or_else(|| connections::folder_name(&written.name))
}

/// The active tab's file, as Lenz Code reports its path.
fn active_file(editor: &Session) -> Option<PathBuf> {
    editor.state().active().filter(|t| t.is_file()).map(|t| t.source().to_path_buf())
}

fn is_sql(path: &Path) -> bool { path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sql")) }

/// The active file's selection, when text is selected.
fn selection(editor: &Session) -> Option<Range<usize>> {
    editor.state().active()?;
    editor.state().selection().map(|s| s.range()).filter(|r| !r.is_empty())
}

/// Run Statement's choice no longer matches the file.
const STALE_TARGETS: &str = "The file changed since the choice was offered: run it again";

/// The statement the caret is in or right after; between statements, the one before it; before the first, the first.
pub fn at_caret(statements: &[Range<usize>], caret: usize) -> Option<Range<usize>> {
    statements.iter().rev().find(|r| r.start <= caret).or_else(|| statements.first()).cloned()
}

/// The selected value of `s` with a title naming its column and row.
fn value(s: &Statement) -> Option<(String, String)> {
    let (row, column) = s.cursor;
    let index = *s.order.get(row)?;
    let value = if s.diff.is_some() { s.shown_value(index, column)? } else { s.rows.rows().get(index)?.get(column)? };
    let name = s.rows.columns().get(column).map_or("", |c| c.name.as_str());
    Some((format!("{name} · row {}", index + 1), value.full()))
}

#[cfg(test)]
mod tests;
