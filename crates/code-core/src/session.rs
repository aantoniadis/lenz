//! The reader session: every semantic state change goes through [`Session::dispatch`], whether it comes from
//! the user ([`Command`]) or from background work ([`Completion`]). Adapters read [`Session::state`] and
//! [`Session::actions`]; nothing hands out mutable state.

#[path = "session/activity.rs"]
mod activity;
#[path = "session/terminal.rs"]
mod terminal_work;
#[path = "session/results_header.rs"]
mod results_header;
#[path = "session/saved_comparison.rs"]
mod saved_comparison;
pub use saved_comparison::{ComparisonKind, ComparisonSide, SavedComparison};
#[path = "session/markers.rs"]
mod markers_work;
pub use crate::breadcrumbs::{Breadcrumbs, Crumb, Sibling, SiblingTarget};
#[path = "session/save.rs"]
mod save_work;
#[path = "session/presentation.rs"]
mod presentation;
pub use presentation::PresentationSource;
#[path = "session/text_input.rs"]
mod text_input;
#[path = "session/structural.rs"]
mod structural;
#[path = "session/completion.rs"]
mod completion;
pub use completion::{CompletionTrigger, Suggestion, Suggestions};
#[path = "session/signature.rs"]
mod signature;
pub use signature::{Parameter, Signature, SignatureHelp};
#[path = "session/diagnostics.rs"]
mod diagnostics_work;
#[path = "session/format.rs"]
mod format_work;
#[path = "session/json.rs"]
mod json;
#[path = "session/xml_format.rs"]
mod xml_format;
pub use format_work::{FormatKind, ToolResult};
#[path = "session/server_command.rs"]
mod server_command;
#[path = "session/tools.rs"]
mod tools_work;
pub use tools_work::{ServerControl, ToolsCommand, ToolsPage};
#[path = "session/code_action.rs"]
mod code_action;
pub use code_action::{CodeAction, CodeActions};
#[path = "session/snippet.rs"]
mod snippet;
#[path = "session/auto_insert.rs"]
mod auto_insert;
pub use snippet::LiveSnippet;
#[path = "session/close.rs"]
mod close_work;
#[path = "session/external.rs"]
mod external_work;
#[path = "session/save_as.rs"]
mod save_as_work;
#[path = "session/archive_save.rs"]
pub(crate) mod archive_save_work;
#[path = "session/archive.rs"]
mod archive_work;
#[path = "session/scratch.rs"]
mod scratch_work;
#[path = "session/create.rs"]
mod create_work;
#[path = "session/hierarchy_marks.rs"]
mod hierarchy_marks;
pub use hierarchy_marks::TabMarks;
#[path = "session/test_runs.rs"]
mod test_runs;
mod test_view;
pub use test_runs::RunScope;
pub use test_view::{Detail, DetailLine, TestCommand, TestTab, detail_lines};
#[path = "session/held.rs"]
mod held;
#[path = "session/run_debug.rs"]
mod run_debug;
mod launches;
pub use launches::{On, RunWidget, Running};
pub mod debug_text;
mod run_dialog;
pub use run_debug::{DebugCommand, DebugListRow, DebugMark, DebugSession, SessionRow, DebugTool, ToolWindow, DebugTab, EvaluateWindow, PaneRow, VarSource};
pub use run_dialog::{Choice, DialogButton, DialogCommand, ENVIRONMENT, FieldId, FieldInput, FieldOption, FieldView, MemberRow, Picker, DEBUGGER, RUNNER, RunDialog, TreeRow, first_row, menu_rows};
pub(crate) use run_debug::DebugRow;
#[path = "session/relocate.rs"]
mod relocate_work;
#[path = "session/explorer.rs"]
mod explorer_work;
pub use explorer_work::{ClipboardTicket, PasteEntry, PathKind};
#[path = "session/explorer_search.rs"]
mod explorer_search;
pub use explorer_search::{ExplorerSearch, ExplorerSearchInput};
#[path = "session/explorer_history.rs"]
mod explorer_history;
#[path = "session/delete.rs"]
mod delete_work;
#[path = "session/trust.rs"]
mod trust_work;
pub use trust_work::{FocusMove, TrustChoice, TITLE as TRUST_TITLE};
#[path = "session/recovery.rs"]
mod recovery_work;
#[path = "session/reconcile.rs"]
mod reconcile_work;
#[path = "session/transition.rs"]
mod transition_work;
#[path = "session/markdown.rs"]
mod markdown_work;
#[path = "session/haml.rs"]
mod haml_work;
#[path = "session/dbt.rs"]
mod dbt_work;
pub use dbt_work::run::DbtCommand;
pub(crate) use dbt_work::run::{Act as DbtAct, Order as DbtOrder, named as dbt_named};
#[path = "session/sql.rs"]
mod sql_work;
#[path = "session/csv.rs"]
mod csv_work;
#[path = "session/vim.rs"]
mod vim;
#[cfg(feature = "ai")]
#[path = "session/agent.rs"]
mod agent_work;
#[cfg(all(feature = "ai", unix))]
#[path = "session/companion.rs"]
mod companion_work;
#[cfg(all(feature = "ai", unix, any(test, feature = "test-support")))]
pub use lenz_agent::companion::{Folders as ClaudeFolders, stand_in::Claude as StandInClaude};
#[cfg(feature = "ai")]
#[path = "session/canvas.rs"]
mod canvas_work;
#[cfg(feature = "ai")]
#[path = "session/canvas_files.rs"]
mod canvas_files;
#[cfg(feature = "ai")]
#[path = "session/walk.rs"]
mod walk_work;
#[cfg(feature = "ai")]
pub use canvas_work::{CanvasCommand, CanvasPane};
#[cfg(feature = "ai")]
pub use walk_work::{Walk, WalkCommand, WalkHead};
#[cfg(all(feature = "ai", any(test, feature = "test-support")))]
pub use canvas_work::canvas_demo;
pub use vim::VimMode;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use lenz_content::{
    highlight::{self, FoldKind, Folds, Language, Parsed},
    theme::{Palette, ThemeCommand, ThemeEntry, ThemeOverrides, ThemePaths, ThemeService, ThemeUpdate},
};

mod project_search;
#[path = "session/workspace_edit.rs"]
mod workspace_edit;
pub use workspace_edit::WorkspacePlan;
#[path = "session/project_syntax.rs"]
mod project_syntax;
mod navigation_query;

use crate::keymap::{self, Keymap, KeymapPreset};
use unicode_segmentation::UnicodeSegmentation;
use crate::preferences::{Indent, ProjectPreferences};
use crate::{
    cache::{INACTIVE_BYTES, InactiveCache, Stamp},
    decor::Decor,
    document::Document,
    jobs::{Jobs, Priority},
    project::{self, Finder, Project},
    index::{self, DeclIndex, FileIndex},
    search::{self, Results, ResultsKind, Scope},
    semantics::{
        self, ProviderView, Semantics,
        hierarchy::{self, Call, Direction, Hierarchy},
    },
    tabs::{History, Location, Tab, TabId},
    watch::{Change, Watcher},
};

/// Reads retried while a file changes under them before the reader gives up for now.
pub const READ_ATTEMPTS: u32 = 5;
/// Later rechecks of a file that kept changing during every read, at growing intervals.
pub const UNSTABLE_RETRIES: u32 = 8;

/// Background results waiting for the UI at most; producers block beyond this.
pub const COMPLETIONS: usize = 64;

/// Recent browsing roots kept, and recent files opened without one.
pub const RECENT_ROOTS: usize = 10;
/// Find queries the find history keeps (in memory, while the reader runs).
pub const FIND_HISTORY: usize = 50;
/// How often idle language servers are checked and their memory sampled.
pub const TICK: std::time::Duration = std::time::Duration::from_secs(5);
/// Why a command the host app hides does not run.
pub const HOST_HIDDEN: &str = "Not available in this app";
/// Whether this build has the AI features: Claude Code is found in Lenz's terminal, which does not run on Windows yet.
pub(crate) const AI: bool = cfg!(all(feature = "ai", unix));
/// Why AI commands cannot run in a build without the AI features; they are hidden from the menus as well.
pub const NO_AI: &str = "This build of Lenz Code has no AI features";
/// Why an AI command does not run while the AI Features setting is off.
pub const AI_OFF: &str = "AI Features are off: turn them on in the application menu";

/// What the status bar says of the agent in Lenz's terminal used last, by its name ([`Session::claude_status`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaudeStatus {
    NotConnected,
    Ready(&'static str),
    /// It answers a prompt.
    Working(&'static str),
    /// The user has yet to see what this one showed while they were in the editor.
    NewWalkthrough(&'static str),
    NewCanvas(&'static str),
}
impl ClaudeStatus {
    /// Whether it waits for the user: it stands out, and keeps its place longer in a narrow window.
    pub fn waits(self) -> bool { matches!(self, Self::NewWalkthrough(_) | Self::NewCanvas(_)) }
    pub fn label(self) -> String {
        match self {
            Self::NotConnected => "Agent: not connected".into(),
            Self::Ready(who) => format!("{who}: ready"),
            Self::Working(who) => format!("{who}: working"),
            Self::NewWalkthrough(who) => format!("{who}: new Walkthrough"),
            Self::NewCanvas(who) => format!("{who}: new canvas"),
        }
    }
}

/// Why SQL assistance is unavailable in a host's file it gave no dialect: Lenz Code's SQL Dialect menu is hidden there.
pub const HOST_NO_DIALECT: &str = "No SQL assistance for this file: it has no connection";
/// How long a load runs before the status bar names it: switching files loads for milliseconds.
pub const LOADING_QUIET: std::time::Duration = std::time::Duration::from_millis(500);
/// How long a symbol search waits for the slowest server it asked.
pub const SYMBOLS_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// A selection as source byte offsets on character boundaries; `anchor == head` is a caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn range(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

pub use crate::native::{NativeReveal, NativeViewport};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    PreviewProjectReplace(String),
    RenameSymbol(String),
    ApplyWorkspaceEdit,
    CancelWorkspaceEdit,
    ToggleWorkspaceFile(usize),
    MoveWorkspaceFile(isize),
    ToggleCurrentWorkspaceFile,
    OpenArchiveEntry(crate::archive::Location),
    ArchiveTreeParent { path: Arc<str> },
    Terminal(crate::terminal::Command),
    Csv(crate::csv::Command),
    /// A transient input-method display, validated against the captured authoritative source.
    PresentText { tab: TabId, base: PresentationSource, base_selection: Option<Selection>, edit: crate::text::TextEdit, selected: Selection },
    ClearPresentation,
    BeginExternal(Box<crate::external::Request>),
    ChooseExternal { ticket: u64, choice: crate::external::Choice },
    TakeExternal { ticket: u64 },
    Cut,
    Paste(String),
    /// The character before (`backward`) or after each caret, or with `word` up to the previous or next word stop
    /// ([`Motion::WordLeft`] / [`Motion::WordRight`] within the line; at a line's edge, the line break).
    Delete { backward: bool, word: bool },
    /// Indent (`outdent`: unindent) every line the selections touch by one step of the file's indentation; a caret
    /// alone inserts that step at itself.
    Indent { outdent: bool },
    /// Comment or uncomment the lines the selections touch, in the file's language.
    ToggleComment,
    /// Move the lines the selections touch one line down (or up) as one transaction.
    MoveLines { down: bool },
    /// Copy the lines the selections touch directly below (or above) themselves.
    DuplicateLines { down: bool },
    /// Delete every line the selections touch, endings included, as one transaction; each caret keeps its column on
    /// the line that takes the deleted lines' place.
    DeleteLines,
    SetReadOnly(bool),
    CompareSaved,
    CloseSavedComparison,
    ChooseClose { ticket: u64, buffer: crate::text::BufferId, choice: crate::close::Choice },
    PrepareClose { batch: u64, intent: crate::close::Intent },
    CancelClose { ticket: u64 },
    CommitClose(crate::close::Permit),
    PrepareTerminalClose(crate::close::Permit),
    /// Apply one atomic UTF-8 transaction to this exact current version.
    Edit { tab: TabId, expected: crate::text::SnapshotKey, edits: Vec<crate::text::TextEdit>, kind: crate::text::EditKind },
    /// Insert snippet `body` in place of `range` of `tab`'s `expected` version and select its first placeholder:
    /// one transaction, inserted lines in the file's indentation, Tab then visiting the placeholders.
    InsertSnippet { tab: TabId, expected: crate::text::SnapshotKey, range: std::ops::Range<usize>, body: String },
    Undo { tab: TabId },
    Redo { tab: TabId },
    Save { tab: TabId },
    /// Write `tab`'s draft to `path`; an existing target first needs [`Command::ChooseReplace`].
    SaveAs { tab: TabId, path: PathBuf },
    ChooseReplace { ticket: u64, choice: crate::save::ReplaceChoice },
    /// A new untitled document, retained in the focused pane.
    NewDocument,
    /// A host app's view of the session (Lenz SQL): the commands it hides and whether Lenz Code's own status shows;
    /// `None` is Lenz Code's own.
    SetHost(Option<crate::host::Host>),
    /// The SQL dialect and catalog snapshot the host supplies for the file at `path`: never read from settings or a
    /// database, and not expired. Both `None` forget the file.
    SetHostSql { path: PathBuf, dialect: Option<crate::sql_dialect::Dialect>, catalog: Option<Arc<crate::sql_metadata::Catalog>> },
    /// The range of the file at `path` the host marks (the running statement), or none.
    SetHostMark { path: PathBuf, range: Option<std::ops::Range<usize>> },
    /// The host's status item (its connection's state), shown where Lenz Code's SQL item goes.
    SetHostStatus(String),
    /// What the host adds to Search Everywhere; given again each time it opens.
    SetHostSearch(crate::host::HostSearch),
    /// The host's action at this place of what it gave was chosen.
    ChooseHostAction(usize),
    /// The run controls the host puts in the gutter of the file at `path`, in place of test controls; empty: none.
    SetHostRuns { path: PathBuf, runs: Vec<crate::host::HostRun> },
    /// What the host says at the ends of the lines of the file at `path`, at most one for a line; empty: nothing.
    SetHostNotes { path: PathBuf, notes: Vec<crate::host::HostNote> },
    /// The folder the host's agents start in: that of the active file's connection. None: the open folder.
    SetHostPlace(Option<PathBuf>),
    /// Puts these lines of a file, if any, into the prompt of the agent used last, and the user where that prompt is.
    PointAgent(Option<(PathBuf, (u32, u32))>),
    /// The files the host warns about (Lenz SQL's Production connections): their tabs, and the host's status item
    /// while one is active, take the error colour.
    SetHostWarn(Vec<PathBuf>),
    /// Create a durable personal file in app-owned storage.
    NewScratch(String),
    /// A new scratch file of [`crate::scratch::KINDS`]`[kind]`, named `scratch_N.<extension>` (the next free N), opened
    /// with its SQL dialect when it has one.
    NewScratchFile(usize),
    OpenScratch(PathBuf),
    /// Create `kind` named `name` in folder `dir` (project-relative, `""` the root) and open or select it.
    CreateEntry { kind: crate::create::Kind, dir: Arc<str>, name: String },
    /// Rename or move project entry `from` (project-relative) for the typed `input`: a name, or a folder.
    RelocateEntry { kind: crate::relocate::Kind, from: crate::relocate::Entries, input: String },
    /// Delete project entry `from` (project-relative), into the trash or permanently; the adapter has confirmed.
    DeleteEntry { removal: crate::trash::Removal, from: crate::relocate::Entries },
    /// Restore the entry this session last moved to the trash.
    RestoreDeleted,
    CopyExplorerPath { kind: PathKind },
    CopyExplorerEntry,
    ClipboardTextPublished(ClipboardTicket),
    PasteExplorerEntry { request: PasteEntry, name: String },
    CancelExplorerCopy,
    /// Show the recovered drafts still undecided (a postponed dialog).
    ShowRecoveredDrafts,
    /// Restore, discard or postpone the recovered draft `ticket` names.
    ChooseRecoveredDraft { ticket: u64, choice: crate::recovery::Choice },
    RecheckSave { tab: TabId },
    ConfirmRecheckedSave { tab: TabId },
    /// Read the file on disk and show the conflict's three sides, deciding nothing yet.
    ResolveExternalChange,
    /// Compare, take the disk version, save the draft over it, or keep the draft.
    ChooseReconcile { ticket: u64, choice: crate::reconcile::Choice },
    PrepareProjection(crate::projection::Request),
    SetNativeContext { pane: u8, context: u64 },
    MeasuredReveal { goal: NativeReveal, cols: usize, bounds: std::ops::Range<usize> },
    PrepareLayout { pane: u8, tab: TabId, work: crate::layout::Work },
    CancelProjection { pane: u8, request: u64 },
    SearchEverywhere { scope: crate::navigation::Scope, query: String },
    /// Something of dbt: a chosen row of dbt Actions…, or a command about the caret's place.
    Dbt(DbtCommand),
    CloseSearchEverywhere,
    ActivateNavigation { revision: u64, index: usize },
    /// Forget one recent-file result only if its displayed identity is still current.
    ForgetNavigation { revision: u64, index: usize },
    /// Add an anonymous bookmark on the caret's line, or remove the one there.
    ToggleBookmark,
    /// Key `key` (0–9, A–Z) on the caret line's bookmark (adding it); its own key removes it, a key used elsewhere
    /// moves here.
    SetMnemonic(char),
    /// Go to the bookmark with key `key` (a history step; its fold opens).
    JumpMnemonic(char),
    /// The next (or previous) bookmark by path then line, wrapping.
    StepBookmark { forward: bool },
    /// Go to a listed place (a history step; its fold opens).
    GoToPlace(Place),
    /// Remove a listed place from its list.
    ForgetPlace(Place),
    /// Find which listed files no longer exist (off the UI thread), for the lists' "missing" marks.
    CheckPlaces,
    /// Open a source in the reusable preview tab (or activate the tab already showing it).
    Open(PathBuf),
    /// Open a source in a retained tab, as a double-click or pin does.
    OpenRetained(PathBuf),
    ActivateTab(TabId),
    CloseTab(TabId),
    CloseTabs { anchor: TabId, scope: crate::close::Scope },
    /// Retain a tab: the next preview opens elsewhere.
    Pin(TabId),
    Back,
    Forward,
    /// The active tab's horizontal position, in display columns.
    ScrollColumn(usize),
    /// Clamp a pane using its adapter's measured extent, rejecting obsolete source or width identities.
    ClampColumn { viewport: NativeViewport, max: usize },
    /// Check every open source against the disk (focus regained, or notifications unavailable).
    Recheck,
    /// Search the project or the active document for literal text, case-insensitively.
    Search { query: String, scope: SearchIn },
    /// Find this text in the focused tab's document with the session's find options (the newest query wins);
    /// opens the tab's find and selects the first match at or after the caret.
    Find(String),
    /// The next (or previous) match of the focused tab's find, wrapping at the ends.
    FindStep { forward: bool },
    /// Close the focused tab's find and drop its matches.
    CloseFind,
    /// Open the focused tab's find, its query seeded from a one-line selection, else the word at the caret, else its
    /// last query; the selection it opens from is what Find in Selection limits the matches to. `replace` shows the
    /// replace row too (it stays as it was otherwise).
    OpenFind { replace: bool },
    /// Show or hide find's replace row (remembered while the reader runs, like the find options).
    SetReplaceOpen(bool),
    /// Limit the focused tab's find to the selection it was opened from, or search the whole document again.
    ToggleFindInSelection,
    /// Replace keeps each match's case shape (UPPER, lower, Capitalized) on the replacement text.
    TogglePreserveCase,
    /// Every match of the focused tab's find becomes a selection, the current one primary.
    SelectAllMatches,
    /// The query before (`back`) or after the one shown in the find history (newest last; typed text returns past it).
    FindHistory { back: bool },
    /// Flip one find option (case, whole word, regular expression); an open find runs again with it.
    ToggleFindOption(lenz_content::find::FindOption),
    /// The text Replace and Replace All write in place of a match; remembered while the reader runs, like the
    /// find options. It is literal: a regular expression's groups are not expanded.
    SetReplaceText(String),
    /// Replace the focused tab's current find match (or every listed match) with the replacement text, at the
    /// query, options and document version the matches were found for.
    ReplaceFind { all: bool },
    /// Put the caret at a 1-based line and column of the active document (clamped to it), its fold open; a step in
    /// history (Back returns).
    GoToLine(lenz_content::goto::LineColumn),
    /// Open `path` (as [`Command::Open`]) and go to `at` once it is shown.
    OpenAt { path: PathBuf, at: lenz_content::goto::LineColumn },
    /// Wrap long lines at the pane's width (remembered).
    SetSoftWrap(bool),
    SetRelativeLineNumbers(bool),
    /// The caret line's commit, faint after the line's end (author, date and summary); remembered.
    SetInlineBlame(bool),
    /// The explorer follows the active file: whenever it changes, the explorer selects it; remembered.
    SetAlwaysSelectOpenedFile(bool),
    /// macOS-style word motion: Option+Left/Right move by word, and word stops cross the spaces between words; remembered.
    SetMacWordMotion(bool),
    /// Leaving a file (another tab, file or pane becomes active) saves its edits as Save does; remembered.
    SetSaveOnLeave(bool),
    /// Search Everywhere's All tab also lists files whose name holds the query's letters in order; remembered.
    SetNameLetterSearch(bool),
    /// Search Everywhere ranks files near the open and recent ones higher (and a file named exactly as the query
    /// first); remembered.
    SetRankNearbyFiles(bool),
    SetVimEnabled(bool),
    VimKey(keymap::KeyPress),
    /// Show a project file or folder (project-relative) in the explorer, opening the folders above it.
    RevealInTree(Arc<str>),
    /// Pin the enclosing declarations' first lines at the top of each pane (remembered).
    SetStickyScroll(bool),
    /// Show the path and the declarations at the caret above each pane's text (remembered).
    SetBreadcrumbs(bool),
    SetToolWindowBar(bool),
    /// Show the ↑/↓ hierarchy markers beside declarations (remembered).
    SetHierarchyMarkers(bool),
    /// Click the active tab's hierarchy marker on 0-based `line`: ↑ (`up`) is Go to Super, ↓ lists the subtypes or
    /// overriding methods; one target opens, several list.
    HierarchyMark { line: usize, up: bool },
    /// Show the language server's type hints (remembered).
    SetInlayTypes(bool),
    /// Show the language server's parameter-name hints (remembered).
    SetInlayParameters(bool),
    /// Colour names by the language server's semantic tokens (remembered).
    SetSemanticHighlighting(bool),
    /// A pane's text area in character columns and rows (sent by the adapter when it changes).
    SetTextSize { pane: u8, cols: usize, rows: usize },
    /// The focused tab's find query, every match listed in the results panel.
    ListMatches,
    /// Fold or unfold a folder or file of a project's matches.
    ToggleResultGroup(search::Group),
    /// Unfold the folder and file holding a result, so its row shows.
    RevealResult(usize),
    /// Colour these results' lines (those shown), off the UI thread; each line once.
    ColourResults(Vec<usize>),
    RerunSearch,
    CloseResults,
    /// Hide the results panel, keeping its results, or show it again.
    ToggleResults,
    /// Stop a project search still running, keeping what it found so far.
    StopSearch,
    /// Fold every folder and file of the results, or unfold them all when everything is folded.
    FoldAllResults,
    /// Open the next (or previous) result in the list, wrapping at its ends, whether the panel shows or not.
    StepResult { forward: bool },
    /// Show the result list before (or after) this one in the panel's history.
    ResultsHistory { back: bool },
    /// The active document's declarations in the results panel, in source order.
    Outline,
    /// Declarations across the project whose names match `query` (fuzzy), from the declaration index.
    FindDeclarations(String),
    /// Select a result for preview in the panel; the main reading area does not move.
    SelectResult(usize),
    /// Open a result in the main area, after checking it still matches (a committed navigation).
    OpenResult(usize),
    /// Browse a folder, replacing the current root.
    OpenRoot(PathBuf),
    /// Expand or collapse a project-tree directory (its path relative to the root); a folder whose only entry is a
    /// folder opens that one too, down to a folder with more.
    ToggleDir(String),
    /// Activate a current explorer row by stable identity.
    ActivateTree { path: Arc<str>, retain: bool },
    /// Literal speed search of visible explorer names; candidates do not open until activated.
    ExplorerSearch(ExplorerSearchInput),
    /// Open the tree's folders above the active file, so its row shows.
    Locate,
    /// List each folder's folders before its files (else everything by name); remembered.
    SetFoldersFirst(bool),
    /// Split the file panel (or turn the split; remembered): the active tab shows in the new pane too, which takes
    /// focus.
    Split(Split),
    /// One pane again: the other pane's tabs join the focused one's (a source open in both keeps one tab).
    Unsplit,
    /// Keys and commands go to pane `0` or `1`; each keeps its tabs and what it shows.
    FocusPane(u8),
    /// Move a tab to position `index` among pane `pane`'s tabs (past the end: last). Into the other pane it is shown
    /// there and takes focus; a source that pane has already keeps that pane's tab.
    MoveTab { tab: TabId, pane: u8, index: usize },
    /// Panel sizes chosen in the adapter; remembered.
    SetLayout(Layout),
    /// Resize in memory while dragging; persist only when the drag ends.
    ResizeAnnotations { width: usize, commit: bool },
    /// Explorer presentation recorded by either adapter, using paths rather than row indices.
    SetExplorer(crate::workspace::Explorer),
    /// Checkpoint the current directory and flush its pending metadata off the UI thread.
    SaveWorkspace,
    /// Show the file finder with this query (empty shows it with no results).
    FindFile(String),
    CloseFinder,
    Reload,
    /// Close the active tab.
    Close,
    Select(Selection),
    /// A click's selection at `at`: one click the caret, two the word, three the word's syntax group (Extend
    /// Selection's next step; the line without a grammar), which Extend Selection then goes on from.
    ClickSelect { at: usize, clicks: u8 },
    /// Annotate the active tab with Git blame, or stop.
    SetAnnotate(bool),
    /// Open the Git Branches popup (its lists load in the background), or close it.
    OpenBranches,
    /// The popup as a pick list for Compare with Branch, Tag or Revision….
    OpenRevisions,
    /// The popup as a pick list for a branch row's Compare with Branch…: Enter compares this branch's tip (fully
    /// named) with the picked one.
    CompareBranchWith(String),
    /// Ctrl+click on explorer entry `path`: select it with the others or take it out (`selected`, the highlighted
    /// entry, is selected first).
    MarkTreeRow { path: Arc<str>, selected: Option<Arc<str>> },
    /// Selects the explorer rows from where the last range began (else from `selected`, the highlighted row) to `to`.
    MarkTreeRange { selected: Option<Arc<str>>, to: Arc<str> },
    ClearTreeMarks,
    /// The popup with only the other worktrees, for Compare with Worktree….
    OpenWorktrees,
    CloseBranches,
    /// The Git Branches popup's Show more row: list the rest of `section`.
    ExpandBranches(&'static str),
    /// Open or close one of the popup's branch folders (`feature` in Local branches).
    ToggleBranchFolder(&'static str, String),
    /// Star or unstar a branch (by full name) for this repository: it stays at the top of its section.
    ToggleFavoriteBranch(String),
    /// Check out a branch, remote branch, tag or revision (local changes go along when git allows).
    Checkout(lenz_content::branches::Target),
    /// The checkout-problem dialog's answer.
    CheckoutChoice(crate::branches::CheckoutChoice),
    /// Make branch `name` at `from` (HEAD when `None`), and check it out when `checkout`.
    NewBranch { name: String, from: Option<String>, checkout: bool },
    /// Open another worktree of the repository as the folder.
    OpenWorktree(PathBuf),
    /// The commit that last changed line `line` of `tab`: the caret goes to the line and its details open.
    ShowCommitAt { tab: TabId, line: usize },
    CloseCommit,
    /// Copy the shown or the caret line's commit id.
    CopyRevision,
    SelectAll,
    /// Replace every selection of the active tab with `text` as one transaction (typed text, Enter, Tab).
    InsertText { text: String, kind: crate::text::EditKind },
    /// One more caret on the next shown line at the caret's column.
    AddCursorBelow,
    /// One more caret on the previous shown line at the caret's column.
    AddCursorAbove,
    /// Select the next occurrence of the primary selection's text as a further selection.
    SelectNextOccurrence,
    /// Keep only the primary selection.
    CollapseSelections,
    Copy,
    /// Copy text the adapter selected (a Markdown preview's rendered text).
    CopyText(String),
    /// Grow the selection to the next enclosing syntax step (words, lines and paragraphs without a grammar).
    ExtendSelection,
    /// Walk Extend Selection back one step.
    ShrinkSelection,
    /// Move the selection's head by `Motion`, keeping its anchor (a caret becomes a selection).
    Extend(Motion),
    /// Move a collapsed text caret; Shift uses Extend instead.
    MoveCaret(Motion),
    /// The first visible line (one inside a collapsed region shows that region's first line).
    Scroll(usize),
    /// Scroll by this many shown rows (collapsed lines are skipped).
    ScrollRows(isize),
    /// Collapse the innermost open fold region holding the caret's line.
    Collapse,
    /// Unfold the collapsed region on the caret's line.
    Expand,
    CollapseAll,
    ExpandAll,
    /// Collapse every run of comments and of imports.
    CollapseCommentsImports,
    /// Fold or unfold the region starting on this line of the active tab (its gutter mark or placeholder).
    ToggleFold(usize),
    Theme(ThemeCommand),
    /// Preview a chooser highlight without selecting or saving; None restores the current theme.
    PreviewTheme(Option<String>),
    /// Follow the definition of the name at the caret: one target opens (a committed navigation), several are
    /// listed as candidates. `peek` shows the target in the results panel without moving.
    Definition { peek: bool },
    /// Go to the implementations of the trait, interface or abstract member at the caret (several are listed).
    Implementation,
    /// Go to the method the method at the caret overrides, or the supertypes of the type there (several are listed).
    GoToSuper,
    /// Go to the definition of the type of the name at the caret.
    TypeDefinition,
    /// The callers (or callees) of the function at the caret, as a tree in the panel.
    CallHierarchy(Direction),
    /// The subtypes (or supertypes) of the type at the caret, as a tree in the panel.
    TypeHierarchy(Direction),
    /// Show the call hierarchy in the panel the other way, from the same function (else ask at the caret).
    HierarchyDirection(Direction),
    /// Unfold (asking for its level the first time) or fold a call-hierarchy result.
    ToggleCall(usize),
    /// The language server's documentation of the name at the caret, in a popup.
    Documentation,
    /// The documentation of the name at byte `offset` of `tab` (the pointer rests there); the caret stays.
    DocumentationAt { tab: TabId, offset: usize },
    CloseDocumentation,
    /// The value an agent gave a line of a tab, or with `None` the caret's line, in full, in a popup; the caret stays.
    #[cfg(feature = "ai")]
    ShowValue(Option<(TabId, usize)>),
    /// Whether resting the pointer on a name shows its documentation; remembered.
    SetDocumentationOnHover(bool),
    /// Ask for completion at the caret (the popup opens when suggestions arrive).
    Complete,
    /// Show the signatures of the call at the caret.
    ParameterInfo,
    /// Hide the parameter information.
    CloseSignature,
    /// Ask for the language server's fixes at the caret (the list opens when they arrive).
    QuickFix,
    /// Move the quick-fix list's selection by rows (wrapping), or to a row.
    MoveCodeAction(isize),
    SelectCodeAction(usize),
    /// Apply the selected fix to this file as one undoable transaction.
    ApplyCodeAction,
    /// Dismiss the quick-fix list; its pending reply is dropped.
    CloseCodeActions,
    /// Move the caret to the next (`true`) or previous problem of the text shown.
    StepProblem(bool),
    /// Known problems across open files and running workspace servers.
    ShowProblems,
    ToggleActivityLog,
    CopyActivityLog,
    ClearActivityLog,
    CheckProjectSyntax,
    CancelProjectSyntax,
    /// Format the active document, or organize its imports, through its language server (one undoable edit).
    Format(FormatKind),
    /// Move the start screen's keyboard selection to the next (or previous) item, wrapping.
    StepStart { forward: bool },
    /// Read the recent projects' git branches again (Open Recent Project is about to show them).
    RefreshRecentBranches,
    /// Open a project chosen from a list: here, or ask where when this tab has another one open.
    OpenProject(PathBuf),
    ChooseOpenProject { ticket: u64, choice: crate::projects::OpenChoice },
    /// Save without the project's format-on-save.
    SaveWithoutFormatting { tab: TabId },
    /// Move the popup's selection by rows (wrapping), or to a row.
    MoveCompletion(isize),
    SelectCompletion(usize),
    /// Replace the name with the selected suggestion as one undoable transaction.
    AcceptCompletion,
    /// Dismiss the popup; its pending reply is dropped.
    CloseCompletion,
    /// Whether typing a name opens completion by itself; remembered.
    SetAutoCompletion(bool),
    /// Whether files show their file-type icons (Nerd Font glyphs in a terminal); remembered.
    SetFileIcons(bool),
    SetAnimations(bool),
    /// Whether canvases show as Sheet, else as Lines; remembered.
    SetCanvasSheet(bool),
    /// Copy the active file's path (relative to the open folder), with `:line` of the caret when `line`.
    CopyPath { line: bool },
    /// Copy the qualified name of the declaration at the caret (`Foo::Bar::Baz#foo_method`), else `path:line`.
    CopyReference,
    /// Open the active file's test, or the file the active test tests (see [`crate::relevant`]).
    GoToTest,
    /// Write the active Ruby file's missing test, as Rails' and RSpec's generators would, and open it.
    CreateTest,
    /// Create Test at an edited project-relative path, with the text Create Test proposes.
    CreateTestAt { path: String },
    /// Run Ruby tests in the Tests terminal tab: the test at the caret, the test on a line (its run control), or the file.
    RunTests(RunScope),
    /// Run the last run's tests again, or only those that failed.
    RerunTests { failed: bool },
    StopTestRun,
    ShowTestResults,
    /// What the list of the last test run's results does.
    Tests(TestCommand),
    /// Open the next (or previous) failure of the last test run.
    StepTestFailure { forward: bool },
    /// Run the tests of the files changed in the worktree (and, with `branch`, on the branch).
    RunChangedTests { branch: bool },
    /// Open Lenz Diff by itself for a test run's first value mismatch (remembered).
    SetOpenDiffOnMismatch(bool),
    /// Start the Run Configuration named `name` in the Run terminal tab, under the debugger when `debug`.
    Launch { name: String, debug: bool },
    /// Run (or debug) the active Ruby file as a script.
    LaunchFile { debug: bool },
    /// Run tests under the debugger (Debug Test at Caret, or a line's).
    DebugTests(RunScope),
    /// Run a program again as it was started, stopping it first when it still runs.
    Relaunch(On),
    /// The top bar's chooser picked the configuration its Run and Debug start.
    SelectRunConfiguration(String),
    /// Start the configuration the top bar shows (under the debugger when `debug`).
    LaunchSelected { debug: bool },
    /// Stop a program Run or Debug started, or the tests that run.
    StopLaunch(On),
    /// Add or remove the breakpoint on a line of the active file (the caret's when `None`).
    ToggleBreakpoint { line: Option<usize> },
    ClearBreakpoints,
    Debug(DebugCommand),
    /// Stop the debugger on every exception raised (remembered).
    SetStopOnExceptions(bool),
    /// Show the stopped frame's values beside the lines that name them (remembered).
    SetInlineValues(bool),
    /// A stop brings Lenz forward (the desktop window to the front; a terminal's bell and notification).
    SetFocusOnBreakpoint(bool),
    SetBreakpointsMuted(bool),
    /// Show the tool window at the bottom, or hide it when it shows there (the left stripe's buttons).
    ToggleToolWindow(ToolWindow),
    /// The condition (`None`: none) of the breakpoint on the active file's caret line, adding one there if needed.
    SetBreakpointCondition(Option<String>),
    /// Make the caret line's breakpoint a logpoint printing this (`None`: a breakpoint again), adding one if needed.
    SetLogpoint(Option<String>),
    /// The caret line's breakpoint hit count (`None`: every hit), adding one there if needed; refused unless the debug
    /// gem reads it ([`crate::breakpoints::hit_count_meaning`]).
    SetBreakpointHitCount(Option<String>),
    /// Enable or disable the breakpoint on the caret's line.
    ToggleBreakpointEnabled,
    /// Open the project's `.lenz/run.toml`, creating it with the detected configurations.
    OpenRunConfigurationFile,
    /// Add the project's RubyMine run configurations to `.lenz/run.toml`.
    ImportRunConfigurations,
    /// A step of the Run/Debug Configurations dialog.
    RunDialog(DialogCommand),
    /// A step of the Language Tools page.
    Tools(ToolsCommand),
    /// Attach the debugger to a program serving the debug gem on `socket`.
    Attach { socket: PathBuf },
    /// A message from the adapter (a launch it could not start), shown with the core's own.
    Notice(String),
    /// Mark the occurrences of the name at the caret (asked in the background; never cancels another request).
    HighlightAt,
    /// Stop waiting for a semantic answer; reading continues undisturbed.
    CancelSemantic,
    /// Use this workspace root for the active file's provider under the browsing root (`None` restores the
    /// provider's own discovery); remembered outside the checkout.
    SetWorkspaceRoot(Option<PathBuf>),
    /// List every usage of the name at the caret (semantic references, its declaration excluded).
    Usages,
    /// Workspace symbols matching a query, from the folder's running language servers.
    Symbols(String),
    /// The active document's symbols from its language server (a semantic outline).
    FileSymbols,
    /// Restart the active file's language server (also after it failed or was missing).
    RestartServer,
    /// Turn the active file's language server off (or on) for the browsing root, remembered.
    SetServerEnabled(bool),
    /// Trust the browsing root's project tools (or stop trusting them: keep it restricted), remembered: servers that
    /// run the project's code and the project's own programs (typescript-go's node_modules/.bin/tsc, a configured
    /// Python environment's interpreter) may run.
    SetProjectToolsTrusted(bool),
    /// Open the folder-trust dialog for the open folder.
    OpenFolderTrust,
    /// The folder-trust dialog's answer.
    TrustChoice(TrustChoice),
    /// Move the folder-trust dialog's focus; Enter takes the focused choice, Stay Restricted unless Tab moved the focus
    /// just before (any other input to the dialog moves it back).
    TrustFocus(FocusMove),
    OpenServerRuntime,
    CloseServerRuntime,
    /// Turn the AI Features setting on or off. Off, Claude Code is told nothing and what it showed goes.
    SetAiFeatures(bool),
    /// Run Claude Code in a tab of its own in the agents' panel.
    StartClaudeCode,
    /// Run pi there, with Lenz's extension.
    StartPi,
    /// Put a place into the prompt of the agent in the terminal used last: the canvas's step, the selected lines or
    /// the caret's line, or with `entry` what the explorer highlights.
    AskClaude { entry: bool },
    /// What a canvas does, the one in front or the one used last ([`State::canvas`]).
    #[cfg(feature = "ai")]
    Canvas(CanvasCommand),
    /// The tab of this canvas comes to the front, opened when it has none.
    #[cfg(feature = "ai")]
    ShowCanvas(crate::tabs::CanvasId),
    /// The canvas used last comes to the front, or the one closed last opens again. `next`: it has the keys already, and the
    /// next one comes.
    #[cfg(feature = "ai")]
    GoToCanvas { next: bool },
    /// Opens the code of the canvas's stop.
    #[cfg(feature = "ai")]
    OpenCanvasCode,
    /// The Walkthrough: a canvas's steps in the files themselves.
    #[cfg(feature = "ai")]
    Walk(WalkCommand),
    SetServerRuntime(Option<PathBuf>),
    /// Activate these Maven profiles (typed as a list; empty: the project's defaults) for JDT LS's import, then restart it.
    SetMavenProfiles(String),
    /// Activate the Maven profile that adds the active file's folder (see `Session::maven_suggestion`).
    IncludeInBuild,
    ExcludeRubyTooling,
    SetRubyToolingExclusions(bool),
    ResetProjectServerSettings,
    SetPersistentIndex(bool),
    RebuildIndex,
    /// The open project's own indentation (`None`: EditorConfig and language defaults only); remembered outside it.
    SetProjectIndent(Option<crate::preferences::Indent>),
    SetKeymapPreset(KeymapPreset),
    /// Bind `command` to the chord `chord` labels (`Ctrl+Alt+S`); refused when another command runs it.
    SetKeybinding { command: CommandId, chord: String },
    ResetKeybinding(CommandId),
    ResetKeymap,
    /// Whether Save formats the open project's files first (off: formatting is explicit); remembered outside it.
    SetFormatOnSave(bool),
    /// The active file's SQL dialect (`None`: follow the project default); remembered outside the file.
    SetSqlDialect(Option<crate::sql_dialect::Dialect>),
    ConfigureSqlMetadata(String),
    ConnectSqlMetadata,
    RefreshSqlMetadata,
    DisconnectSqlMetadata,
    InspectChange,
    InspectChangeAt { tab: TabId, line: usize },
    ShowChangeDiff,
    RevertChange,
    CloseChange,
    SetDuckDbExecutable(Option<PathBuf>),
    /// The open project's SQL dialect default (`None`: unset); remembered outside it.
    SetProjectSqlDialect(Option<crate::sql_dialect::Dialect>),
    /// An SVG: switch between its rendering and its source text.
    ToggleImageSource,
    /// A Markdown file: switch between its preview and its source, at the same place.
    ToggleMarkdownSource,
    /// Show the active Markdown source's preview in the other pane (splitting side by side first), where it follows
    /// the draft as it is edited; the source keeps focus.
    PreviewBeside,
    /// The rendered position a click chose in a Markdown preview (what Show in Source and Follow Link use).
    PointPreview(PreviewPoint),
    /// Show the source of the preview's chosen position (else of its reading line), in a pane already showing that
    /// source or by switching this one to it, with the caret there.
    ShowInSource,
    /// Follow the link at the preview's chosen position: a heading of this draft or of a project file (opened in
    /// Lenz); a web link is not opened.
    FollowLink,
    /// Ctrl+click in a preview: a link there is followed, any other text is shown in the source.
    ActivatePreview(PreviewPoint),
    /// Copy the code block at the preview's chosen position (its Copy control chooses the block first).
    CopyCodeBlock,
}

/// A position in a Markdown preview: the tab, the version its preview was made from and a byte of its rendered text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewPoint {
    pub tab: TabId,
    pub version: u64,
    pub rendered: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchIn {
    Project,
    /// The project's files this pattern picks (see [`search::select_files`]).
    Matching(String),
    ActiveFile,
}

/// How [`Command::Extend`] moves the head: by character, by word, by line (keeping the byte column where the line
/// allows), or to the line's ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    /// To the previous word start or end, as IntelliJ's Ctrl+Left: a run of spaces, of word characters or of other
    /// symbols is one step, and a line break another.
    WordLeft,
    /// To the next word end or start, as IntelliJ's Ctrl+Right.
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

/// The user-facing commands, as menus list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandId {
    ProjectReplace, RenameSymbol, ApplyWorkspaceEdit, CancelWorkspaceEdit,
    ShowTerminal, NewTerminal, FocusTerminal, FocusEditor, SendSelectionToTerminal, PasteTerminalPath, CloseTerminal, StopTerminal, RenameTerminal, RestartTerminal, NextTerminal, PreviousTerminal, CopyTerminalSelection, FindTerminal,
    CsvTable, CsvHeader, CsvFilter, CsvSort, CsvClearFilter, CsvMoveLeft, CsvMoveRight, CsvDropColumn, CsvEditCell,
    Open,
    OpenFolder,
    OpenRecent,
    FindFile,
    SearchProject,
    /// Open the find box over the focused tab's text.
    FindInFile,
    NextMatch,
    PreviousMatch,
    CloseFind,
    /// Find options, shared by the find box and project search; remembered while the reader runs.
    MatchCase,
    WholeWord,
    RegularExpression,
    /// Replace the current match of the focused tab's find with the replacement text.
    ReplaceMatch,
    /// Replace every listed match of the focused tab's find with the replacement text.
    ReplaceAll,
    /// The find query's matches listed in the results panel.
    ListMatches,
    /// Show or hide the find box's replace row: it opens find with the row shown and focused.
    ToggleReplace,
    /// Limit the find's matches to the selection it was opened from.
    FindInSelection,
    /// Replace keeps each match's case shape.
    PreserveCase,
    /// Every find match becomes a selection.
    SelectAllMatches,
    /// Earlier and later queries of the find history.
    FindHistoryBack,
    FindHistoryForward,
    /// Leave the find box for the text, keeping the find: its matches stay marked and F3 / Shift+F3 step them.
    FindToEditor,
    /// Go to a line (or line:column) of the active document.
    GoToLine,
    /// Wrap long lines at the pane's width; remembered.
    SoftWrap,
    RelativeLineNumbers,
    VimMode,
    /// Option+Left/Right move by word (macOS), word stops crossing spaces; remembered, off by default.
    MacWordMotion,
    /// Save a file's edits, as Save does, when another tab, file or pane becomes active; remembered, off by default.
    SaveOnLeave,
    /// Search Everywhere's All tab finds files by letters in order in their name; remembered, off by default.
    NameLetterSearch,
    /// Search Everywhere and Find File rank files near the open and recent ones higher; remembered, off by default.
    RankNearbyFiles,
    /// Pin the enclosing declarations at the top of each pane; remembered.
    StickyScroll,
    /// The path and declarations bar above each pane's text; remembered.
    Breadcrumbs,
    /// The tool window buttons at the window's left edge (Terminal, Run, Debug); remembered.
    ToolWindowBar,
    /// The ↑/↓ markers beside types and methods that extend, override or are overridden; remembered.
    HierarchyMarkers,
    /// Give the keys to the focused pane's breadcrumb bar (Ctrl+Shift+.).
    FocusBreadcrumbs,
    Outline,
    FindDeclarations,
    RerunSearch,
    CloseResults,
    ToggleResults,
    StopSearch,
    FoldAllResults,
    NextResult,
    PreviousResult,
    PreviousResults,
    NextResults,
    Back,
    Forward,
    ToggleBookmark,
    SetBookmarkMnemonic,
    ShowBookmarks,
    NextBookmark,
    PreviousBookmark,
    RecentFiles,
    RecentLocations,
    PinTab,
    NextTab,
    PreviousTab,
    Reload,
    Close,
    CloseAllTabs,
    CloseOtherTabs,
    CloseTabsLeft,
    CloseTabsRight,
    CloseWindow,
    /// A new project tab in this window, on the start screen (the adapter's host opens it).
    NewProjectTab,
    /// Choose a folder and open it in a new project tab (the adapter asks which).
    OpenFolderInProjectTab,
    /// Close this project's tab, asking about its unsaved work; the last project closes the window.
    CloseProjectTab,
    NextProjectTab,
    PreviousProjectTab,
    /// Show every project that fits side by side, or one at a time as tabs.
    ProjectsSideBySide,
    QuitAll,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Delete,
    ReadOnlyMode,
    Undo,
    Redo,
    Save,
    /// Write the draft to a chosen new path (the adapter asks where).
    SaveAs,
    /// An untitled document in the focused pane.
    NewDocument,
    NewScratch,
    ScratchFiles,
    /// Create a file in the explorer's highlighted folder (the adapter asks for its name).
    NewExplorerFile,
    /// Create a folder in the explorer's highlighted folder (the adapter asks for its name).
    NewExplorerFolder,
    /// Rename the explorer's highlighted file or folder (the adapter asks for the new name).
    CopyExplorerName,
    CopyExplorerFullPath,
    CopyExplorerRelativePath,
    CopyExplorerEntry,
    PasteExplorerEntry,
    CancelExplorerCopy,
    ExplorerHistory,
    RenameExplorerEntry,
    /// Move the explorer's highlighted file or folder to another folder (the adapter asks which).
    MoveExplorerEntry,
    /// Move the explorer's highlighted file or folder to the trash (the adapter confirms).
    DeleteExplorerEntry,
    /// Remove the explorer's highlighted file or folder for good (the adapter confirms).
    DeleteExplorerPermanently,
    /// Put the entry this session last moved to the trash back.
    RestoreDeleted,
    /// The recovered drafts read at start, one at a time.
    RecoverDrafts,
    RecheckSave,
    ConfirmRecheckedSave,
    /// Compare a dirty draft with the file that changed on disk, and choose how to reconcile them.
    ResolveExternalChange,
    /// Fold regions: the innermost at the caret, the one on the caret's line, all of them, comments and imports.
    Collapse,
    Expand,
    CollapseAll,
    ExpandAll,
    CollapseCommentsImports,
    ExtendSelection,
    ShrinkSelection,
    /// A further caret on the next shown line, at the caret's column.
    AddCursorBelow,
    /// A further caret on the previous shown line, at the caret's column.
    AddCursorAbove,
    /// Select the next occurrence of the selected text or the word at the caret.
    SelectNextOccurrence,
    /// Drop every selection but the primary one.
    CollapseSelections,
    /// Indent the lines the selections touch by the file's indentation step (Tab).
    IndentSelection,
    /// Remove one indentation step from the lines the selections touch (Shift+Tab).
    OutdentSelection,
    /// Comment or uncomment the lines (or the span, in markup) the selections touch.
    ToggleComment,
    /// Move the lines the selections touch one line up, keeping each line's ending where it stands.
    MoveLinesUp,
    /// Move the lines the selections touch one line down.
    MoveLinesDown,
    /// Copy the lines the selections touch directly above themselves.
    DuplicateLinesUp,
    /// Copy the lines the selections touch directly below themselves.
    DuplicateLinesDown,
    /// Delete the lines the selections touch (IntelliJ's Delete Line).
    DeleteLine,
    ChooseTheme,
    /// The application's name, version, platform, licence and project page (the adapter shows it).
    About,
    /// The AI Features setting: off (the default), nothing about AI shows or runs. The one AI entry shown while off.
    AiFeatures,
    /// Run Claude Code in a tab of its own in the agents' panel.
    StartClaudeCode,
    /// Run pi there, with Lenz's extension.
    StartPi,
    /// Choose which agent to start ([`Session::agent_menu`]).
    StartAgent,
    /// The panel the agents run in, apart from the Terminal panel.
    ShowAgentPanel,
    /// Choose where that panel stands ([`Session::agent_side_menu`]).
    MoveAgentPanel,
    AgentPanelLeft,
    AgentPanelRight,
    AgentPanelBottom,
    WidenAgentPanel,
    NarrowAgentPanel,
    /// Give the keys to the agent used last, or show the panel to start one.
    FocusAgent,
    /// Put the step, the selected lines or the caret's line into the agent's prompt.
    AskClaudeAboutThis,
    /// Put the explorer's entry into the agent's prompt.
    AskClaudeAboutEntry,
    /// The canvas goes to its first stop.
    CanvasFirst,
    /// The canvas goes to the stop before.
    CanvasBack,
    /// The canvas goes to the next stop.
    CanvasNext,
    /// The canvas goes to its last stop.
    CanvasLast,
    /// Open the stop the canvas is on, or close it.
    CanvasToggleStop,
    /// Leave the stop the canvas is on out.
    CanvasHideStop,
    /// Leave every stop out that is not on the line the canvas is on.
    CanvasOnlyLine,
    /// Show every stop of the canvas again.
    CanvasShowAll,
    /// Open every stop of the canvas, or close them all.
    CanvasExpandAll,
    /// Show the canvas's code as it will be, or as it is.
    CanvasSwitchState,
    /// Brings the canvas used last to the front with the keys; from a canvas, the next one.
    GoToCanvas,
    /// Open the code of the canvas's stop.
    OpenCanvasCode,
    /// Show the canvas's steps in the files themselves, as a Walkthrough.
    ShowInFiles,
    /// Show the Walkthrough's steps as a canvas.
    ShowAsCanvas,
    /// End the Walkthrough; its canvas stays.
    CloseWalkthrough,
    /// The value an agent gave the caret's line, in full.
    ShowValue,
    /// A separate window with its own session (the adapter creates it).
    NewWindow,
    Definition,
    PeekDefinition,
    TypeDefinition,
    Implementation,
    GoToSuper,
    Usages,
    /// The callers of the function at the caret, as a tree (the panel switches to callees).
    CallHierarchy,
    CallHierarchyCallers,
    CallHierarchyCallees,
    /// The subtypes of the type at the caret, as a tree (the panel switches to supertypes).
    TypeHierarchy,
    TypeHierarchySupertypes,
    TypeHierarchySubtypes,
    /// The language server's documentation of the name at the caret, in a popup.
    Documentation,
    /// Whether resting the pointer on a name shows its documentation; remembered.
    DocumentationOnHover,
    /// The language server's suggestions for the name at the caret, in a popup.
    Completion,
    /// The signatures of the call at the caret, with the active parameter.
    ParameterInfo,
    /// The language server's fixes for the problem at the caret.
    QuickFix,
    /// The caret to the next or previous diagnostic of the version shown.
    NextProblem,
    PreviousProblem,
    /// Every diagnostic of the version shown, in a details dialog.
    ShowProblems,
    ToggleActivityLog,
    CopyActivityLog,
    ClearActivityLog,
    CheckProjectSyntax,
    CancelProjectSyntax,
    /// The language server formats the whole file, as one undoable edit.
    FormatDocument,
    /// Format the selected JSON or XML alone (Format Document runs it while such a selection is active).
    FormatSelection,
    /// The language server's organize-imports action for the file.
    OrganizeImports,
    /// Save, skipping the project's format-on-save.
    SaveWithoutFormatting,
    /// Whether typing a name opens completion by itself; remembered.
    AutoCompletion,
    /// File-type icons beside file names; remembered.
    FileIcons,
    Animations,
    /// Canvases as Sheet: their code beside the agent's notes, read from the top; remembered.
    CanvasSheet,
    /// Inlay hints naming types; remembered.
    InlayTypes,
    /// Inlay hints naming parameters; remembered.
    InlayParameters,
    /// Language-server token colours; remembered.
    SemanticHighlighting,
    /// The active file's path (relative to the open folder), and with the caret's line.
    CopyPath,
    CopyPathLine,
    /// The qualified name of the declaration at the caret (IntelliJ's Copy Reference), else the path and line.
    CopyReference,
    /// Switch between the active file and its test (RubyMine's Navigate › Test).
    GoToTest,
    /// Write the active Ruby file's missing test and open it.
    CreateTest,
    RunTestAtCaret,
    RunTestsInFile,
    /// Every test in the active file's folder and the folders inside it.
    RunTestsInDirectory,
    /// The explorer's highlighted Ruby file (a test file whole, or a source file's test) or folder (every test in it
    /// and in the folders inside it).
    RunExplorerTests,
    RerunTests,
    RerunFailedTests,
    StopTestRun,
    ShowTestDifference,
    ShowTestResults,
    NextTestFailure,
    PreviousTestFailure,
    RunLocalChangesTests,
    RunBranchChangesTests,
    OpenDiffOnMismatch,
    /// Choose a Run Configuration to run.
    RunConfiguration,
    /// Choose a Run Configuration to debug.
    DebugConfiguration,
    RunCurrentFile,
    DebugCurrentFile,
    DebugTestAtCaret,
    RunSelectedTest,
    DebugSelectedTest,
    GoToSelectedTest,
    GoToSelectedFailure,
    CopyTestFailure,
    ShowFailedTestsOnly,
    Relaunch,
    ChooseRunConfiguration,
    RunSelectedConfiguration,
    DebugSelectedConfiguration,
    StopLaunch,
    EditRunConfigurations,
    ChooseTools,
    LanguageTools,
    /// The tool that Debug just missed ([`State::tool_offer`]); hidden without one.
    InstallMissing,
    OpenRunConfigurationFile,
    ImportRunConfigurations,
    ToggleBreakpoint,
    ClearBreakpoints,
    Resume,
    Pause,
    StepOver,
    StepInto,
    StepOut,
    EvaluateExpression,
    AddWatch,
    ShowDebugger,
    StopOnExceptions,
    InlineValues,
    FocusOnBreakpoint,
    EditBreakpointCondition,
    SetLogpoint,
    SetHitCount,
    ToggleBreakpointEnabled,
    RunToCursor,
    AttachToDebugger,
    /// dbt's choices for what is at the caret, each with the target it runs on.
    DbtActions,
    DbtRows,
    DbtCompiled,
    DbtCompare,
    DbtCompareBranch,
    DbtUpstream,
    DbtDownstream,
    DbtColumnUpstream,
    DbtColumnDownstream,
    DbtStop,
    RemoveWatch,
    CopyDebugValue,
    CopyDebugName,
    WatchDebugValue,
    EvaluateDebugValue,
    MuteBreakpoints,
    ViewBreakpoints,
    ShowRunWindow,
    ShowDebugWindow,
    SelectThread,
    ChooseDebugSession,
    /// The active file in the user's editor at the caret, or with the system's default app.
    OpenInEditor,
    OpenWithDefaultApp,
    /// The active file, or the explorer's folder or file, against another in Lenz Diff.
    CompareWith,
    CompareSaved,
    CloseSavedComparison,
    /// Lenz Diff on the two entries marked in the explorer.
    CompareSelected,
    Symbols,
    FileSymbols,
    WorkspaceRoot,
    LanguageServer,
    ServerDetails,
    CopyServerDetails,
    InstallServer,
    InstallDebugger,
    ServerRuntime,
    MavenProfiles,
    IncludeInBuild,
    RestartServer,
    ExcludeRubyTooling,
    ResetProjectServerSettings,
    PersistentIndex,
    RebuildIndex,
    DisableServer,
    EnableServer,
    TrustProjectTools,
    UntrustProjectTools,
    /// Open the folder-trust dialog (also the status bar's Restricted item).
    FolderTrust,
    ImageSource,
    MarkdownSource,
    /// The Markdown preview in the other pane, beside the source it follows.
    PreviewBeside,
    /// A Markdown preview's chosen position in its source.
    ShowInSource,
    /// The link at a Markdown preview's chosen position.
    FollowLink,
    /// Copy the code block the preview's chosen position is in.
    CopyCodeBlock,
    /// Show or hide the explorer (the adapter's panel).
    ToggleExplorer,
    LocateFile,
    /// The tree's order: each folder's folders before its files, or everything by name.
    FoldersFirst,
    AllByName,
    /// The explorer selects the active file whenever it changes (IntelliJ's Always Select Opened File); remembered.
    AlwaysSelectOpenedFile,
    GitBranches,
    NewBranch,
    CheckoutRevision,
    /// Lenz Diff on the working tree as it is against HEAD.
    ShowLocalChanges,
    CompareWithRevision,
    /// Lenz Diff on the working tree against the base branch's tip.
    CompareWithBase,
    /// Lenz Diff on everything since the current branch split from its base.
    ShowBranchChanges,
    CompareWithWorktree,
    ResolveConflicts,
    AnnotateBlame,
    /// The caret line's last commit shown faintly after its end; remembered.
    InlineBlame,
    CloseAnnotations,
    NarrowAnnotations,
    WidenAnnotations,
    ShowCommit,
    ShowCommitDiff,
    CopyRevision,
    SplitRight,
    SplitDown,
    Unsplit,
    FocusOtherPane,
    MoveTabToOtherPane,
    /// Resize a panel by one step from the keys or a menu, as dragging its edge does (each adapter's unit).
    WidenExplorer, NarrowExplorer, TallerResults, ShorterResults, TallerTerminal, ShorterTerminal, EnlargeFirstPane, EnlargeSecondPane,
    SearchEverywhere,
    FindSymbol,
    FindAction,
    StatusDetails,
    /// The active file's resolved indentation, formatter and format-on-save choice, with where each comes from.
    EditingPreferences,
    /// The open project's own indentation choice, below EditorConfig.
    IndentTabs,
    IndentTwoSpaces,
    IndentFourSpaces,
    IndentInherit,
    /// Format on Save for the open project; off by default.
    FormatOnSave,
    /// The active file's effective SQL dialect, its project default and what can assist it, with where each comes from.
    SqlDialect,
    ConfigureSqlMetadata,
    ConnectSqlMetadata,
    RefreshSqlMetadata,
    DisconnectSqlMetadata,
    InspectChange,
    ShowChangeDiff,
    RevertChange,
    CloseChange,
    /// This file's own SQL dialect choice, above the project default.
    SqlDialectPostgreSql,
    SqlDialectDuckDb,
    SqlDialectSqlite,
    SqlDialectFollowProject,
    /// The open project's SQL dialect default.
    ProjectSqlDialectPostgreSql,
    ProjectSqlDialectDuckDb,
    ProjectSqlDialectSqlite,
    ProjectSqlDialectUnset,
    /// Every command's chord, its preset origin and any binding an override displaced.
    Keymap,
    /// Follow IntelliJ's chords, the default.
    KeymapIntelliJ,
    /// Follow VS Code's chords where VS Code has the same action.
    KeymapVsCode,
    /// Forget every per-command override.
    ResetKeymap,
}

/// How the file panel is split: side by side, or one pane above the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Split {
    Columns,
    Rows,
}

/// Panel sizes the adapter's dividers were dragged to (`None`: its default), remembered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Layout {
    /// The annotation gutter's width in terminal cells, shared by both adapters.
    pub annotation_width: Option<u32>,
    /// The explorer's width, in pixels.
    pub explorer_width: Option<u32>,
    /// The terminal editor's explorer width, in cells.
    pub explorer_columns: Option<u32>,
    /// The results panel's share of the height below the toolbar, in thousandths.
    pub results_permille: Option<u32>,
    /// The first pane's share of the split file panel, in thousandths.
    pub split_permille: Option<u32>,
    /// The results list's share of the panel's width while its preview sits beside it, in thousandths.
    pub results_list_permille: Option<u32>,
    /// The terminal panel's share of the height below the toolbar, in thousandths.
    pub terminal_permille: Option<u32>,
    /// Where the agents' panel stands, and its share of the window's width at a side, in thousandths.
    /// None: where it stands unless the user moved it ([`State::agent_side`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_side: Option<crate::terminal::Side>,
    pub agent_permille: Option<u32>,
}

impl Layout {
    pub fn annotation_cols(self) -> usize { self.annotation_width.unwrap_or(crate::blame::ANNOTATION_COLS as u32).clamp(12, 80) as usize }
}

impl CommandId {
    pub const ALL: [CommandId; 398] = [
        Self::ShowTerminal, Self::NewTerminal, Self::FocusTerminal, Self::FocusEditor, Self::SendSelectionToTerminal, Self::PasteTerminalPath, Self::CloseTerminal, Self::StopTerminal, Self::RenameTerminal, Self::RestartTerminal, Self::NextTerminal, Self::PreviousTerminal, Self::CopyTerminalSelection, Self::FindTerminal,
        Self::Open,
        Self::OpenFolder,
        Self::OpenRecent,
        Self::FindFile,
        Self::SearchProject, Self::ProjectReplace, Self::RenameSymbol, Self::ApplyWorkspaceEdit, Self::CancelWorkspaceEdit,
        Self::FindInFile,
        Self::NextMatch,
        Self::PreviousMatch,
        Self::CloseFind,
        Self::MatchCase,
        Self::WholeWord,
        Self::RegularExpression,
        Self::ReplaceMatch,
        Self::ReplaceAll,
        Self::ListMatches,
        Self::ToggleReplace,
        Self::FindInSelection,
        Self::PreserveCase,
        Self::SelectAllMatches,
        Self::FindHistoryBack,
        Self::FindHistoryForward,
        Self::FindToEditor,
        Self::GoToLine,
        Self::SoftWrap,
        Self::RelativeLineNumbers,
        Self::VimMode,
        Self::MacWordMotion,
        Self::SaveOnLeave,
        Self::NameLetterSearch,
        Self::RankNearbyFiles,
        Self::StickyScroll,
        Self::Breadcrumbs,
        Self::ToolWindowBar,
        Self::HierarchyMarkers,
        Self::FocusBreadcrumbs,
        Self::Outline,
        Self::FindDeclarations,
        Self::RerunSearch,
        Self::CloseResults,
        Self::ToggleResults,
        Self::StopSearch,
        Self::FoldAllResults,
        Self::NextResult,
        Self::PreviousResult,
        Self::PreviousResults,
        Self::NextResults,
        Self::Back,
        Self::Forward,
        Self::ToggleBookmark,
        Self::SetBookmarkMnemonic,
        Self::ShowBookmarks,
        Self::NextBookmark,
        Self::PreviousBookmark,
        Self::RecentFiles,
        Self::RecentLocations,
        Self::PinTab,
        Self::NextTab,
        Self::PreviousTab,
        Self::Reload,
        Self::Close,
        Self::CloseAllTabs,
        Self::CloseOtherTabs,
        Self::CloseTabsLeft,
        Self::CloseTabsRight,
        Self::CloseWindow,
        Self::NewProjectTab,
        Self::OpenFolderInProjectTab,
        Self::CloseProjectTab,
        Self::NextProjectTab,
        Self::PreviousProjectTab,
        Self::ProjectsSideBySide,
        Self::QuitAll,
        Self::SelectAll,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Delete,
        Self::ReadOnlyMode,
        Self::Undo,
        Self::Redo,
        Self::Save,
        Self::SaveAs,
        Self::NewDocument,
        Self::NewScratch,
        Self::ScratchFiles,
        Self::NewExplorerFile,
        Self::NewExplorerFolder,
        Self::CopyExplorerName,
        Self::CopyExplorerFullPath,
        Self::CopyExplorerRelativePath,
        Self::CopyExplorerEntry,
        Self::PasteExplorerEntry,
        Self::CancelExplorerCopy,
        Self::ExplorerHistory,
        Self::RenameExplorerEntry,
        Self::MoveExplorerEntry,
        Self::DeleteExplorerEntry,
        Self::DeleteExplorerPermanently,
        Self::RestoreDeleted,
        Self::RecoverDrafts,
        Self::RecheckSave,
        Self::ConfirmRecheckedSave,
        Self::ResolveExternalChange,
        Self::CopyPath,
        Self::CopyPathLine,
        Self::CopyReference,
        Self::GoToTest,
        Self::CreateTest,
        Self::RunTestAtCaret,
        Self::RunTestsInFile,
        Self::RunTestsInDirectory,
        Self::RunExplorerTests,
        Self::RerunTests,
        Self::RerunFailedTests,
        Self::StopTestRun,
        Self::ShowTestDifference,
        Self::ShowTestResults,
        Self::NextTestFailure,
        Self::PreviousTestFailure,
        Self::RunLocalChangesTests,
        Self::RunBranchChangesTests,
        Self::OpenDiffOnMismatch,
        Self::RunConfiguration,
        Self::DebugConfiguration,
        Self::RunCurrentFile,
        Self::DebugCurrentFile,
        Self::DebugTestAtCaret,
        Self::RunSelectedTest,
        Self::DebugSelectedTest,
        Self::GoToSelectedTest,
        Self::GoToSelectedFailure,
        Self::CopyTestFailure,
        Self::ShowFailedTestsOnly,
        Self::Relaunch,
        Self::ChooseRunConfiguration,
        Self::RunSelectedConfiguration,
        Self::DebugSelectedConfiguration,
        Self::StopLaunch,
        Self::EditRunConfigurations,
        Self::ChooseTools,
        Self::LanguageTools,
        Self::InstallMissing,
        Self::OpenRunConfigurationFile,
        Self::ImportRunConfigurations,
        Self::ToggleBreakpoint,
        Self::ClearBreakpoints,
        Self::Resume,
        Self::Pause,
        Self::StepOver,
        Self::StepInto,
        Self::StepOut,
        Self::EvaluateExpression,
        Self::AddWatch,
        Self::ShowDebugger,
        Self::StopOnExceptions,
        Self::InlineValues,
        Self::FocusOnBreakpoint,
        Self::EditBreakpointCondition,
        Self::SetLogpoint,
        Self::SetHitCount,
        Self::ToggleBreakpointEnabled,
        Self::RunToCursor,
        Self::AttachToDebugger,
        Self::DbtActions,
        Self::DbtRows,
        Self::DbtCompiled,
        Self::DbtCompare,
        Self::DbtCompareBranch,
        Self::DbtUpstream,
        Self::DbtDownstream,
        Self::DbtColumnUpstream,
        Self::DbtColumnDownstream,
        Self::DbtStop,
        Self::RemoveWatch,
        Self::CopyDebugValue,
        Self::CopyDebugName,
        Self::WatchDebugValue,
        Self::EvaluateDebugValue,
        Self::MuteBreakpoints,
        Self::ViewBreakpoints,
        Self::ShowRunWindow,
        Self::ShowDebugWindow,
        Self::SelectThread,
        Self::ChooseDebugSession,
        Self::OpenInEditor,
        Self::OpenWithDefaultApp,
        Self::CompareWith,
        Self::CompareSaved,
        Self::CloseSavedComparison,
        Self::CompareSelected,
        Self::Collapse,
        Self::Expand,
        Self::CollapseAll,
        Self::ExpandAll,
        Self::CollapseCommentsImports,
        Self::ExtendSelection,
        Self::ShrinkSelection,
        Self::AddCursorBelow,
        Self::AddCursorAbove,
        Self::SelectNextOccurrence,
        Self::CollapseSelections,
        Self::IndentSelection,
        Self::OutdentSelection,
        Self::ToggleComment,
        Self::MoveLinesUp,
        Self::MoveLinesDown,
        Self::DuplicateLinesUp,
        Self::DuplicateLinesDown,
        Self::DeleteLine,
        Self::ChooseTheme,
        Self::About,
        Self::AiFeatures,
        Self::StartClaudeCode,
        Self::StartPi,
        Self::StartAgent,
        Self::ShowAgentPanel,
        Self::MoveAgentPanel,
        Self::AgentPanelLeft,
        Self::AgentPanelRight,
        Self::AgentPanelBottom,
        Self::WidenAgentPanel,
        Self::NarrowAgentPanel,
        Self::FocusAgent,
        Self::AskClaudeAboutThis,
        Self::AskClaudeAboutEntry,
        Self::CanvasFirst,
        Self::CanvasBack,
        Self::CanvasNext,
        Self::CanvasLast,
        Self::CanvasToggleStop,
        Self::CanvasHideStop,
        Self::CanvasOnlyLine,
        Self::CanvasShowAll,
        Self::CanvasExpandAll,
        Self::CanvasSwitchState,
        Self::GoToCanvas,
        Self::OpenCanvasCode,
        Self::ShowInFiles,
        Self::ShowAsCanvas,
        Self::ShowValue,
        Self::CloseWalkthrough,
        Self::NewWindow,
        Self::Definition,
        Self::PeekDefinition,
        Self::TypeDefinition,
        Self::Implementation,
        Self::GoToSuper,
        Self::Usages,
        Self::CallHierarchy,
        Self::CallHierarchyCallers,
        Self::CallHierarchyCallees,
        Self::TypeHierarchy,
        Self::TypeHierarchySupertypes,
        Self::TypeHierarchySubtypes,
        Self::Documentation,
        Self::DocumentationOnHover,
        Self::Completion,
        Self::ParameterInfo,
        Self::QuickFix,
        Self::NextProblem,
        Self::PreviousProblem,
        Self::ShowProblems,
        Self::ToggleActivityLog,
        Self::CopyActivityLog,
        Self::ClearActivityLog,
        Self::CheckProjectSyntax,
        Self::CancelProjectSyntax,
        Self::FormatDocument,
        Self::FormatSelection,
        Self::OrganizeImports,
        Self::SaveWithoutFormatting,
        Self::AutoCompletion,
        Self::FileIcons,
        Self::Animations,
        Self::CanvasSheet,
        Self::InlayTypes,
        Self::InlayParameters,
        Self::SemanticHighlighting,
        Self::Symbols,
        Self::FileSymbols,
        Self::WorkspaceRoot,
        Self::LanguageServer,
        Self::ServerDetails,
        Self::CopyServerDetails,
        Self::InstallServer,
        Self::InstallDebugger,
        Self::ServerRuntime,
        Self::MavenProfiles,
        Self::IncludeInBuild,
        Self::RestartServer,
        Self::ExcludeRubyTooling,
        Self::ResetProjectServerSettings,
        Self::PersistentIndex,
        Self::RebuildIndex,
        Self::DisableServer,
        Self::EnableServer,
        Self::TrustProjectTools,
        Self::UntrustProjectTools,
        Self::FolderTrust,
        Self::CsvTable, Self::CsvHeader, Self::CsvFilter, Self::CsvSort, Self::CsvClearFilter, Self::CsvMoveLeft, Self::CsvMoveRight, Self::CsvDropColumn, Self::CsvEditCell,
        Self::ImageSource,
        Self::MarkdownSource,
        Self::PreviewBeside,
        Self::ShowInSource,
        Self::FollowLink,
        Self::CopyCodeBlock,
        Self::ToggleExplorer,
        Self::LocateFile,
        Self::FoldersFirst,
        Self::AllByName,
        Self::AlwaysSelectOpenedFile,
        Self::GitBranches,
        Self::NewBranch,
        Self::CheckoutRevision,
        Self::ShowLocalChanges,
        Self::CompareWithRevision,
        Self::CompareWithBase,
        Self::ShowBranchChanges,
        Self::CompareWithWorktree,
        Self::ResolveConflicts,
        Self::AnnotateBlame,
        Self::InlineBlame,
        Self::CloseAnnotations,
        Self::NarrowAnnotations,
        Self::WidenAnnotations,
        Self::ShowCommit,
        Self::ShowCommitDiff,
        Self::CopyRevision,
        Self::SplitRight,
        Self::SplitDown,
        Self::Unsplit,
        Self::WidenExplorer, Self::NarrowExplorer, Self::TallerResults, Self::ShorterResults, Self::TallerTerminal, Self::ShorterTerminal, Self::EnlargeFirstPane, Self::EnlargeSecondPane,
        Self::FocusOtherPane,
        Self::MoveTabToOtherPane,
        Self::SearchEverywhere,
        Self::FindSymbol,
        Self::FindAction,
        Self::StatusDetails,
        Self::EditingPreferences,
        Self::IndentTabs,
        Self::IndentTwoSpaces,
        Self::IndentFourSpaces,
        Self::IndentInherit,
        Self::FormatOnSave,
        Self::SqlDialect,
        Self::ConfigureSqlMetadata,
        Self::ConnectSqlMetadata,
        Self::RefreshSqlMetadata,
        Self::DisconnectSqlMetadata,
        Self::InspectChange,
        Self::ShowChangeDiff,
        Self::RevertChange,
        Self::CloseChange,
        Self::SqlDialectPostgreSql,
        Self::SqlDialectDuckDb,
        Self::SqlDialectSqlite,
        Self::SqlDialectFollowProject,
        Self::ProjectSqlDialectPostgreSql,
        Self::ProjectSqlDialectDuckDb,
        Self::ProjectSqlDialectSqlite,
        Self::ProjectSqlDialectUnset,
        Self::Keymap,
        Self::KeymapIntelliJ,
        Self::KeymapVsCode,
        Self::ResetKeymap,
    ];

    /// The agent it starts, as a button for that shows it: its icon and its name.
    pub fn agent(self) -> Option<(lenz_content::file_icons::Icon, &'static str)> {
        match self {
            Self::StartClaudeCode => Some((lenz_content::file_icons::CLAUDE_CODE, "Claude Code")),
            Self::StartPi => Some((lenz_content::file_icons::PI, "pi")),
            _ => None,
        }
    }

    /// What VS Code or IntelliJ call it, where the label says it in other words: the palette finds it by these too.
    pub(crate) fn other_names(self) -> &'static [&'static str] {
        match self {
            Self::SearchProject => &["Find in Files"],
            Self::ProjectReplace => &["Replace in Files"],
            Self::FindFile => &["Go to File"],
            Self::FindSymbol => &["Go to Symbol"],
            Self::Usages => &["Find All References"],
            Self::StopLaunch => &["Stop Debugging", "Stop Program"],
            Self::Resume => &["Continue"],
            Self::OrganizeImports => &["Optimize Imports"],
            Self::FormatDocument => &["Reformat Code"],
            Self::SoftWrap => &["Word Wrap"],
            Self::Keymap => &["Keyboard Shortcuts"],
            Self::ChooseTheme => &["Color Theme"],
            Self::ExtendSelection => &["Expand Selection"],
            Self::QuitAll => &["Exit"],
            _ => &[],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CsvTable => "CSV: Table / Source",
            Self::CsvHeader => "CSV: Toggle Header Row",
            Self::CsvFilter => "CSV: Filter Selected Column…",
            Self::CsvSort => "CSV: Sort Selected Column (Ascending / Descending / Source)",
            Self::CsvClearFilter => "CSV: Clear Filter",
            Self::CsvMoveLeft => "CSV: Move Column Left",
            Self::CsvMoveRight => "CSV: Move Column Right",
            Self::CsvDropColumn => "CSV: Drop Selected Column",
            Self::CsvEditCell => "CSV: Edit Selected Cell…",
            Self::SearchEverywhere => "Search Everywhere…",
            Self::FindSymbol => "Find Symbol…",
            Self::FindAction => "Find Action…",
            Self::StatusDetails => "Status details…",
            Self::EditingPreferences => "Editing Preferences…",
            Self::IndentTabs => "Project Indentation: Tabs",
            Self::IndentTwoSpaces => "Project Indentation: 2 Spaces",
            Self::IndentFourSpaces => "Project Indentation: 4 Spaces",
            Self::IndentInherit => "Project Indentation: EditorConfig and Language Defaults",
            Self::FormatOnSave => "Format on Save for This Project",
            Self::SqlDialect => "SQL Dialect…",
            Self::ConfigureSqlMetadata => "Configure SQL Metadata…",
            Self::ConnectSqlMetadata => "Connect SQL Metadata",
            Self::RefreshSqlMetadata => "Refresh SQL Metadata",
            Self::DisconnectSqlMetadata => "Disconnect SQL Metadata",
            Self::InspectChange => "Inspect Marked Change",
            Self::ShowChangeDiff => "Show Change Diff",
            Self::RevertChange => "Revert This Change",
            Self::CloseChange => "Close Change Inspector",
            Self::SqlDialectPostgreSql => "SQL Dialect for This File: PostgreSQL",
            Self::SqlDialectDuckDb => "SQL Dialect for This File: DuckDB",
            Self::SqlDialectSqlite => "SQL Dialect for This File: SQLite",
            Self::SqlDialectFollowProject => "SQL Dialect for This File: Follow Project Default",
            Self::ProjectSqlDialectPostgreSql => "Project SQL Dialect: PostgreSQL",
            Self::ProjectSqlDialectDuckDb => "Project SQL Dialect: DuckDB",
            Self::ProjectSqlDialectSqlite => "Project SQL Dialect: SQLite",
            Self::ProjectSqlDialectUnset => "Project SQL Dialect: Not Set",
            Self::Keymap => "Keymap…",
            Self::KeymapIntelliJ => "Keymap: IntelliJ (Default)",
            Self::KeymapVsCode => "Keymap: VS Code",
            Self::ResetKeymap => "Reset All Keybindings",
            Self::Open => "Open File…",
            Self::OpenFolder => "Open Folder…",
            Self::OpenRecent => "Open Recent Folder…",
            Self::FindFile => "Find File…",
            Self::SearchProject => "Search in Project…",
            Self::ProjectReplace => "Replace in Project…",
            Self::RenameSymbol => "Rename Symbol…",
            Self::ApplyWorkspaceEdit => "Apply Previewed Edits",
            Self::CancelWorkspaceEdit => "Cancel Edit Preview",
            Self::FindInFile => "Find in File…",
            Self::NextMatch => "Next Match",
            Self::PreviousMatch => "Previous Match",
            Self::CloseFind => "Close Find",
            Self::MatchCase => "Find: Match Case",
            Self::WholeWord => "Find: Whole Word",
            Self::RegularExpression => "Find: Regular Expression",
            Self::ReplaceMatch => "Replace",
            Self::ReplaceAll => "Replace All",
            Self::ListMatches => "List All Matches",
            Self::ToggleReplace => "Toggle Replace",
            Self::FindInSelection => "Find: In Selection",
            Self::PreserveCase => "Find: Preserve Case",
            Self::SelectAllMatches => "Select All Matches",
            Self::FindHistoryBack => "Previous Search Term",
            Self::FindHistoryForward => "Next Search Term",
            Self::FindToEditor => "Find: Back to Editor",
            Self::GoToLine => "Go to Line…",
            Self::SoftWrap => "Soft Wrap",
            Self::RelativeLineNumbers => "Relative Line Numbers",
            Self::VimMode => "Vim Editing",
            Self::StickyScroll => "Sticky Scroll",
            Self::Breadcrumbs => "Breadcrumbs",
            Self::ToolWindowBar => "Tool Window Bar",
            Self::HierarchyMarkers => "Hierarchy Markers",
            Self::FocusBreadcrumbs => "Focus Breadcrumbs",
            Self::Outline => "File Outline",
            Self::FindDeclarations => "Find Declaration…",
            Self::RerunSearch => "Rerun Search",
            Self::CloseResults => "Close Results",
            Self::ToggleResults => "Show / Hide Results",
            Self::StopSearch => "Stop Search",
            Self::FoldAllResults => "Collapse / Expand All Results",
            Self::NextResult => "Next Result",
            Self::PreviousResult => "Previous Result",
            Self::PreviousResults => "Previous Results",
            Self::NextResults => "Next Results",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::ToggleBookmark => "Toggle Bookmark",
            Self::SetBookmarkMnemonic => "Set Bookmark Mnemonic…",
            Self::ShowBookmarks => "Show Bookmarks…",
            Self::NextBookmark => "Next Bookmark",
            Self::PreviousBookmark => "Previous Bookmark",
            Self::RecentFiles => "Recent Files…",
            Self::RecentLocations => "Recent Locations…",
            Self::PinTab => "Keep Tab Open",
            Self::NextTab => "Next Tab",
            Self::PreviousTab => "Previous Tab",
            Self::Reload => "Reload",
            Self::Close => "Close Tab",
            Self::CloseAllTabs => "Close All Tabs",
            Self::CloseOtherTabs => "Close Other Tabs",
            Self::CloseTabsLeft => "Close Tabs to Left",
            Self::CloseTabsRight => "Close Tabs to Right",
            Self::CloseWindow => "Close Window",
            Self::NewProjectTab => "New Project Tab",
            Self::OpenFolderInProjectTab => "Open Folder in New Project Tab…",
            Self::CloseProjectTab => "Close Project Tab",
            Self::NextProjectTab => "Next Project Tab",
            Self::PreviousProjectTab => "Previous Project Tab",
            Self::ProjectsSideBySide => "Projects Side by Side",
            Self::QuitAll => "Quit All Windows",
            Self::SelectAll => "Select All",
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Delete => "Delete",
            Self::ReadOnlyMode => "Read-only Mode",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Save => "Save",
            Self::SaveAs => "Save As…",
            Self::NewDocument => "New File",
            Self::NewScratch => "New Scratch File…",
            Self::ScratchFiles => "Scratch Files…",
            Self::NewExplorerFile => "New File in Explorer…",
            Self::NewExplorerFolder => "New Folder in Explorer…",
            Self::CopyExplorerName => "Copy File Name",
            Self::CopyExplorerFullPath => "Copy Full Path",
            Self::CopyExplorerRelativePath => "Copy Project-Relative Path",
            Self::CopyExplorerEntry => "Copy File / Folder",
            Self::PasteExplorerEntry => "Paste File / Folder…",
            Self::CancelExplorerCopy => "Cancel File Copy",
            Self::ExplorerHistory => "Show File / Folder Git History",
            Self::RenameExplorerEntry => "Rename in Explorer…",
            Self::MoveExplorerEntry => "Move in Explorer…",
            Self::DeleteExplorerEntry => "Delete in Explorer…",
            Self::DeleteExplorerPermanently => "Delete Permanently in Explorer…",
            Self::RestoreDeleted => "Restore Last Deleted Entry",
            Self::RecoverDrafts => "Recover Unsaved Draft…",
            Self::RecheckSave => "Recheck Saved File",
            Self::ConfirmRecheckedSave => "Confirm Rechecked Save",
            Self::ResolveExternalChange => "Resolve External Change…",
            Self::Collapse => "Collapse",
            Self::Expand => "Expand",
            Self::CollapseAll => "Collapse All",
            Self::ExpandAll => "Expand All",
            Self::CollapseCommentsImports => "Collapse Comments and Imports",
            Self::ExtendSelection => "Extend Selection",
            Self::ShrinkSelection => "Shrink Selection",
            Self::AddCursorBelow => "Add Cursor Below",
            Self::AddCursorAbove => "Add Cursor Above",
            Self::SelectNextOccurrence => "Select Next Occurrence",
            Self::CollapseSelections => "Collapse to Single Cursor",
            Self::IndentSelection => "Indent Selection",
            Self::OutdentSelection => "Outdent Selection",
            Self::ToggleComment => "Toggle Comment",
            Self::MoveLinesUp => "Move Lines Up",
            Self::MoveLinesDown => "Move Lines Down",
            Self::DuplicateLinesUp => "Duplicate Lines Up",
            Self::DuplicateLinesDown => "Duplicate Lines Down",
            Self::DeleteLine => "Delete Line",
            Self::ChooseTheme => "Change theme",
            Self::About => crate::chrome::ABOUT_TITLE,
            Self::AiFeatures => "AI Features",
            Self::StartClaudeCode => "Start Claude Code",
            Self::StartPi => "Start pi",
            Self::StartAgent => "Start Agent…",
            Self::ShowAgentPanel => "Show / Hide Agent Panel",
            Self::MoveAgentPanel => "Move Agent Panel…",
            Self::AgentPanelLeft => "Move Agent Panel Left",
            Self::AgentPanelRight => "Move Agent Panel Right",
            Self::AgentPanelBottom => "Move Agent Panel to the Bottom",
            Self::WidenAgentPanel => "Make Agent Panel Wider",
            Self::NarrowAgentPanel => "Make Agent Panel Narrower",
            Self::FocusAgent => "Focus Agent",
            Self::AskClaudeAboutThis => "Ask Agent About This",
            Self::AskClaudeAboutEntry => "Ask Agent About This File or Folder",
            Self::CanvasFirst => "First Stop",
            Self::CanvasBack => "Previous Stop",
            Self::CanvasNext => "Next Stop",
            Self::CanvasLast => "Last Stop",
            Self::CanvasToggleStop => "Expand or Collapse Stop",
            Self::CanvasHideStop => "Hide Stop",
            Self::CanvasOnlyLine => "Show Only This Line",
            Self::CanvasShowAll => "Show All Stops",
            Self::CanvasExpandAll => "Expand or Collapse All Stops",
            Self::CanvasSwitchState => "Switch Between Now and After",
            Self::GoToCanvas => "Go to Canvas",
            Self::OpenCanvasCode => "Go to Code",
            Self::ShowInFiles => "Show in Files",
            Self::ShowAsCanvas => "Show as Canvas",
            Self::ShowValue => "Show Value",
            Self::CloseWalkthrough => "Close Walkthrough",
            Self::NewWindow => "New Window",
            Self::Definition => "Go to Definition",
            Self::PeekDefinition => "Peek Definition",
            Self::TypeDefinition => "Go to Type Definition",
            Self::Implementation => "Go to Implementation",
            Self::GoToSuper => "Go to Super",
            Self::CallHierarchy => "Call Hierarchy",
            Self::CallHierarchyCallers => "Call Hierarchy: Callers",
            Self::CallHierarchyCallees => "Call Hierarchy: Callees",
            Self::TypeHierarchy => "Type Hierarchy",
            Self::TypeHierarchySupertypes => "Type Hierarchy: Supertypes",
            Self::TypeHierarchySubtypes => "Type Hierarchy: Subtypes",
            Self::Documentation => "Quick Documentation",
            Self::DocumentationOnHover => "Documentation on Hover",
            Self::Completion => "Code Completion",
            Self::ParameterInfo => "Parameter Info",
            Self::QuickFix => "Show Quick Fixes…",
            Self::NextProblem => "Next Problem",
            Self::PreviousProblem => "Previous Problem",
            Self::ShowProblems => "Problems…",
            Self::ShowTerminal => "Show / Hide Terminal",
            Self::NewTerminal => "New Terminal",
            Self::FocusTerminal => "Focus Terminal",
            Self::FocusEditor => "Focus Editor",
            Self::SendSelectionToTerminal => "Send Selection to Terminal",
            Self::PasteTerminalPath => "Paste File Path to Terminal…",
            Self::CloseTerminal => "Close Terminal Tab…",
            Self::StopTerminal => "Stop Terminal…",
            Self::RenameTerminal => "Rename Terminal Tab…",
            Self::RestartTerminal => "Restart Terminal",
            Self::NextTerminal => "Next Terminal Tab",
            Self::PreviousTerminal => "Previous Terminal Tab",
            Self::FindTerminal => "Find in Terminal…",
            Self::CopyTerminalSelection => "Copy Terminal Selection",
            Self::ToggleActivityLog => "Show / Hide Activity Log",
            Self::CopyActivityLog => "Copy Activity Log",
            Self::ClearActivityLog => "Clear Activity Log",
            Self::CheckProjectSyntax => "Check Project Syntax",
            Self::CancelProjectSyntax => "Cancel Project Syntax Check",
            Self::FormatDocument => "Format Document",
            Self::FormatSelection => "Format Selection",
            Self::OrganizeImports => "Organize Imports",
            Self::SaveWithoutFormatting => "Save Without Formatting",
            Self::AutoCompletion => "Completion While Typing",
            Self::GitBranches => "Git Branches…",
            Self::NewBranch => "New Branch…",
            Self::CheckoutRevision => "Checkout Tag or Revision…",
            Self::ShowLocalChanges => "Show Local Changes",
            Self::CompareWithRevision => "Compare with Branch, Tag or Revision…",
            Self::CompareWithBase => "Compare with Base Branch",
            Self::ShowBranchChanges => "Show Branch Changes",
            Self::CompareWithWorktree => "Compare with Worktree…",
            Self::ResolveConflicts => "Resolve Conflicts in Lenz Diff",
            Self::AnnotateBlame => "Annotate with Git Blame",
            Self::InlineBlame => "Inline Blame",
            Self::MacWordMotion => "macOS Word Motion",
            Self::SaveOnLeave => "Save When Leaving a File",
            Self::NameLetterSearch => "Search Everywhere: Letters in File Names",
            Self::RankNearbyFiles => "Search Everywhere: Rank by Open and Recent Files",
            Self::CloseAnnotations => "Close Annotations",
            Self::NarrowAnnotations => "Narrow Annotation Gutter",
            Self::WidenAnnotations => "Widen Annotation Gutter",
            Self::ShowCommit => "Show Commit…",
            Self::ShowCommitDiff => "Show Diff",
            Self::CopyRevision => "Copy Revision",
            Self::FileIcons => "File Icons",
            Self::Animations => "Animations",
            Self::CanvasSheet => "Show Canvases as Sheet",
            Self::InlayTypes => "Inlay Hints: Types",
            Self::InlayParameters => "Inlay Hints: Parameter Names",
            Self::SemanticHighlighting => "Semantic Highlighting",
            Self::CopyPath => "Copy Path",
            Self::CopyPathLine => "Copy Path:Line",
            Self::CopyReference => "Copy Reference",
            Self::GoToTest => "Go to Test or Subject",
            Self::CreateTest => "Create Test",
            Self::RunTestAtCaret => "Run Test at Caret",
            Self::RunTestsInFile => "Run Tests in File",
            Self::RunTestsInDirectory => "Run Tests in Directory",
            Self::RunExplorerTests => "Run Tests",
            Self::RerunTests => "Rerun Last Test Run",
            Self::RerunFailedTests => "Rerun Failed Tests",
            Self::StopTestRun => "Stop Test Run",
            Self::ShowTestDifference => "Show Test Difference",
            Self::ShowTestResults => "Show Test Results",
            Self::NextTestFailure => "Next Test Failure",
            Self::PreviousTestFailure => "Previous Test Failure",
            Self::RunLocalChangesTests => "Run Tests for Local Changes",
            Self::RunBranchChangesTests => "Run Tests for Branch Changes",
            Self::OpenDiffOnMismatch => "Open Lenz Diff on Test Value Mismatch",
            Self::RunConfiguration => "Run…",
            Self::DebugConfiguration => "Debug…",
            Self::RunCurrentFile => "Run Current File",
            Self::DebugCurrentFile => "Debug Current File",
            Self::DebugTestAtCaret => "Debug Test at Caret",
            Self::RunSelectedTest => "Run Selected Test",
            Self::DebugSelectedTest => "Debug Selected Test",
            Self::GoToSelectedTest => "Go to Selected Test",
            Self::GoToSelectedFailure => "Go to Failure",
            Self::CopyTestFailure => "Copy Failure",
            Self::ShowFailedTestsOnly => "Show Failed Tests Only",
            Self::Relaunch => "Rerun Program",
            Self::ChooseRunConfiguration => "Choose Run Configuration…",
            Self::RunSelectedConfiguration => "Run Selected Configuration",
            Self::DebugSelectedConfiguration => "Debug Selected Configuration",
            Self::StopLaunch => "Stop Run or Debug",
            Self::EditRunConfigurations => "Edit Run Configurations…",
            Self::ChooseTools => "Choose Tools for This Project…",
            Self::LanguageTools => "Language Tools…",
            Self::InstallMissing => "Install the Missing Tool…",
            Self::OpenRunConfigurationFile => "Open Run Configuration File",
            Self::ImportRunConfigurations => "Import RubyMine Run Configurations",
            Self::ToggleBreakpoint => "Toggle Breakpoint",
            Self::ClearBreakpoints => "Remove All Breakpoints",
            Self::Resume => "Resume Program",
            Self::Pause => "Pause Program",
            Self::StepOver => "Step Over",
            Self::StepInto => "Step Into",
            Self::StepOut => "Step Out",
            Self::EvaluateExpression => "Evaluate Expression…",
            Self::AddWatch => "Add Watch…",
            Self::ShowDebugger => "Show Debugger",
            Self::StopOnExceptions => "Stop on Exceptions",
            Self::InlineValues => "Show Values Inline",
            Self::FocusOnBreakpoint => "Bring Lenz Forward on Breakpoint",
            Self::EditBreakpointCondition => "Set Breakpoint Condition…",
            Self::SetLogpoint => "Set Logpoint…",
            Self::SetHitCount => "Set Hit Count…",
            Self::ToggleBreakpointEnabled => "Enable / Disable Breakpoint",
            Self::RunToCursor => "Run to Cursor",
            Self::AttachToDebugger => "Attach to Debugger…",
            Self::DbtActions => "dbt Actions…",
            Self::DbtRows => "dbt: Show Rows",
            Self::DbtCompiled => "dbt: Show Compiled SQL",
            Self::DbtCompare => "dbt: Compare Compiled SQL with Last Commit",
            Self::DbtCompareBranch => "dbt: Compare Compiled SQL of Branch Changes",
            Self::DbtUpstream => "dbt: What It Needs",
            Self::DbtDownstream => "dbt: What Uses It",
            Self::DbtColumnUpstream => "dbt: What This Column Is Made Of",
            Self::DbtColumnDownstream => "dbt: What Is Made of This Column",
            Self::DbtStop => "dbt: Stop",
            Self::RemoveWatch => "Remove Watch",
            Self::CopyDebugValue => "Copy Value",
            Self::CopyDebugName => "Copy Name",
            Self::WatchDebugValue => "Add to Watches",
            Self::EvaluateDebugValue => "Evaluate Variable…",
            Self::MuteBreakpoints => "Mute Breakpoints",
            Self::ViewBreakpoints => "View Breakpoints",
            Self::ShowRunWindow => "Show / Hide Run",
            Self::ShowDebugWindow => "Show / Hide Debug",
            Self::SelectThread => "Select Thread…",
            Self::ChooseDebugSession => "Choose Debugged Program…",
            Self::OpenInEditor => "Open in Editor",
            Self::OpenWithDefaultApp => "Open with Default App",
            Self::CompareWith => "Compare Saved Disk Inputs…",
            Self::CompareSaved => "Compare with Last Saved Version",
            Self::CloseSavedComparison => "Close Saved Comparison",
            Self::CompareSelected => "Compare Selected Saved Disk Inputs",
            Self::WorkspaceRoot => "Set Workspace Root…",
            Self::Usages => "Find Usages",
            Self::Symbols => "Find Symbol (language server)…",
            Self::FileSymbols => "File Symbols (language server)",
            Self::LanguageServer => "Language Server Status…",
            Self::ServerDetails => "Server Details…",
            Self::CopyServerDetails => "Copy Language Server Details",
            Self::InstallServer => "Install Language Server…",
            Self::InstallDebugger => "Install Debugger…",
            Self::ServerRuntime => "Choose Language Server Runtime…",
            Self::MavenProfiles => "Maven Profiles…",
            Self::IncludeInBuild => "Activate the Maven Profile That Adds This File",
            Self::RestartServer => "Restart Language Server",
            Self::ExcludeRubyTooling => "Exclude Ruby Tooling Gems for This Project",
            Self::ResetProjectServerSettings => "Reset LSP Settings for This Project",
            Self::PersistentIndex => "Reuse Saved Declaration Index",
            Self::RebuildIndex => "Rebuild Project Index",
            Self::DisableServer => "Disable Language Server for This Folder",
            Self::EnableServer => "Enable Language Server for This Folder",
            Self::TrustProjectTools => "Trust Project Tools in This Folder",
            Self::UntrustProjectTools => "Stop Trusting Project Tools in This Folder",
            Self::FolderTrust => "Folder Trust…",
            Self::ImageSource => "Image Source / Rendered",
            Self::MarkdownSource => "Markdown Source / Preview",
            Self::PreviewBeside => "Open Markdown Preview to the Side",
            Self::ShowInSource => "Show in Source",
            Self::FollowLink => "Follow Link",
            Self::CopyCodeBlock => "Copy Code Block",
            Self::ToggleExplorer => "Show / Hide Explorer",
            Self::LocateFile => "Select Opened File in Explorer",
            Self::FoldersFirst => "Explorer: Folders First",
            Self::AlwaysSelectOpenedFile => "Explorer: Always Select Opened File",
            Self::AllByName => "Explorer: All by Name",
            Self::SplitRight => "Split Right",
            Self::SplitDown => "Split Down",
            Self::Unsplit => "Close Split",
            Self::WidenExplorer => "Widen Explorer",
            Self::NarrowExplorer => "Narrow Explorer",
            Self::TallerResults => "Make Results Taller",
            Self::ShorterResults => "Make Results Shorter",
            Self::TallerTerminal => "Make Terminal Taller",
            Self::ShorterTerminal => "Make Terminal Shorter",
            Self::EnlargeFirstPane => "Enlarge Left / Top Pane",
            Self::EnlargeSecondPane => "Enlarge Right / Bottom Pane",
            Self::FocusOtherPane => "Focus Other Pane",
            Self::MoveTabToOtherPane => "Move Tab to Other Pane",
        }
    }
}

/// A listed place: what Enter goes to and Delete forgets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Bookmark(PathBuf, usize),
    File(PathBuf),
    Location(PathBuf, usize),
}

/// An item of the start screen a window shows while no file or folder is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartItem {
    /// Open File… or Open Folder…, run as from the menus.
    Command(CommandId),
    /// A recent folder, opened with [`Command::OpenRoot`].
    RecentFolder(PathBuf),
    /// A file recently opened without a folder, opened with [`Command::Open`].
    RecentFile(PathBuf),
}

impl StartItem {
    /// The heading its group sits under, after a blank row (the commands have none).
    pub fn heading(&self) -> Option<&'static str> {
        match self {
            Self::Command(_) => None,
            Self::RecentFolder(_) => Some("Recent projects"),
            Self::RecentFile(_) => Some("Recent files"),
        }
    }
}

/// The lists of places the adapter shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceList {
    Bookmarks,
    RecentFiles,
    RecentLocations,
}

/// A row of a list of places: where it is and its line's text; `missing` when its file was not found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceRow {
    pub place: Place,
    pub label: String,
    pub detail: String,
    pub missing: bool,
}

/// How a Markdown file is shown.
#[derive(Debug)]
pub enum Rendering<'a> {
    Source,
    /// Its preview is being made.
    Pending,
    Preview(&'a Arc<crate::markdown::Preview>),
}

/// A row of a context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Command(CommandId),
    Separator,
    /// Shows a submenu in the menu's place ([`Session::context_step`]).
    Submenu(Submenu),
    /// Back from this submenu to the menu.
    Back(Submenu),
}

/// The submenus of the text's context menu: the commands used less often than those beside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submenu {
    GoTo,
    CopyAs,
    Folding,
    File,
    Split,
}

impl Submenu {
    /// Its row in the menu; `›` as in the application menu, where the window draws a chevron.
    pub fn label(self) -> &'static str {
        match self {
            Self::GoTo => "Go To ›",
            Self::CopyAs => "Copy As ›",
            Self::Folding => "Folding ›",
            Self::File => "Open or Compare ›",
            Self::Split => "Split ›",
        }
    }
}

impl MenuEntry {
    /// Its text in a menu; none for a separator.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Command(id) => Some(id.label()),
            Self::Submenu(menu) => Some(menu.label()),
            Self::Back(_) => Some("‹ Back"),
            Self::Separator => None,
        }
    }
}

/// A command as a menu shows it: its label and, when it cannot run now, why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: CommandId,
    pub label: &'static str,
    pub disabled: Option<&'static str>,
    /// A setting's state (`None`: not a setting).
    pub on: Option<bool>,
    /// The keys that run it under the session's keymap (or the standard editing keys adapters map themselves).
    pub shortcut: Option<String>,
}

/// Results of background work, applied through [`Session::dispatch`].
pub enum Completion {
    WorkspacePrepared { request: u64, apply: bool, result: Result<WorkspacePlan, String> },
    ArchiveListed(crate::archive_tree::Listed),
    ArchiveLoaded(Box<archive_save_work::Loaded>),
    ArchiveSaved(Box<archive_save_work::Saved>),
    ArchiveRechecked(Box<archive_save_work::Rechecked>),
    ArchiveRecovered { ticket: u64, result: Result<Document, String> },
    /// The recent projects' git branches, read off the UI thread.
    RecentBranches(Vec<(PathBuf, Option<String>)>),
    /// An agent in Lenz's terminal said something, through the listener of this number; none: what it waits for has
    /// taken long enough. `disk` is what the disk has of a file it asks about.
    #[cfg(all(feature = "ai", unix))]
    Companion { door: u64, event: Option<lenz_agent::companion::Event>, disk: Option<Stamp> },
    /// Which agents were not found, as [`Session::disabled`] says of their start.
    #[cfg(all(feature = "ai", unix))]
    AgentsMissing([bool; 2]),
    /// What that agent shows, read in the project of this generation; it waits for what Lenz says of it.
    #[cfg(all(feature = "ai", unix))]
    Shown { project: u64, by: lenz_agent::companion::Agent, drawn: Box<crate::agent::canvas::Drawn>, said: String, reply: lenz_agent::companion::Reply<Result<String, String>> },
    TerminalStarted { id: crate::terminal::Id, generation: u64, result: Result<crate::terminal::Process, String> },
    TerminalWake { id: crate::terminal::Id, generation: u64 },
    /// A message from debug session `id`'s adapter (or its connection's end).
    Debug { id: u64, message: debug_core::Incoming },
    /// Debug session `id`'s connection, made off the UI thread.
    DebugConnected { id: u64, result: Result<Arc<debug_core::Connection>, String> },
    /// The files Run Tests for Local (or Branch) Changes found changed in the project at `root`, for `request`.
    /// With the name of a remembered base that is gone (forgotten), for a notice.
    ChangedFiles { request: u64, root: PathBuf, branch: bool, result: Result<(Vec<String>, Option<String>), String> },
    /// The tests of `file`, which test run `run` listed, as it is on disk.
    TestsRead { run: u64, file: PathBuf, tests: Option<crate::test_items::TabTests> },
    /// The first `copied` entries of the paste are done; `result` says why it stopped there, if it did.
    ExplorerCopied { request: u64, copied: usize, result: Result<(), String> },
    FileClipboard { request: u64, result: Result<(), String> },
    ClipboardTextReady { ticket: ClipboardTicket, text: String },
    CsvPrepared(csv_work::Reply),
    SavedCompared { request: u64, changes: Vec<lenz_engine::ChangeBlock>, line_endings_differ: bool },
    /// A shown draft rested: compare it with its baseline again.
    MarkersDue,
    ChangeChecked { request: u64, unchanged: bool },
    /// A draft's change markers for `request`: its named baseline and blocks, or why it has none.
    Marked { request: u64, buffer: crate::text::BufferId, result: Result<markers_work::Marked, String> },
    /// A bounded analysis consumer's result, fenced by source and request identity.
    Analyzed { ticket: crate::analysis::Ticket, result: Box<Completion> },
    AnalysisWake,
    Projected(crate::projection::Finished),
    LaidOut(Box<crate::layout::Finished>),
    LibraryRead { generation: u64, read: crate::libraries::Read },
    Navigation { request: u64, files: usize, indexed: usize, found: Option<(Vec<crate::navigation::Row>, usize)> },
    /// The rows of the Language Tools page.
    ToolRows { ask: u64, rows: Vec<crate::tools::Row> },
    ToolOutput { job: u64, text: String },
    /// How much of a download is there.
    ToolBytes { job: u64, bytes: u64 },
    /// An install ended; the note is what the tool still lacks to run.
    ToolDone { job: u64, result: Result<Option<String>, String> },
    ServerRuntimes { request: u64, paths: Vec<PathBuf> },
    /// The versions installed, for a list of the Run/Debug Configurations dialog.
    ToolsSeen { request: u64, seen: run_dialog::Seen },
    /// The project's formatter ran for format request `request` (Python files).
    ProjectFormatted { request: u64, result: format_work::ToolResult },
    Sql(Box<sql_work::Reply>),
    SqlMetadata { request: u64, result: Result<crate::sql_metadata::Catalog, String> },
    ServerRuntimeSaved { request: u64, kind: semantics::runtime::Kind, result: Result<Option<PathBuf>, String> },
    ProviderSettingsSaved { result: Result<(), String> },
    ProjectProviderSaved { provider: usize, root: PathBuf, reset: bool, result: Result<(), String> },
    /// Maven profiles saved for JDT LS's import of `root` (or why not).
    MavenProfilesSaved { root: PathBuf, profiles: Vec<String>, result: Result<(), String> },
    /// The class `this` names, from a parse made for Go to Definition (the tab held none): `class` is its name's bytes.
    ThisClass { request: u64, tab: TabId, version: u64, class: Option<std::ops::Range<usize>> },
    /// The project's saved places read from `from` (or why not), for saving to `file` (a different file when `from`
    /// is its name before names were canonical).
    PlacesRead { generation: u64, file: PathBuf, from: PathBuf, result: Result<crate::places::Places, crate::places::ReadError> },
    /// The project's saved breakpoints, read with its places.
    BreakpointsRead { generation: u64, file: PathBuf, result: Result<crate::breakpoints::Breakpoints, String> },
    /// What the project offers to run, found in its folders, and the list with its file's configurations.
    RunConfigurationsRead { generation: u64, asked: u64, found: crate::run_config::Found, runs: crate::run_config::Contents },
    /// A save of sequence `seq` was written merged with another window's changes: the places written.
    PlacesMerged { generation: u64, seq: u64, places: crate::places::Places },
    /// Which listed files no longer exist, checked for the project of generation `generation`.
    PlacesChecked { generation: u64, missing: std::collections::HashSet<PathBuf> },
    /// A kept snapshot's file was checked: reuse it if `stamp` still matches.
    Checked { request: u64, tab: TabId, path: PathBuf, stamp: Option<Stamp> },
    /// A read and decoded source, with its resolved identity where the platform has one.
    Loaded { request: u64, tab: TabId, path: PathBuf, result: Result<Loaded, String> },
    /// A version's syntax spans, fold regions and (while asked for) declarations, from one parse.
    Highlighted { version: u64, parsed: Option<Parsed>, folds: Option<Folds>, declarations: Option<highlight::Declarations>, tests: Option<highlight::TestItems>, problems: Option<Arc<crate::semantics::diagnostics::FileDiagnostics>> },
    /// A version's decoded inlay hints or semantic tokens, made under its kind's setting generation `generation`.
    Decorated { session: u64, version: u64, generation: u64, request: i64, data: crate::decor::Decorated },
    /// A tab's find matches for one request and document version (or why the query cannot be matched).
    Matched { tab: TabId, request: u64, version: u64, result: crate::find::Found },
    /// The syntax steps a selection grows through (`None`: no tree; words, lines and paragraphs instead).
    SelectionSteps { request: u64, steps: Option<Vec<std::ops::Range<usize>>> },
    /// A Markdown version's preview (or why it cannot be shown), then its local images.
    Rendered { version: u64, preview: Result<crate::markdown::Preview, String> },
    PreviewImages { version: u64, doc: Arc<lenz_content::markdown::MarkdownDocument>, images: crate::markdown::Images },
    /// The headings of a Markdown file, for link request `request` (why there are none: missing, too large, not
    /// Markdown).
    LinkHeadings { request: u64, headings: Result<Vec<crate::markdown_authoring::Heading>, String> },
    /// What a dbt project's files answer to question `request` about a name.
    Dbt { request: u64, reply: dbt_work::Reply },
    /// A batch of the root's files; `done` ends the walk.
    Scanned { generation: u64, batch: project::Batch },
    /// Finder results for query `seq`, ranked over `searched` files: the best hits and how many matched (`None`:
    /// superseded before it finished).
    Ranked { generation: u64, seq: u64, searched: usize, hits: Option<(Vec<Arc<str>>, usize)> },
    Theme(Box<ThemeUpdate>),
    /// Filesystem changes, coalesced.
    Changed(Change),
    /// A tab's source was checked against the disk.
    Refreshed { tab: TabId, token: u64, baseline: RefreshBaseline, result: Refresh },
    /// Results for search `id`.
    Found { id: u64, found: search::Found },
    ProjectSyntax(project_syntax::Reply),
    ProjectListed { id: u64, paths: Result<Vec<Arc<str>>, String> },
    ProjectFound { id: u64, step: usize, found: search::Found },
    NavigationOverlay { request: u64, step: usize, best: index::Ranked, found: search::Found, cache: Option<(Arc<str>, FileIndex)> },
    NavigationValidated { request: u64, revision: u64, index: usize, result: Result<(Option<Stamp>, Arc<Document>), String> },
    ProjectRanked { id: u64, step: usize, best: index::Ranked, found: search::Found, cache: Option<(Arc<str>, FileIndex)> },
    /// Line colours for results of search `id`.
    ResultSpans { id: u64, spans: Vec<(usize, search::LineSpans)> },
    /// The colours of texts the canvas `of` shows.
    #[cfg(feature = "ai")]
    Canvas { of: crate::tabs::CanvasId, painted: Vec<crate::agent::canvas::Painted> },
    #[cfg(feature = "ai")]
    /// With how many stops whose value from a run was left out.
    CanvasSaved { path: PathBuf, without: usize, outcome: lenz_content::write::WriteOutcome },
    /// The canvas in the file of that name, read for the project as it was in that generation, or why there is none.
    #[cfg(feature = "ai")]
    CanvasRead { id: crate::tabs::CanvasId, project: u64, read: Result<Box<crate::agent::canvas::Drawn>, String> },
    /// Syntax colours of the previewed snapshot `version`.
    PreviewHighlighted { request: u64, version: u64, parsed: Option<Parsed> },
    /// The document for previewing result `index` of search `id`.
    CurrentPreview { id: u64, index: usize, doc: Arc<Document> },
    Previewed { id: u64, index: usize, doc: Result<(Stamp, Arc<Document>), String> },
    /// Result `index` of search `id`, for open request `open`, checked against the file as it is now: its current
    /// snapshot (and stamp, when read from disk), or why not.
    Validated { id: u64, open: u64, index: usize, result: Result<(Option<Stamp>, Arc<Document>), String> },
    /// Declaration records for files of root generation `generation`.
    Indexed { generation: u64, revision: u64, files: Vec<(Arc<str>, FileIndex)> },
    IndexReset { generation: u64, revision: u64, result: Result<(), String> },
    /// A tab's source was renamed, confirmed by file identity.
    Moved { tab: TabId, token: u64, to: PathBuf, stamp: Option<Stamp>, canonical: Option<PathBuf> },
    /// A semantic provider's event.
    Semantic(semantics::Event),
    /// The folders to watch for this inventory and these tabs, built off the UI thread.
    Watch { key: WatchKey, folders: Arc<std::collections::BTreeSet<PathBuf>> },
    /// The text of a virtual source, for request `request`.
    Retrieved { request: u64, target: semantics::VirtualTarget, doc: Arc<Document> },
    /// The located targets of definition request `request`.
    Targets { request: u64, session: u64, provider: &'static str, origin: String, indexing: bool, targets: semantics::Targets },
    /// Documentation made into a preview (or why it could not be).
    DocumentationReady { session: Option<u64>, request: u64, preview: Result<crate::markdown::Preview, String> },
    /// The browsed completion documentation, fenced to its popup and selected item.
    CompletionDocumentationReady { list: Arc<serde_json::Value>, at: usize, preview: Result<crate::markdown::Preview, String> },
    /// A call-hierarchy level, located: each function with its call site.
    /// `limited`: the usages it was read from stopped at the limit (a syntax-built level may miss children).
    /// `indexing`: the server was still loading or indexing when it answered.
    HierarchyLevel { request: u64, level: Vec<(Call, semantics::Target)>, limited: bool, indexing: bool, error: Option<String> },
    /// The kind of results `id`'s hierarchy root, read from its file's declarations.
    HierarchyRootKind { id: u64, kind: highlight::DeclKind },
    /// A checkout (or new branch, named `label`; `made` when it was only created) in the repository at `root` ended.
    CheckedOut { request: u64, root: PathBuf, label: String, made: bool, result: Result<lenz_content::branches::Outcome, lenz_content::branches::CheckoutError> },
    /// HEAD of the repository at `root`, read again because its signal changed.
    Head { root: PathBuf, head: Option<lenz_content::branches::Head> },
    /// The repository holding `anchor` (or why there is none).
    Repo { request: u64, anchor: PathBuf, git_seen: Option<PathBuf>, result: Result<crate::branches::Repo, String> },
    /// The file statuses of the repository at `root` for read `request`; `anchor` is where the folder looked up
    /// from is inside it.
    GitStatus { request: u64, root: PathBuf, anchor: (PathBuf, PathBuf), result: Result<lenz_content::branches::Statuses, String> },
    /// The Git Branches popup's lists for the repository at `root`.
    Branches { request: u64, root: PathBuf, result: Result<(lenz_content::branches::Refs, Vec<lenz_content::branches::Worktree>), String> },
    /// How far the local branches are from their upstreams, read after [`Completion::Branches`] for `request`.
    BranchTracking { request: u64, root: PathBuf, result: Result<std::collections::BTreeMap<String, lenz_content::branches::Track>, String> },
    /// The details of the commit popup's commit, for request `request`.
    CommitLoaded { request: u64, result: Result<lenz_content::blame::CommitDetails, String> },
    /// The file on disk read for external-change dialog `ticket` (or why it cannot be read).
    ReconcileRead { ticket: u64, result: Result<crate::reconcile::Disk, String> },
    /// The decision `choice` of dialog `ticket`: the file as re-read for that decision, or why it cannot be read.
    ReconcileChecked { ticket: u64, choice: crate::reconcile::Choice, result: crate::reconcile::Check },
    /// Blame of `tab`'s request `request`: the repository root first, then runs of lines, then `done`.
    Blamed { tab: TabId, request: u64, root: Option<PathBuf>, hunks: Vec<(std::ops::Range<usize>, Arc<lenz_content::blame::Commit>)>, done: Option<Result<(), String>> },
}

/// A loaded source: its stamp, the decoded snapshot and its resolved path.
pub type Loaded = (Option<Stamp>, Arc<Document>, Option<PathBuf>);

/// What a refresh found.
pub enum Refresh {
    /// The same file and content: only its stamp is updated.
    Same(Stamp),
    /// New content, as a new version.
    Changed(Stamp, Arc<Document>),
    /// Changed on disk while the tab's content is released: reloaded on activation.
    Released,
    /// The file is gone (or unreadable): the tab keeps its last content.
    Gone(String),
    /// The file kept changing while it was read: try again shortly.
    Unstable,
}

/// Opaque identity of the confirmed content a disk check compared against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshBaseline(Option<SemanticSource>);

pub enum Input {
    Command(Command),
    Completion(Completion),
}

impl Input {
    /// What it is, for diagnostics: a command's or a completion's kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Input::Command(_) => "command",
            Input::Completion(c) => match c {
                Completion::ArchiveListed(..) => "archive-listed",
                Completion::ArchiveLoaded(..) => "archive-loaded",
                Completion::ArchiveSaved(..) => "archive-saved",
                Completion::ArchiveRechecked(..) => "archive-rechecked",
                Completion::ArchiveRecovered { .. } => "archive-recovered",
                Completion::TerminalStarted { .. } | Completion::TerminalWake { .. } => "terminal",
                Completion::Debug { .. } | Completion::DebugConnected { .. } => "debugger",
                Completion::RecentBranches(_) => "recent branches",
                #[cfg(all(feature = "ai", unix))]
                Completion::Companion { .. } | Completion::AgentsMissing(_) | Completion::Shown { .. } => "companion",
                #[cfg(feature = "ai")]
                Completion::Canvas { .. } | Completion::CanvasSaved { .. } | Completion::CanvasRead { .. } => "canvas",
                Completion::ExplorerCopied { .. } => "explorer copy",
                Completion::FileClipboard { .. } => "file clipboard",
                Completion::ClipboardTextReady { .. } => "text clipboard",
                Completion::CsvPrepared(_) => "CSV table prepared",
                Completion::SavedCompared { .. } => "saved-comparison",
                Completion::ChangeChecked { .. } | Completion::MarkersDue | Completion::Marked { .. } => "change markers",
                Completion::Analyzed { .. } => "analyzed",
                Completion::AnalysisWake => "analysis-wake",
                Completion::Projected(_) => "source projection",
                Completion::LaidOut(_) => "source layout",
                Completion::PlacesRead { .. } => "places read",
                Completion::BreakpointsRead { .. } => "breakpoints read",
                Completion::RunConfigurationsRead { .. } => "run configurations read",
                Completion::PlacesMerged { .. } => "places merged",
                Completion::PlacesChecked { .. } => "places checked",
                Completion::Checked { .. } => "checked",
                Completion::WorkspacePrepared { .. } => "workspace edits",
                Completion::Loaded { .. } => "loaded",
                Completion::Highlighted { .. } => "highlighted",
                Completion::Decorated { .. } => "decorated",
                Completion::Matched { .. } => "matched",
                Completion::SelectionSteps { .. } => "selection steps",
                Completion::Rendered { .. } => "rendered",
                Completion::PreviewImages { .. } => "preview images",
                Completion::LinkHeadings { .. } => "link headings",
                Completion::Dbt { .. } => "dbt names",
                Completion::Scanned { .. } => "scanned",
                Completion::LibraryRead { .. } => "library read",
                Completion::Ranked { .. } => "ranked",
                Completion::Navigation { .. } => "navigation",
                Completion::Theme(_) => "theme",
                Completion::Changed(_) => "changed",
                Completion::Refreshed { .. } => "refreshed",
                Completion::ProjectSyntax(_) => "project syntax",
                Completion::Found { .. } | Completion::ProjectListed { .. } | Completion::ProjectFound { .. } | Completion::ProjectRanked { .. } | Completion::NavigationOverlay { .. } | Completion::NavigationValidated { .. } => "found",
                Completion::Previewed { .. } | Completion::CurrentPreview { .. } => "previewed",
                Completion::PreviewHighlighted { .. } => "preview highlighted",
                Completion::ResultSpans { .. } => "result spans",
                Completion::Validated { .. } => "validated",
                Completion::Indexed { .. } => "indexed",
                Completion::IndexReset { .. } => "index reset",
                Completion::Moved { .. } => "moved",
                Completion::Semantic(_) => "semantic",
                Completion::ToolRows { .. } => "tool rows",
                Completion::ToolOutput { .. } => "tool output",
                Completion::ToolBytes { .. } => "tool bytes",
                Completion::ToolDone { .. } => "tool done",
                Completion::ServerRuntimes { .. } => "Server runtimes",
                Completion::ToolsSeen { .. } => "tools seen",
                Completion::ProjectFormatted { .. } => "project formatted",
                Completion::Sql(_) | Completion::SqlMetadata { .. } => "SQL assistance",
                Completion::ServerRuntimeSaved { .. } => "Server runtime saved",
                Completion::MavenProfilesSaved { .. } => "Maven profiles saved",
                Completion::ThisClass { .. } => "this class",
                Completion::ProviderSettingsSaved { .. } => "provider settings saved",
                Completion::ProjectProviderSaved { .. } => "project provider settings saved",
                Completion::Watch { .. } => "watch",
                Completion::Retrieved { .. } => "retrieved",
                Completion::Targets { .. } => "targets",
                Completion::HierarchyLevel { .. } => "hierarchy level",
                Completion::HierarchyRootKind { .. } => "hierarchy root kind",
                Completion::Blamed { .. } => "blamed",
                Completion::CommitLoaded { .. } => "commit loaded",
                Completion::Repo { .. } => "repository",
                Completion::GitStatus { .. } => "file status",
                Completion::ChangedFiles { .. } => "changed-tests",
                Completion::TestsRead { .. } => "tests of a listed file",
                Completion::CheckedOut { .. } => "checked out",
                Completion::Head { .. } => "head",
                Completion::Branches { .. } => "branches",
                Completion::BranchTracking { .. } => "branch-tracking",
                Completion::ReconcileRead { .. } | Completion::ReconcileChecked { .. } => "reconcile",
                Completion::DocumentationReady { .. } => "documentation",
                Completion::CompletionDocumentationReady { .. } => "completion documentation",
            },
        }
    }
}

/// The name of the innermost class, enum, record or interface around byte `at`. shortcut: an anonymous class's `this`
/// lands on the named class around it; upgrade when declarations record anonymous classes.
fn this_class(declarations: &lenz_content::highlight::Declarations, at: u32) -> Option<std::ops::Range<usize>> {
    let class = declarations.enclosing(at).into_iter().rev().find(|d| matches!(d.kind, lenz_content::highlight::DeclKind::Type | lenz_content::highlight::DeclKind::Interface))?;
    Some(class.name_range.start as usize..class.name_range.end as usize)
}

/// A Maven project JDT LS imports, for Maven Profiles…: its root, the profiles its pom.xml declares, those Lenz
/// activates, and Lenz's settings file for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MavenProject {
    pub root: PathBuf,
    pub available: Vec<String>,
    pub active: Vec<String>,
    pub xml: PathBuf,
}

impl From<Command> for Input {
    fn from(c: Command) -> Self {
        Input::Command(c)
    }
}

impl From<Completion> for Input {
    fn from(c: Completion) -> Self {
        Input::Completion(c)
    }
}

/// What the adapter does after a transition.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Effect {
    pub repaint: bool,
    /// Text for the clipboard.
    pub copy: Option<String>,
    pub copy_ticket: Option<ClipboardTicket>,
    /// One accounted disk-file handoff; adapters launch it once.
    pub external: Option<lenz_content::open::Plan>,
}

/// The state adapters present.
pub struct State {
    /// A host app's view of the session (Lenz SQL); `None` for Lenz Code's own.
    host: Option<crate::host::Host>,
    /// The app can animate: it is the window.
    animates: bool,
    /// The SQL context the host supplies per file.
    host_sql: std::collections::HashMap<PathBuf, HostSql>,
    /// The host's marked range (the running statement) and its file.
    host_mark: Option<(PathBuf, std::ops::Range<usize>)>,
    /// The host's status item.
    host_status: String,
    /// The files the host warns about.
    host_warn: Vec<PathBuf>,
    /// The host's run controls per file, by line, and the last one clicked: a count of clicks, its file and line.
    host_runs: std::collections::HashMap<PathBuf, Vec<crate::host::HostRun>>,
    /// By line.
    host_notes: std::collections::HashMap<PathBuf, Vec<crate::host::HostNote>>,
    host_run_click: Option<(u64, PathBuf, usize)>,
    host_search: crate::host::HostSearch,
    host_action: Option<(u64, usize)>,
    host_place: Option<PathBuf>,
    /// The start screen's keyboard selection (see [`State::start_selected`]).
    start_selected: usize,
    /// The git branch of each recent project, as last read off the UI thread.
    recent_branches: std::collections::HashMap<PathBuf, String>,
    terminal: crate::terminal::State,
    test_results: crate::test_results::TestResults,
    tests_view: test_view::TestView,
    /// The debug sessions, in the order they started: those that run, and those that ended since the last Debug.
    debug: Vec<DebugSession>,
    /// The one the Debug window shows.
    debug_shown: Option<u64>,
    /// The Run/Debug Configurations dialog, while open.
    run_dialog: Option<RunDialog>,
    /// The configuration the top bar's Run and Debug start, and the project's configurations' names (read when the
    /// folder opens and after the dialog or an import writes them, never while drawing).
    run_selected: Option<String>,
    runs: crate::run_config::Contents,
    /// What the project offers without its file, found in its folders after each scan.
    found: Arc<crate::run_config::Found>,
    /// Mute Breakpoints: the debugger skips every breakpoint (kept, shown dimmed) until unmuted; for this run of Lenz.
    breakpoints_muted: bool,
    /// Stops that brought Lenz forward, counted.
    debug_attention: u64,
    /// The Evaluate window, while open.
    evaluate_window: Option<run_debug::EvaluateWindow>,
    breakpoints: crate::breakpoints::Breakpoints,
    presentation: Option<Box<presentation::Presentation>>,
    comparison: Option<SavedComparison>,
    sources: Sources,
    tabs: Vec<Tab>,
    /// The focused pane's shown tab; commands act on it.
    active: Option<TabId>,
    /// While split: the other pane's shown tab, kept in memory and coloured like the active one.
    other: Option<TabId>,
    /// The focused pane (0, or 1 while split).
    focused: u8,
    history: History,
    loading: Option<PathBuf>,
    /// When the current load began: the status bar names a load only once it is slow.
    loading_since: Option<std::time::Instant>,
    /// Messages about failed actions and settings, newest last.
    messages: activity::Messages,
    palette: Arc<Palette>,
    project: Option<Project>,
    libraries: crate::libraries::Libraries,
    pub(crate) archive_tree: crate::archive_tree::Tree,
    tree_revision: u64,
    /// The explorer row the session asked the adapters to show and select, with its ticket.
    tree_reveal: Option<(Arc<str>, u64)>,
    /// Always Select Opened File: the active file's row for the adapters to select (and scroll to, not show the
    /// explorer for), once per ticket.
    tree_follow: Option<(Arc<str>, u64)>,
    explorer: crate::workspace::Explorer,
    explorer_search: ExplorerSearch,
    workspace_revision: u64,
    recent: Vec<PathBuf>,
    /// Files recently opened while no folder was, most recent first.
    recent_alone: Vec<PathBuf>,
    /// The project's bookmarks, recent files and locations (the session's own without a project).
    places: Arc<crate::places::Places>,
    /// Listed files found missing when a list last opened.
    missing: std::collections::HashSet<PathBuf>,
    settings: Settings,
    vim: vim::Vim,
    /// Each pane's text area, in columns and rows, as the adapter last reported it (0: not yet).
    text_size: [(usize, usize); 2],
    results: Option<Results>,
    navigation: Option<crate::navigation::Search>,
    index: DeclIndex,
    semantics: Semantics,
    tools: Option<ToolsPage>,
    offer: Option<tools_work::Offer>,
    server_runtime: Option<semantics::runtime::Runtime>,
    /// What Claude Code in the terminal drew, the one used last at the end.
    #[cfg(feature = "ai")]
    drawn: Vec<crate::agent::canvas::Drawn>,
    /// The canvas whose tab was closed last.
    #[cfg(feature = "ai")]
    closed_canvas: Option<crate::tabs::CanvasId>,
    /// What Claude Code showed last, until the user has seen it.
    #[cfg(feature = "ai")]
    arrived: Option<crate::tabs::CanvasId>,
    /// The canvas whose steps the files show.
    #[cfg(feature = "ai")]
    walk: Option<Walk>,
    runtime_saving: Option<u64>,
    provider_saves: usize,
    /// The semantic request being answered.
    asking: Option<Asking>,
    /// The occurrences of the name last asked about.
    occurrences: Option<Occurrences>,
    /// The documentation shown in a popup.
    documentation: Option<Documentation>,
    /// The completion popup.
    completion: Option<Suggestions>,
    /// The rendered position last clicked in a Markdown preview (checked against the preview shown when used).
    preview_point: Option<PreviewPoint>,
    /// The parameter information shown.
    signature: Option<signature::SignatureHelp>,
    /// The quick fixes shown.
    code_actions: Option<CodeActions>,
    /// The formatting or organize-imports request being answered.
    formatting: Option<format_work::FormatRequest>,
    sql_view: sql_work::View,
    syntax_problems: std::collections::HashMap<crate::text::BufferId, Arc<crate::semantics::diagnostics::FileDiagnostics>>,
    merged_problems: std::sync::Mutex<diagnostics_work::MergedProblems>,
    /// What the names in a dbt project's files get wrong ([`dbt_work`]).
    dbt_problems: std::collections::HashMap<crate::text::BufferId, Arc<semantics::diagnostics::FileDiagnostics>>,
    syntax_locations: std::collections::HashMap<PathBuf, Vec<crate::semantics::diagnostics::PublishedDiagnostic>>,
    /// The snippet whose placeholders Tab visits, while it is still about the text it was inserted into.
    snippet: Option<LiveSnippet>,
    /// The commit an annotation opened, while shown.
    commit: Option<crate::blame::CommitPopup>,
    /// The repository of what is shown, the path it was looked up for, and the last path answered.
    pub(crate) repo: Option<crate::branches::Repo>,
    pub(crate) repo_anchor: Option<PathBuf>,
    pub(crate) repo_answered: Option<PathBuf>,
    /// The repository's file statuses against HEAD, as last read (separate from drafts).
    pub(crate) git_status: Option<crate::branches::Statuses>,
    /// Each shown draft's change markers, by buffer: its baseline's blocks, what the gutter draws.
    pub(crate) marker_sets: std::collections::HashMap<crate::text::BufferId, crate::markers::Markers>,
    /// The Git Branches popup's lists, while it is open.
    pub(crate) branches: Option<crate::branches::BranchesView>,
    /// The popup's branch folders opened this run, by section and name (`feature`); kept while it is closed.
    pub(crate) branch_folders: Vec<(&'static str, String)>,
    /// The explorer's selected entries, in the order they were selected.
    pub(crate) tree_marks: Vec<Arc<str>>,
    /// Where the explorer's last range began, and its other end.
    pub(crate) tree_range: Option<(Arc<str>, Arc<str>)>,
    /// The running checkout's request, the refused one's dialog, and the files a Smart Checkout left in conflict.
    pub(crate) checkout_running: Option<u64>,
    pub(crate) checkout_problem: Option<crate::branches::CheckoutProblem>,
    /// The folder-trust dialog, while it is open.
    pub(crate) trust_prompt: Option<trust_work::TrustPrompt>,
    pub(crate) stash_conflicts: Option<Vec<String>>,
    /// Files whose recovered drafts wait for Restore or Discard: their disk version is not edited meanwhile.
    pub(crate) undecided_recovery: Vec<PathBuf>,
}

/// What asked for documentation: a key or menu (about the caret), or the pointer resting on a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocTrigger {
    Caret,
    Pointer,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticSource { pub(crate) key: crate::text::SnapshotKey, metadata: std::sync::Weak<crate::document::SourceMeta> }
impl SemanticSource {
    pub(crate) fn new(snapshot: &crate::text::TextSnapshot) -> Self { Self { key: snapshot.key(), metadata: Arc::downgrade(snapshot.source_meta()) } }
    pub(crate) fn matches(&self, snapshot: &crate::text::TextSnapshot) -> bool { self.key == snapshot.key() && self.metadata.ptr_eq(&Arc::downgrade(snapshot.source_meta())) }
}
impl PartialEq for SemanticSource {
    fn eq(&self, other: &Self) -> bool { self.key == other.key && self.metadata.ptr_eq(&other.metadata) }
}
impl Eq for SemanticSource {}

struct DocumentationRequest { request: u64, tab: TabId, source: SemanticSource, at: std::ops::Range<usize>, trigger: DocTrigger, title: &'static str }
struct HighlightRequest { request: u64, path: PathBuf, source: SemanticSource, caret: usize }

/// What a popup tells of a place in a tab's document version, ready to show: a language server's documentation of a name, or a
/// value an agent gave a line.
#[derive(Clone, Debug)]
pub struct Documentation {
    source: SemanticSource,
    /// The server's; a value needs none.
    session: Option<u64>,
    pub title: &'static str,
    pub tab: TabId,
    pub version: u64,
    /// The name, or the end of a value's line, as a range of the document.
    pub at: std::ops::Range<usize>,
    pub trigger: DocTrigger,
    pub preview: Arc<crate::markdown::Preview>,
    /// A value the debugger read, not a language server's documentation: shown while the program stays stopped.
    pub debug: bool,
}

/// The occurrences in a document version of the name at a caret: each range, and whether it is written there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrences {
    source: SemanticSource,
    session: u64,
    pub path: PathBuf,
    pub version: u64,
    pub ranges: Vec<(std::ops::Range<usize>, bool)>,
}

/// How long the caret rests on a name before its occurrences are asked for (the adapter's timer).
pub const HIGHLIGHT_REST: std::time::Duration = std::time::Duration::from_millis(250);

/// A semantic request in flight: what was asked, about which snapshot (or query), in which project, and how
/// many servers still owe an answer.
struct Asking {
    request: u64,
    ask: Ask,
    /// The document, offset and version asked about (not for symbols).
    at: Option<(PathBuf, usize, u64)>,
    source: Option<SemanticSource>,
    project: u64,
    remaining: usize,
    /// When it was asked (the session's clock).
    since: std::time::Instant,
    /// The virtual target whose text is being retrieved (after a definition named one).
    retrieving: Option<semantics::VirtualTarget>,
    /// A call hierarchy's root, while its place is read.
    root: Option<Call>,
    /// Answered by Lenz itself, from a dbt project's files.
    local: bool,
}

impl Asking {
    /// It waits on no language server.
    fn indexed(&self) -> bool { self.local || self.ask.indexed() }
}

/// A Ruby definition's by-name search: declarations Ruby LSP's index misses (methods made by ActiveSupport's
/// `cattr_accessor`, `class_attribute`, `delegate` and the like, in the project and its gems), added as candidates
/// when the server found nothing (plain `def`s too) or only declarations outside the project (macros only), as
/// RubyMine lists them. Run off the UI thread with the server's own targets. The project's files are read each time
/// (they change); the gems' macro declarations are indexed once per server session.
struct ByName { name: String, gems: Arc<Vec<PathBuf>>, index: crate::ruby_declarations::SharedIndex, files: Vec<PathBuf>, root: Option<PathBuf> }

impl ByName {
    fn add(&self, targets: &mut semantics::Targets, limit: usize, read: semantics::ReadFile, wanted: &dyn Fn() -> bool) {
        let in_project = |p: &Path| self.root.as_ref().is_some_and(|r| p.starts_with(r));
        if !targets.unavailable.is_empty() || targets.found.len() >= limit || targets.found.iter().any(|t| in_project(&t.path)) { return; }
        let defs = targets.found.is_empty();
        let mut paths = crate::ruby_declarations::search(&self.name, &self.files, defs, limit - targets.found.len(), wanted);
        let gems = self.index.get_or_init(|| crate::ruby_declarations::GemIndex::build(&self.gems)).files_declaring(&self.name);
        let first_gem = paths.len();
        paths.extend(gems);
        for (i, path) in paths.into_iter().enumerate() {
            if !wanted() { return; }
            // Only macros in gems: their plain `def`s are in the server's index.
            let defs = defs && i < first_gem;
            let Ok((stamp, doc)) = read(&path) else { continue };
            let mut offset = 0;
            for line in doc.text().split_inclusive('\n') {
                if let Some(range) = crate::ruby_declarations::declares(line.trim_end_matches(['\n', '\r']), &self.name, defs) {
                    let (start, end) = (offset + range.start, offset + range.end);
                    let known = targets.found.iter().any(|t| t.path == path && t.doc.line_of(t.at) == doc.line_of(start));
                    if !known && targets.found.len() < limit {
                        targets.found.push(semantics::Target { path: path.clone(), stamp: Some(stamp), doc: doc.clone(), hit: semantics::hit_at(&path, &doc, start, end), at: start, decoded_digest: None });
                    }
                }
                offset += line.len();
            }
        }
    }
}

/// What the user asked a language server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Definition,
    Peek,
    Implementation,
    TypeDefinition,
    CallHierarchy(Direction),
    TypeHierarchy(Direction),
    Usages,
    Symbols,
    FileSymbols,
    /// Go to Super: answered from the symbol index, never asked of a server.
    Super,
    /// A hierarchy marker's ↓ on a type: its subtypes, from the symbol index like [`Ask::Super`].
    Subclasses,
    /// A hierarchy marker's ↓ on a method: the methods overriding it, from the symbol index like [`Ask::Super`].
    Overrides,
    /// The library's source that a debugged program is in, by the address its debugger gave.
    Frame,
}

impl Ask {
    fn question(self) -> semantics::Question {
        match self {
            Ask::Definition | Ask::Peek => semantics::Question::Definition,
            Ask::Implementation => semantics::Question::Implementation,
            Ask::TypeDefinition => semantics::Question::TypeDefinition,
            Ask::CallHierarchy(_) => semantics::Question::PrepareCallHierarchy,
            Ask::TypeHierarchy(_) => semantics::Question::PrepareTypeHierarchy,
            Ask::Usages => semantics::Question::Usages,
            Ask::Symbols => semantics::Question::Symbols,
            Ask::FileSymbols => semantics::Question::FileSymbols,
            // never sent: these read the symbol index
            Ask::Super | Ask::Subclasses | Ask::Overrides | Ask::Frame => semantics::Question::Definition,
        }
    }

    /// The prefix of its messages.
    fn label(self) -> &'static str {
        match self {
            Ask::Definition | Ask::Peek => "Definition",
            Ask::Implementation => "Implementations",
            Ask::TypeDefinition => "Type definitions",
            Ask::CallHierarchy(_) => "Call hierarchy",
            Ask::TypeHierarchy(_) => "Type hierarchy",
            Ask::Usages => "Usages",
            Ask::Symbols => "Symbols",
            Ask::FileSymbols => "File symbols",
            Ask::Super => "Go to Super",
            Ask::Subclasses => "Subclasses",
            Ask::Overrides => "Overriding methods",
            Ask::Frame => "Library source",
        }
    }

    /// Answered from the symbol index, waiting on no language server.
    fn indexed(self) -> bool {
        matches!(self, Ask::Super | Ask::Subclasses | Ask::Overrides)
    }

    /// The question that produced results of `kind`, if a language server answered it.
    fn of(kind: ResultsKind) -> Option<Ask> {
        [Ask::Definition, Ask::Peek, Ask::Implementation, Ask::TypeDefinition, Ask::CallHierarchy(Direction::Callers), Ask::TypeHierarchy(Direction::Subtypes), Ask::Usages, Ask::Symbols, Ask::FileSymbols].into_iter().find(|a| a.results() == kind)
    }

    fn results(self) -> ResultsKind {
        match self {
            Ask::Definition | Ask::Frame => ResultsKind::Definitions,
            Ask::Peek => ResultsKind::Peek,
            Ask::Implementation => ResultsKind::Implementations,
            Ask::TypeDefinition => ResultsKind::TypeDefinitions,
            Ask::CallHierarchy(_) | Ask::TypeHierarchy(_) => ResultsKind::Hierarchy,
            Ask::Usages => ResultsKind::Usages,
            Ask::Symbols => ResultsKind::Symbols,
            Ask::FileSymbols => ResultsKind::FileSymbols,
            Ask::Super => ResultsKind::Supers,
            Ask::Subclasses => ResultsKind::Subclasses,
            Ask::Overrides => ResultsKind::Overrides,
        }
    }
}

/// Retrieved text enters through its loader once; another pane references the existing buffer.
enum RetrievedContent { Loaded(Arc<Document>), Buffer(crate::text::BufferId) }

/// Session-owned identities outlive release of reloadable content. Only the registry owns current
/// text; tabs retain identity and reading positions, and the bounded cache keeps clean text reusable.
#[derive(Default)]
struct Sources {
    next: u64,
    aliases: std::collections::HashMap<PathBuf, crate::text::BufferId>,
    buffers: std::collections::HashMap<crate::text::BufferId, CurrentSource>,
}
struct CurrentSource {
    read_only: bool,
    /// A New File document: no disk copy exists, so its content is never released or reread.
    untitled: bool,
    /// A New File document's recovery identity, kept while it has no path.
    recovery: Option<String>,
    document: std::sync::Weak<Document>,
    snapshot: Option<Arc<crate::text::TextSnapshot>>,
    stamp: Option<Stamp>,
    saved: Option<SemanticSource>,
    draft: Option<crate::draft::Draft>,
    save: crate::save::State,
}
/// The SQL dialect and catalog a host supplies for one of its files.
#[derive(Default, PartialEq)]
struct HostSql {
    dialect: Option<crate::sql_dialect::Dialect>,
    catalog: Option<Arc<crate::sql_metadata::Catalog>>,
}
impl CurrentSource {
    fn pinned(&self) -> bool { self.untitled || self.save.status.busy() || self.save.status.blocked() || self.draft.as_ref().is_some_and(|draft| draft.dirty() || draft.can_undo() || draft.can_redo()) }
}
impl Sources {
    fn admit(&mut self, source: &Path, previous: Option<crate::text::BufferId>, doc: &Arc<Document>, stamp: Option<Stamp>) -> crate::text::BufferId {
        let id = *self.aliases.entry(source.to_path_buf()).or_insert_with(|| previous.unwrap_or_else(|| {
            self.next += 1;
            crate::text::BufferId(self.next)
        }));
        let entry = self.buffers.entry(id).or_insert_with(|| CurrentSource { read_only: false, untitled: false, recovery: None, document: Default::default(), snapshot: None, stamp, saved: None, draft: None, save: Default::default() });
        if entry.pinned() || entry.snapshot.as_ref().is_some_and(|snapshot| snapshot.key().version >= doc.version()) {
            return id;
        }
        entry.snapshot = Some(Arc::new(crate::text::TextSnapshot::from_document(id, doc)));
        entry.document = Arc::downgrade(doc);
        entry.saved = entry.snapshot.as_ref().map(|snapshot| SemanticSource::new(snapshot));
        entry.stamp = stamp;
        entry.save.read = doc.write_baseline.as_deref().cloned();
        entry.save.archive = doc.archive_baseline.clone();
        entry.save.status = crate::save::Status::Ready;
        id
    }
}

/// Current source text paired with one tab's independent reading state.
pub struct View<'a> {
    tab: &'a Tab,
    snapshot: &'a Arc<crate::text::TextSnapshot>,
    draft: Option<&'a crate::draft::Draft>,
    read_only: bool,
    save: &'a crate::save::State,
    /// A recovered draft of this file is undecided.
    undecided: bool,
}
impl<'a> View<'a> {
    pub fn tab(&self) -> &'a Tab { self.tab }
    pub fn snapshot(&self) -> &'a Arc<crate::text::TextSnapshot> { self.snapshot }
    pub fn save_status(&self) -> &'a crate::save::Status { &self.save.status }
    fn write_path_changed(&self) -> bool { self.save.read.as_ref().is_some_and(|read| read.snapshot.path != self.snapshot.source()) }
    pub fn dirty(&self) -> bool { self.draft.is_some_and(crate::draft::Draft::dirty) }
    pub fn can_undo(&self) -> bool { self.tab.read_only_side().is_none() && self.draft.is_some_and(crate::draft::Draft::can_undo) }
    pub fn can_redo(&self) -> bool { self.tab.read_only_side().is_none() && self.draft.is_some_and(crate::draft::Draft::can_redo) }
    pub(super) fn intrinsic_export_disabled(&self) -> Option<&'static str> {
        if let Some(side) = self.tab.read_only_side() { side.read_only() }
        else if self.snapshot.image().is_some() { Some("Images are read-only") }
        else if self.tab.retrieved.is_some() { Some("Retrieved sources are read-only") }
        else if self.snapshot.source_meta().is_binary() { Some("Binary files are read-only") }
        else if self.snapshot.source_meta().is_lossy() { Some("Lossy text is read-only") }
        else { None }
    }
    /// Existing confirmed ending preference; typing never normalizes the remaining source.
    pub fn input_newline(&self) -> &'static str {
        if self.save.read.as_ref().is_some_and(|read| read.snapshot.crlf) || self.save.archive.as_ref().is_some_and(|read| read.crlf) { "\r\n" } else { "\n" }
    }
    pub fn read_only(&self) -> bool { self.read_only }
    pub fn edit_disabled(&self) -> Option<&'static str> {
        self.intrinsic_edit_disabled().or(self.undecided.then_some(recovery_work::UNDECIDED)).or(self.read_only.then_some("Read-only mode is on"))
    }
    pub(super) fn intrinsic_edit_disabled(&self) -> Option<&'static str> {
        if let Some(side) = self.tab.read_only_side() { side.read_only() }
        else if self.snapshot.image().is_some() { Some("Images are read-only") }
        else if self.tab.retrieved.is_some() { Some("Retrieved sources are read-only") }
        else if self.snapshot.source_meta().archive_read_only_reason().is_some() && !self.tab.recovered { Some("This archive entry cannot be rewritten without losing information") }
        else if self.snapshot.source_meta().is_binary() { Some("Binary files are read-only") }
        else if self.snapshot.source_meta().is_lossy() { Some("Lossy text is read-only") }
        else { None }
    }
    /// Reader source rows include the logical final empty line.
    pub fn line_count(&self) -> usize { self.snapshot.line_count() }
    pub fn visible(&self) -> Arc<crate::folds::Visible> { self.tab.visible_for(self.snapshot) }
    /// Selection coordinates can be queried without allocating its text.
    pub fn selected_range(&self) -> Option<std::ops::Range<usize>> {
        let range = self.tab.selection()?.range();
        (!range.is_empty() && range.end <= self.snapshot.len_bytes()
            && self.snapshot.floor_char_boundary(range.start) == range.start
            && self.snapshot.floor_char_boundary(range.end) == range.end).then_some(range)
    }
    pub fn line_window(&self, line: usize, from: usize, max_bytes: usize) -> Option<crate::text::TextWindow<'_>> {
        self.snapshot.line_window(line, from, max_bytes)
    }
    pub fn copy_selection(&self) -> Option<String> { self.snapshot.copy_range(self.selected_range()?) }

}

impl<'a> View<'a> {
    pub fn highlights(&self) -> Option<&'a Parsed> {
        self.tab.parsed_source.as_ref().filter(|source| source.matches(self.snapshot))?;
        self.tab.highlights.as_deref()
    }
    /// Ruby tests on this view's current text, for run controls: from the last parse, moved through later edits.
    pub fn tests(&self) -> Option<&'a crate::test_items::TabTests> {
        self.tab.tests.as_ref().filter(|tests| tests.version() == self.snapshot.key().version)
    }
    pub fn declarations(&self) -> Option<&'a lenz_content::highlight::Declarations> {
        self.tab.parsed_source.as_ref().filter(|source| source.matches(self.snapshot))?;
        self.tab.declarations.as_deref()
    }
    pub fn declarations_handle(&self) -> Option<&'a Arc<lenz_content::highlight::Declarations>> {
        self.declarations()?;
        self.tab.declarations.as_ref()
    }
    pub fn folds(&self) -> Option<&'a Arc<lenz_content::highlight::Folds>> {
        self.tab.parsed_source.as_ref().filter(|source| source.matches(self.snapshot))?;
        self.tab.folds.as_ref()
    }
    pub fn fold_at(&self, line: usize) -> Option<(lenz_content::highlight::Fold, bool)> {
        let fold = self.folds()?.starting(line)?;
        Some((fold, self.tab.collapsed.get(line) == Some(fold.kind)))
    }
    pub fn tokens(&self) -> Option<&'a Arc<crate::decor::Tokens>> {
        self.tab.decor_source.as_ref().filter(|source| source.matches(self.snapshot))?;
        let (version, tokens) = self.tab.tokens.as_ref()?;
        (*version == self.snapshot.key().version).then_some(tokens)
    }
    pub fn rendering(&self) -> Option<Rendering<'a>> {
        (self.snapshot.language() == Some(Language::Markdown)).then_some(())?;
        let current = self.tab.preview_source.as_ref().is_some_and(|source| source.matches(self.snapshot));
        Some(match &self.tab.preview {
            _ if self.tab.markdown_source => Rendering::Source,
            Some(Ok(preview)) if current => Rendering::Preview(preview),
            Some(Err(_)) if current => Rendering::Source,
            // The edited version's preview is being made: the last one shown stands in (its positions carried by
            // `preview_byte`), never one of a version made after it.
            _ => match &self.tab.held {
                Some(held) => Rendering::Preview(&held.preview),
                None => Rendering::Pending,
            },
        })
    }
    /// Whether the preview shown is of the version shown (`false` while an edited version's preview is made and
    /// the last one stands in).
    pub fn preview_current(&self) -> bool {
        matches!(self.tab.preview, Some(Ok(_))) && self.tab.preview_source.as_ref().is_some_and(|source| source.matches(self.snapshot))
    }
    /// A source byte of the shown preview's version, carried through the edits made since to the current text.
    pub fn preview_byte(&self, byte: usize) -> usize {
        let byte = match &self.tab.held {
            Some(held) if !self.preview_current() => held.carry(byte),
            _ => byte,
        };
        self.snapshot.floor_char_boundary(byte)
    }
    /// Syntax and semantic style at a line-relative source byte; no full-line span list is built.
    pub fn style_at(&self, line: usize, byte: usize) -> (Option<lenz_content::highlight::Capture>, u8) {
        let parsed = self.highlights();
        let tokens = self.tokens().map_or(&[][..], |tokens| tokens.line(line));
        if parsed.is_none() && self.tab.held_highlights.is_none() && self.tab.held_tokens.is_none() && tokens.is_empty() { return (None, 0); }
        let Some(range) = self.snapshot.line_range(line).filter(|range| byte < range.len()) else { return (None, 0) };
        let syntax = parsed.and_then(|parsed| parsed.capture_at(line, byte)).or_else(|| {
            self.tab.held_highlights.as_ref()?.capture_at(range.start.checked_add(byte)?)
        });
        let token = tokens.get(tokens.partition_point(|token| token.end as usize <= byte))
            .filter(|token| token.start as usize <= byte);
        let held = self.tab.held_tokens.as_ref().and_then(|held| held.capture_at(range.start + byte));
        token.map_or((held.or(syntax), 0), |token| (token.capture.or(syntax), token.mods))
    }
}

impl<'a> View<'a> {
    /// A line-relative hover identifier; names clipped by the 4 KiB inspection window are omitted.
    pub fn linkable(&self, line: usize, byte: usize) -> Option<std::ops::Range<usize>> {
        let source = self.snapshot.line_range(line)?;
        let at = source.start.checked_add(byte)?;
        if at >= source.end || self.snapshot.floor_char_boundary(at) != at { return None; }
        let from = self.snapshot.floor_char_boundary(at.saturating_sub(2048).max(source.start));
        let end = self.snapshot.floor_char_boundary(from.saturating_add(4096).min(source.end));
        let text = self.snapshot.copy_range(from..end)?;
        let word = crate::document::identifier(&text, at - from)?;
        if (word.start == 0 && from > source.start) || (word.end == text.len() && end < source.end) { return None; }
        let word = from + word.start - source.start..from + word.end - source.start;
        use lenz_content::highlight::Capture as C;
        let quiet = self.highlights().and_then(|parsed| parsed.capture_at(line, word.start))
            .is_some_and(|capture| matches!(capture, C::Keyword | C::String | C::Escape | C::Comment | C::DocComment | C::Number | C::ConstantBuiltin));
        if !quiet { return Some(word); }
        // A dbt model's `ref('orders')` names a file, although in a string.
        dbt_work::linked(&text, at - from, self.snapshot.language()).map(|name| from + name.start - source.start..from + name.end - source.start)
    }
}

impl<'a> View<'a> {
    fn layout_query<T>(&self, cols: Option<usize>, mut query: impl FnMut(&mut crate::layout::Cache) -> crate::layout::Query<T>) -> crate::layout::Query<T> {
        use crate::layout::Query;
        let mut cache = self.tab.layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.configure(self.snapshot, cols, self.inlay_hints());
        let mut budget = crate::projection::WINDOW_WORK;
        for _ in 0..64 {
            match query(&mut cache) {
                Query::Pending(work) => {
                    if budget < crate::projection::MIN_WORK { return Query::Pending(work); }
                    let Some(delta) = work.clone().run(self.snapshot, budget, || true) else { return Query::Pending(work) };
                    budget = budget.saturating_sub(delta.work().max(crate::projection::MIN_WORK));
                    cache.apply(delta);
                }
                ready => return ready,
            }
        }
        query(&mut cache)
    }

    pub fn layout_row(&self, line: usize, index: usize, cols: Option<usize>) -> crate::layout::Query<Option<crate::layout::Row>> {
        self.layout_query(cols, |cache| cache.row(self.snapshot, line, index, 32))
    }

    pub fn layout_last(&self, line: usize, cols: Option<usize>) -> crate::layout::Query<Option<crate::layout::Row>> {
        self.layout_query(cols, |cache| cache.last(self.snapshot, line))
    }

    pub fn layout_position(&self, source: usize, cols: Option<usize>) -> crate::layout::Query<Option<crate::layout::Position>> {
        self.layout_query(cols, |cache| cache.position(self.snapshot, self.snapshot.line_of(source), source))
    }

    /// A projection cursor at or before the global display byte, within one bounded raw window.
    pub fn layout_cursor(&self, line: usize, display: usize, cols: Option<usize>) -> crate::layout::Query<Option<crate::projection::Cursor>> {
        self.layout_query(cols, |cache| cache.cursor(self.snapshot, line, display))
    }

    pub fn layout_byte_at(&self, row: &crate::layout::Row, column: usize, cols: Option<usize>) -> crate::layout::Query<Option<usize>> {
        self.layout_query(cols, |cache| cache.byte_at(self.snapshot, row, column))
    }

    pub fn layout_rows(&self, count: usize, cols: Option<usize>) -> crate::layout::Rows {
        use crate::layout::{Query, Rows};
        let visible = self.visible();
        let count = count.min(4096);
        let mut out = Vec::with_capacity(count);
        let query = self.layout_query(cols, |cache| {
            out.clear();
            let (mut line, mut index) = (self.tab.top_line(), if cols.is_some() { self.tab.top_row() } else { 0 });
            while out.len() < count {
                match cache.row(self.snapshot, line, index, count - out.len()) {
                    Query::Ready(Some(row)) => {
                        let last = row.last;
                        out.push(row);
                        if !last { index += 1; continue; }
                    }
                    Query::Ready(None) => {}
                    Query::Pending(work) => {
                        if let Some(prefix) = cache.prefix(self.snapshot, line, index) { out.push(prefix); }
                        return Query::Pending(work);
                    }
                }
                let next = visible.step(line, 1);
                if next == line { break; }
                line = next; index = 0;
            }
            Query::Ready(())
        });
        Rows { rows: out, pending: match query { Query::Pending(work) => Some(work), Query::Ready(()) => None } }
    }

    pub fn layout_sticky(&self, max: usize, cols: Option<usize>) -> crate::layout::Query<Arc<[crate::tabs::StickyLine]>> {
        use crate::layout::Query;
        let Some(declarations) = self.declarations().filter(|_| max > 0) else { return Query::Ready(Arc::from([])) };
        let shown = self.layout_rows(max.saturating_add(1), cols);
        if let Some(work) = shown.pending { return Query::Pending(work); }
        let row_of = |line: u32| shown.rows.iter().position(|row| row.line as u32 >= line).map_or(u32::MAX, |at| at as u32);
        Query::Ready(declarations.sticky_rows(u32::try_from(self.tab.top_line()).unwrap_or(u32::MAX), self.tab.top_row() > 0, max, row_of)
            .into_iter().map(|line| crate::tabs::StickyLine { line: line.line as usize, row: line.row as usize })
            .filter(|line| line.line < self.line_count()).collect())
    }

    pub fn layout_step(&self, from: (usize, usize), delta: isize, cols: usize) -> crate::layout::Query<(usize, usize)> {
        let visible = self.visible();
        self.layout_query(Some(cols), |cache| cache.step(self.snapshot, &visible, from, delta))
    }

    pub fn inlay_hints(&self) -> Option<&Arc<crate::decor::Hints>> {
        self.tab.decor_source.as_ref().filter(|source| source.matches(self.snapshot))?;
        let (version, hints) = self.tab.hints.as_ref()?;
        (*version == self.snapshot.key().version).then_some(hints)
    }

    pub fn display_start(&self, line: usize) -> Option<crate::projection::Cursor> {
        crate::projection::Cursor::start(self.snapshot, line, self.inlay_hints().cloned())
    }

    pub fn display_window(&self, cursor: &mut crate::projection::Cursor, work_bytes: usize) -> Option<crate::projection::Window> {
        if !cursor.matches(self.snapshot, self.inlay_hints()) { return None; }
        cursor.window(self.snapshot, work_bytes)
    }
}

impl State {
    fn layout_view(&self, request: &crate::layout::Request) -> Option<View<'_>> {
        self.presentation_view(request.tab).filter(|view| request.work.matches(view.snapshot(), self.wrap_cols(view.tab()), view.inlay_hints()))
            .or_else(|| self.view(request.tab).filter(|view| request.work.matches(view.snapshot(), self.wrap_cols(view.tab()), view.inlay_hints())))
    }
    fn projection_view(&self, request: &crate::projection::Request) -> Option<View<'_>> {
        self.presentation_view(request.tab).filter(|view| request.cursor.matches(view.snapshot(), view.inlay_hints()))
            .or_else(|| self.view(request.tab).filter(|view| request.cursor.matches(view.snapshot(), view.inlay_hints())))
    }
}

impl State {
    /// Tab `id`'s file status against HEAD; none for a saved version or a retrieved source.
    pub fn tab_status(&self, id: TabId) -> Option<lenz_content::branches::FileStatus> {
        let tab = self.tabs.iter().find(|tab| tab.id == id).filter(|t| t.is_file())?;
        self.git_status.as_ref()?.of(tab.canonical.as_deref().unwrap_or(&tab.source))
    }
    /// An explorer row's file status against HEAD (an untracked folder's too).
    pub fn row_status(&self, row: &project::TreeRow) -> Option<lenz_content::branches::FileStatus> {
        self.git_status.as_ref()?.of(&self.project.as_ref()?.root().join(&*row.path))
    }
    /// How an explorer row's name is coloured (see [`project::NameTone`]); untracked and ignored only in Git.
    pub fn row_tone(&self, row: &project::TreeRow) -> project::NameTone {
        use project::NameTone;
        if self.row_problem_count(row) > 0 { return NameTone::Problem; }
        let status = self.git_status.as_ref().zip(self.project.as_ref()).filter(|_| !std::path::Path::new(&*row.path).is_absolute());
        if let Some((status, project)) = status {
            let path = project.root().join(&*row.path);
            if status.of(&path) == Some(lenz_content::branches::FileStatus::Untracked) { return NameTone::Untracked; }
            if status.ignored(&path) { return NameTone::Ignored; }
        }
        if row.hidden() { NameTone::Hidden } else { NameTone::Normal }
    }
    /// Whether an explorer row's file has unsaved changes in a tab.
    pub fn row_dirty(&self, row: &project::TreeRow) -> bool {
        if self.archive_tree.is_virtual(&row.path) {
            return self.tabs.iter().filter(|tab| tab.read_only_side().is_none() && self.tab_dirty(tab.id)).any(|tab|
                std::iter::once(tab.source.as_path()).chain(tab.canonical.as_deref()).any(|path|
                    crate::archive::Location::from_uri(path).is_some_and(|location| crate::archive_tree::row_contains_source(row, &location))));
        }
        let Some(path) = self.project.as_ref().filter(|_| row.dir.is_none()).map(|p| p.root().join(&*row.path)) else { return false };
        self.tabs.iter().filter(|tab| tab.read_only_side().is_none() && self.tab_dirty(tab.id)).any(|tab|
            tab.source == path || tab.canonical.as_deref() == Some(&path)
                || std::iter::once(tab.source.as_path()).chain(tab.canonical.as_deref()).any(|source|
                    crate::archive::Location::from_uri(source).is_some_and(|location| location.container == path)))
    }
    /// Unsaved content is independent of repository status and remains visible for inactive tabs.
    pub fn tab_dirty(&self, id: TabId) -> bool {
        self.tabs.iter().find(|tab| tab.id == id).and_then(|tab| self.sources.buffers.get(&tab.buffer?))
            .and_then(|entry| entry.draft.as_ref()).is_some_and(crate::draft::Draft::dirty)
    }
    pub fn view(&self, id: TabId) -> Option<View<'_>> {
        let tab = self.tabs.iter().find(|tab| tab.id == id)?;
        let buffer = tab.buffer?;
        let entry = self.sources.buffers.get(&buffer)?;
        let snapshot = entry.snapshot.as_ref()?;
        if !tab.loaded { return None; }
        Some(self.view_of_snapshot(tab, entry, snapshot))
    }
    /// The same editing guards for an inactive retained buffer or a validated reload candidate.
    fn view_of_snapshot<'a>(&'a self, tab: &'a Tab, entry: &'a CurrentSource, snapshot: &'a Arc<crate::text::TextSnapshot>) -> View<'a> {
        let undecided = !self.undecided_recovery.is_empty() && tab.is_file()
            && self.undecided_recovery.iter().any(|path| *path == tab.source || tab.canonical.as_deref() == Some(path.as_path()));
        View { snapshot, tab, read_only: entry.read_only, draft: entry.draft.as_ref(), save: &entry.save, undecided }
    }

    fn admit_current(&mut self, id: TabId, doc: &Arc<Document>, stamp: Option<Stamp>) -> Vec<TabId> {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else { return Vec::new() };
        let previous_buffer = self.sources.aliases.get(tab.canonical.as_deref().unwrap_or(&tab.source)).copied().or(tab.buffer);
        let previous = previous_buffer.and_then(|id| self.sources.buffers.get(&id)?.snapshot.clone());
        let positions: Vec<_> = self.tabs.iter().filter(|t| t.loaded && t.id != id && t.buffer.is_some() && t.buffer == previous_buffer)
            .map(|t| (t.id, self.location(t))).collect();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else { return Vec::new() };
        let buffer = self.sources.admit(tab.canonical.as_deref().unwrap_or(&tab.source), tab.buffer, doc, stamp);
        tab.buffer = Some(buffer);
        let Some(snapshot) = self.sources.buffers.get(&buffer).and_then(|source| source.snapshot.clone()) else { return Vec::new() };
        if previous.as_ref().is_some_and(|previous| Arc::ptr_eq(previous, &snapshot)) { return Vec::new(); }
        let mut changed = Vec::new();
        for tab in &mut self.tabs {
            if tab.buffer != Some(buffer) || !tab.loaded || tab.id == id { continue; }
            let Some((_, at)) = positions.iter().find(|(id, _)| *id == tab.id) else { continue };
            tab.stamp = stamp;
            tab.new_content();
            tab.restore_to(at, &snapshot);
            changed.push(tab.id);
        }
        changed
    }

    fn source(&self, id: TabId) -> Option<&Arc<crate::text::TextSnapshot>> { Some(self.view(id)?.snapshot) }
    /// The text of the file in `tab`, also behind another tab while it has edits: what is on disk is older than that.
    #[cfg(feature = "ai")]
    fn retained(&self, tab: &Tab) -> Option<&Arc<crate::text::TextSnapshot>> {
        let entry = self.sources.buffers.get(&tab.buffer?)?;
        entry.snapshot.as_ref().filter(|_| tab.loaded || entry.pinned())
    }
    /// The host app's view of the session (`None`: Lenz Code's own).
    pub fn host(&self) -> Option<&crate::host::Host> { self.host.as_ref() }
    /// Whether the host hides command `id` from menus and keys.
    pub fn hidden(&self, id: CommandId) -> bool {
        (id.is_ai() && !self.ai_on()) || (id == CommandId::AiFeatures && !AI) || self.host.as_ref().is_some_and(|h| h.hides(id))
            || self.host.as_ref().is_some_and(|h| h.has_agents()) && self.no_terminal_for(id)
            || (id == CommandId::LanguageTools && self.plain()) || (id == CommandId::InstallMissing && self.tool_offer().is_none())
            || matches!(id, CommandId::AttachToDebugger | CommandId::ImportRunConfigurations) && self.project.is_some() && !self.has_ruby()
            || id.is_dbt() && !self.has_dbt()
    }
    /// Whether a host with agents hides a terminal command: it has their panel and no shells of the user's. An agent that
    /// still runs when AI Features go off moves to the Terminal panel, whose commands then show until it is closed.
    fn no_terminal_for(&self, id: CommandId) -> bool {
        use crate::terminal::Panel;
        id.group() == crate::actions::CommandGroup::Terminal && match id {
            CommandId::NewTerminal | CommandId::SendSelectionToTerminal | CommandId::PasteTerminalPath => true,
            CommandId::ShowTerminal | CommandId::FocusTerminal | CommandId::TallerTerminal | CommandId::ShorterTerminal => self.terminal.tabs().iter().all(|t| t.panel == Panel::Agents),
            _ => !self.ai_on() && self.terminal.tabs().is_empty(),
        }
    }
    /// Whether the project has Ruby in it; what works for Ruby alone shows only then.
    pub fn has_ruby(&self) -> bool { self.found.has(&crate::run_config::ruby::GROUP) }
    /// Whether AI shows and runs at all: a build that has it, whose AI Features setting is on. Off, every AI command is hidden
    /// and refused, and no tab, mark or status item of Claude Code's shows.
    pub fn ai_on(&self) -> bool { AI && self.settings.ai_features }
    /// Whether Lenz Code's own status items and start text stay hidden for the host's.
    pub fn plain(&self) -> bool { self.host.as_ref().is_some_and(|h| h.plain) }
    /// The `duckdb_executable` setting: the DuckDB CLI to run instead of the one on `PATH`.
    pub fn duckdb_executable(&self) -> Option<&Path> { self.settings.duckdb_executable.as_deref() }
    /// Whether Lenz Code's explorer can show: a folder or library is open and no host draws its own panel there.
    pub fn shows_explorer(&self) -> bool { self.has_tree() && !self.host.as_ref().is_some_and(|h| h.panel) }
    /// The range of `tab` its host marks (the running statement).
    pub fn host_mark(&self, tab: &Tab) -> Option<std::ops::Range<usize>> {
        self.host_mark.as_ref().filter(|(path, _)| *path == tab.source).map(|(_, range)| range.clone())
    }
    /// Whether the host warns about the file `tab` shows: its title, and the host's status item while it is active,
    /// take the error colour.
    pub fn host_warned(&self, tab: &Tab) -> bool { self.host_warn.contains(&tab.source) }
    /// Whether the host warns about the active tab's file.
    pub fn host_warns_active(&self) -> bool { self.active().is_some_and(|t| self.host_warned(t)) }
    /// The host's run control last clicked: how many were clicked so far (a host acts on each count once), its file and
    /// its 0-based line.
    pub fn host_run_click(&self) -> Option<(u64, &Path, usize)> {
        self.host_run_click.as_ref().map(|(n, path, line)| (*n, path.as_path(), *line))
    }
    /// The host's action last chosen in Search Everywhere: how many were chosen so far (a host acts on each count once),
    /// and its place in what the host gave.
    pub fn host_action(&self) -> Option<(u64, usize)> { self.host_action }
    /// What the host says at the ends of `tab`'s lines, by line.
    pub fn host_notes(&self, tab: &Tab) -> &[crate::host::HostNote] {
        if self.host_notes.is_empty() { return &[]; }
        self.host_notes.get(&tab.source).map_or(&[], Vec::as_slice)
    }

    /// What the host says at the end of `line`.
    pub fn host_note(&self, tab: &Tab, line: usize) -> Option<&crate::host::HostNote> {
        let notes = self.host_notes(tab);
        notes.get(notes.binary_search_by_key(&line, |n| n.line).ok()?)
    }

    /// Tab `id`'s run controls from the host, when it supplied any for its file.
    pub(crate) fn host_runs(&self, id: TabId) -> Option<&[crate::host::HostRun]> {
        let tab = self.tabs.iter().find(|t| t.id == id)?;
        self.host_runs.get(&tab.source).map(Vec::as_slice)
    }
    /// Tab `id`'s SQL context from the host (`None`: no host, or none supplied for its file).
    fn host_sql(&self, id: TabId) -> Option<&HostSql> {
        let tab = self.tabs.iter().find(|t| t.id == id)?;
        self.host_sql.get(&tab.source)
    }
    fn location(&self, tab: &Tab) -> Location { tab.location(self.source(tab.id).map(Arc::as_ref)) }

    fn current(&self) -> Option<Arc<crate::text::TextSnapshot>> {
        Some(self.view(self.active?)?.snapshot().clone())
    }

    pub fn navigation(&self) -> Option<&crate::navigation::Search> { self.navigation.as_ref() }
    /// How much of the project the declaration index covers.
    pub fn index_coverage(&self) -> index::Coverage {
        self.index.coverage()
    }
    /// The bottom panel's results, when a search ran.
    /// The results the panel shows; none while it is hidden.
    pub fn results(&self) -> Option<&Results> {
        self.results.as_ref().filter(|r| !r.hidden)
    }
    /// The browsing root, its discovery coverage, tree and finder.
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }
    /// The project's bookmarks, recent files and recent locations.
    pub fn places(&self) -> &crate::places::Places {
        &self.places
    }
    /// List `list`'s places matching `query` (fuzzy on the path, or a plain match in the line's text), in the list's
    /// order. Recent files lead with the file left last, the open one second.
    pub fn place_rows(&self, list: PlaceList, query: &str) -> Vec<PlaceRow> {
        let rel = |p: &Path| crate::archive::Location::from_uri(p).map_or_else(|| self.project.as_ref().and_then(|pr| pr.relative(p)).map_or_else(|| p.display().to_string(), |r| r.to_string()), |location| location.display_path());
        let mark = |m: &crate::places::Mark, place: Place| {
            let key = m.mnemonic.map_or_else(|| "·".to_string(), String::from);
            let label = match list {
                PlaceList::Bookmarks => format!("{key}  {}:{}", rel(&m.source), m.line + 1),
                _ => format!("{}:{}", rel(&m.source), m.line + 1),
            };
            let moved = if m.moved { "  (moved?)" } else { "" };
            PlaceRow { place, label, detail: format!("{}{moved}", m.anchor.trim()), missing: self.missing.contains(&*m.source) }
        };
        let rows: Vec<PlaceRow> = match list {
            PlaceList::Bookmarks => self.places().bookmarks().iter().map(|m| mark(m, Place::Bookmark(m.source.to_path_buf(), m.line))).collect(),
            PlaceList::RecentLocations => self.places.recent_locations().iter().map(|m| mark(m, Place::Location(m.source.to_path_buf(), m.line))).collect(),
            PlaceList::RecentFiles => {
                let current = self.active().filter(|t| t.is_file()).map(|t| t.source.clone());
                let mut files: Vec<PathBuf> = self.places.recent_files().iter().filter(|p| Some(*p) != current.as_ref()).cloned().collect();
                if let Some(c) = current {
                    files.insert(files.len().min(1), c);
                }
                files
                    .into_iter()
                    .map(|p| {
                        let r = rel(&p);
                        let (dir, name) = r.rsplit_once('/').map_or((String::new(), r.clone()), |(d, n)| (d.to_string(), n.to_string()));
                        PlaceRow { missing: self.missing.contains(&p), place: Place::File(p), label: name, detail: dir }
                    })
                    .collect()
            }
        };
        if query.is_empty() {
            return rows;
        }
        let q = query.to_lowercase();
        rows.into_iter().filter(|r| lenz_content::fuzzy::score(query, &format!("{}/{}", r.detail, r.label)).is_some() || r.label.to_lowercase().contains(&q) || r.detail.to_lowercase().contains(&q)).collect()
    }
    /// Recently opened roots, most recent first.
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }
    /// The start screen: Open File…, Open Folder…, the recent folders, then the files recently opened without a
    /// folder; empty once a file or folder is open
    /// (or opening); split panes show it in the first. Adapters resolve a chosen row by its index here at use time.
    pub fn start_items(&self) -> Vec<StartItem> {
        if self.has_tree() || !self.tabs.is_empty() || self.loading.is_some() {
            return Vec::new();
        }
        [CommandId::OpenFolder, CommandId::OpenFolderInProjectTab, CommandId::Open, CommandId::NewDocument].into_iter().map(StartItem::Command).chain(self.recent.iter().cloned().map(StartItem::RecentFolder))
            .chain(self.recent_alone.iter().cloned().map(StartItem::RecentFile)).collect()
    }
    /// The start item the keys have chosen (Up/Down move it, Enter runs it), within the items there are.
    pub fn start_selected(&self) -> usize {
        self.start_selected.min(self.recent.len() + self.recent_alone.len() + 3)
    }
    /// The tree lists each folder's folders before its files.
    pub fn folders_first(&self) -> bool {
        self.settings.folders_first
    }
    /// Cached project and library rows, with stable identities shared by both explorers.
    pub fn tree_rows(&self) -> impl DoubleEndedIterator<Item = &project::TreeRow> + Clone {
        self.project.as_ref().map_or(&[][..], |p| p.rows()).iter().chain(self.libraries.rows()).chain(self.archive_tree.rows().iter())
    }
    pub fn has_tree(&self) -> bool { self.project.is_some() || !self.libraries.rows().is_empty() || !self.archive_tree.rows().is_empty() }
    pub fn archive_tree(&self) -> &crate::archive_tree::Tree { &self.archive_tree }
    /// Changes when navigation asks the adapters to reveal the active library file.
    pub fn tree_revision(&self) -> u64 { self.tree_revision }
    /// The explorer row the session asked the adapters to show and select, and its ticket:
    /// adapters apply it when the ticket changes, after any revision reset.
    pub fn tree_reveal(&self) -> Option<(Arc<str>, u64)> { self.tree_reveal.clone() }
    /// Always Select Opened File's row to select (the active file's), and its ticket: a newer ticket asks again. The
    /// explorer stays hidden if it is.
    pub fn tree_follow(&self) -> Option<(Arc<str>, u64)> { self.tree_follow.clone() }
    pub fn active_in_tree(&self) -> Option<Arc<str>> {
        let t = self.active()?;
        if self.archive_tree.contains_source(&t.source) { return Some(t.source.to_string_lossy().as_ref().into()); }
        if self.libraries.contains(&t.source) { return Some(t.source.to_string_lossy().as_ref().into()); }
        let p = self.project.as_ref()?;
        p.relative(&t.source).filter(|rel| p.has_file(rel))
    }
    /// Every tab, of both panes, in order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }
    /// Pane `pane`'s tabs, in order.
    pub fn pane_tabs(&self, pane: u8) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |t| t.pane == pane)
    }
    /// The focused pane's shown tab.
    pub fn active(&self) -> Option<&Tab> {
        let id = self.active?;
        self.tabs.iter().find(|t| t.id == id)
    }
    /// The tab pane `pane` shows.
    pub fn shown(&self, pane: u8) -> Option<&Tab> {
        let id = if pane == self.focused { self.active } else { self.other }?;
        self.tabs.iter().find(|t| t.id == id)
    }
    pub fn focused_pane(&self) -> u8 {
        self.focused
    }
    /// How the file panel is split, if it is.
    pub fn split(&self) -> Option<Split> {
        self.settings.split
    }
    pub fn explorer(&self) -> &crate::workspace::Explorer { &self.explorer }
    pub fn explorer_search(&self) -> &ExplorerSearch { &self.explorer_search }
    pub fn workspace_revision(&self) -> u64 { self.workspace_revision }

    pub fn layout(&self) -> Layout {
        self.settings.layout
    }
    /// The side of the window the agents' panel stands at, and its columns. None: it shares the bottom, or does not show.
    pub fn agent_dock(&self) -> Option<(crate::terminal::Side, usize)> {
        use crate::terminal::{BOTH_COLUMNS, Panel, Side};
        let (side, window) = (self.agent_side(), self.terminal.columns);
        if side == Side::Bottom || window < BOTH_COLUMNS || !self.terminal.view(Panel::Agents).shown() { return None; }
        let share = self.settings.layout.agent_permille.map_or(window / 3, |k| (window * k as usize + 500) / 1000);
        Some((side, crate::terminal::side_columns(share, window)))
    }
    /// Where the agents' panel stands: where the user moved it, else at the right, or where the host has its room.
    pub fn agent_side(&self) -> crate::terminal::Side {
        #[cfg(all(feature = "ai", unix))]
        let host = self.host.as_ref().and_then(|h| h.agents.as_ref()).map(|a| a.side);
        #[cfg(not(all(feature = "ai", unix)))]
        let host = None;
        self.settings.layout.agent_side.or(host).unwrap_or_default()
    }
    /// The share of the window to remember for an agents' panel of `columns` at a side.
    pub fn agent_share(&self, columns: usize) -> Option<u32> {
        let window = self.terminal.columns;
        (window >= crate::terminal::BOTH_COLUMNS).then(|| ((crate::terminal::side_columns(columns, window) * 1000 + window / 2) / window) as u32)
    }
    /// The share one step wider or narrower than the agents' panel is at its side.
    pub fn agent_step(&self, wider: bool) -> Option<u32> {
        let (_, columns) = self.agent_dock()?;
        self.agent_share(if wider { columns + 4 } else { columns - 4 })
    }
    /// Which panels of terminals show at the bottom: side by side, or the one used last in a narrow or low window.
    pub fn bottom_panels(&self, tall: bool) -> [bool; 3] {
        use crate::terminal::Panel;
        // The Run tab of a debugged program shows in the Debug window, not here.
        let run = self.terminal.view(Panel::Run).shown() && !self.run_hosted();
        if self.agent_dock().is_some() { return [self.terminal.view(Panel::Shells).shown(), false, run]; }
        let both = tall && self.terminal.columns >= crate::terminal::BOTH_COLUMNS;
        Panel::ALL.map(|panel| self.terminal.visible(panel, both) && (panel != Panel::Run || run))
    }

    pub fn annotation_cols(&self, tab: &Tab) -> usize {
        if tab.annotation_cols() == 0 { 0 } else { self.layout().annotation_cols() }
    }
    /// The active view's Ruby tests ([`View::tests`]).
    pub fn tests(&self) -> Option<&crate::test_items::TabTests> {
        self.view(self.active?)?.tests()
    }
    /// Syntax spans for the active document's version, when ready.
    pub fn highlights(&self) -> Option<&Parsed> {
        self.view(self.active?)?.highlights()
    }
    /// How the active Markdown file is shown (`None`: not Markdown). A preview that cannot be made shows the
    /// source, and a notice says why.
    pub fn rendering(&self) -> Option<Rendering<'_>> {
        self.view(self.active?)?.rendering()
    }
    /// The active view's authoritative source, without requesting analysis.
    pub fn current_source(&self) -> Option<&Arc<crate::text::TextSnapshot>> {
        Some(self.view(self.active?)?.snapshot)
    }
    /// The language server's text of the active document is the one shown. A target in a draft it does not have yet is refused.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn current_source_synced_for_test(&self) -> bool {
        self.current_source().is_some_and(|source| self.semantics.desired().get(source.source()).is_some_and(|doc| doc.version() == source.key().version))
    }
    pub fn loading(&self) -> Option<&Path> {
        self.loading.as_deref()
    }
    /// The file loading for at least [`LOADING_QUIET`] (`None`: none, or not yet).
    pub fn slow_loading(&self) -> Option<&Path> {
        let since = self.loading_since?;
        self.loading.as_deref().filter(|_| self.semantics.now().duration_since(since) >= LOADING_QUIET)
    }
    /// The active tab's selected source text (`None` for a caret or no selection).
    pub fn selected_text(&self) -> Option<String> {
        self.view(self.active?)?.copy_selection()
    }

    pub fn selection(&self) -> Option<Selection> {
        self.active()?.selection()
    }
    pub fn top_line(&self) -> usize {
        self.active().map_or(0, |t| t.top_line)
    }
    pub fn column(&self) -> usize {
        self.active().map_or(0, |t| t.column)
    }
    pub fn can_back(&self) -> bool {
        self.history.can_back()
    }
    pub fn can_forward(&self) -> bool {
        self.history.can_forward()
    }
    /// What to say now: the active document's encoding, loss and large-file notices, its availability, then
    /// messages.
    pub fn notices(&self) -> Vec<String> {
        let tab = self.active();
        let doc = self.current().map(|snapshot| snapshot.notices()).unwrap_or_default();
        let gone = tab.and_then(|t| Some((t.unavailable.as_ref()?, t.loaded))).map(|(e, shown)| match shown {
            true => format!("Unavailable: {e}; showing the last loaded content"),
            false => format!("Unavailable: {e}"),
        });
        let approximate = tab.filter(|t| t.approximate).map(|_| "Approximate position: the surrounding text changed".to_string());
        let changing = tab.filter(|t| t.changing > 0).map(|_| "Changing on disk: showing the last confirmed content".to_string());
        let conflict = tab.filter(|t| t.stale_on_disk).map(|_| "File changed on disk: the draft and undo history are retained. Resolve External Change… compares the file on disk, your draft and the confirmed baseline; Reload replaces the draft.".to_string());
        // A file outside the browsing root (a definition in a dependency): say where it comes from.
        // Source a language server returned: from where, and whether that server session still runs.
        let retrieved = tab.and_then(|t| t.retrieved.as_ref()).map(|v| match self.semantics.has_session(v.session) {
            true => format!("Read-only source retrieved from {} ({})", v.provider, v.uri),
            false => format!("Read-only source retrieved from {}; its server session has ended ({})", v.provider, v.uri),
        });
        // Outside the browsing root, or a dependency inside it (node_modules, a project's virtualenv): its origin.
        let origin = tab.filter(|t| t.is_file() && crate::archive::Location::from_uri(&t.source).is_none()).zip(self.project.as_ref()).and_then(|(t, p)| {
            let language = self.source(t.id).map_or(t.language.flatten(), |d| d.language());
            let origin = semantics::provider::origin(&t.source, language);
            let inside = t.source.starts_with(p.root());
            // A host without a project's folder has no outside.
            (!inside && !self.plain() || origin != semantics::provider::OUTSIDE).then(|| format!("Source from {origin}"))
        });
        let read_only = tab.and_then(|t| self.view(t.id)).and_then(|view| view.edit_disabled().map(str::to_owned));
        let saving = tab.and_then(|t| self.view(t.id)).and_then(|v| v.save_status().message().map(str::to_owned));
        let preview = tab.and_then(|t| t.preview.as_ref()?.as_ref().err()).filter(|_| self.rendering().is_some()).map(|e| format!("Markdown preview unavailable: {e}; showing the source"));
        let comparison = self.comparison.as_ref().map(|c| match (c.kind(), c.failure(), c.pending()) {
            (ComparisonKind::Marked, Some(why), _) => format!("Change comparison failed: {why}"),
            (ComparisonKind::Marked, None, true) => format!("Comparing with {}…",c.baseline_label()),
            (ComparisonKind::Marked, None, false) => format!("Change comparison against {} (snapshot): {} changed blocks; shared editable draft",c.baseline_label(),c.changes().len()),
            (ComparisonKind::Saved, Some(why), _) => format!("Saved comparison failed: {why}"),
            (ComparisonKind::Saved, None, true) => "Comparing with last saved version…".into(),
            (ComparisonKind::Saved, None, false) => format!("Saved comparison: {} changed blocks{}; last saved is read-only", c.changes().len(), if c.line_endings_differ() { "; line endings differ" } else { "" }),
            (ComparisonKind::Conflict, Some(why), _) => format!("External change comparison failed: {why}"),
            (ComparisonKind::Conflict, None, true) => "Comparing the file on disk with your draft…".into(),
            (ComparisonKind::Conflict, None, false) => format!("External change comparison: {} changed blocks{}; disk and confirmed baseline are read-only", c.changes().len(), if c.line_endings_differ() { "; line endings differ" } else { "" }),
        });
        // The status line shows the last notice: a file changed under the draft outranks transient messages.
        doc.into_iter().chain(comparison).chain(gone).chain(changing).chain(approximate).chain(retrieved).chain(origin).chain(preview).chain(self.messages.iter().cloned()).chain(read_only).chain(saving).chain(conflict).collect()
    }
    pub fn palette(&self) -> &Arc<Palette> {
        &self.palette
    }
    /// The semantic provider for the active document and what it is doing; `None` when its language has none.
    pub fn provider(&self) -> Option<ProviderView> {
        // Source a language server returned is not a document any server holds.
        let tab = self.active()?;
        if !tab.is_file() {
            return None;
        }
        match self.current_source() {
            Some(d) => self.semantics.view_source(d.source_meta(), d.is_large()),
            // Its text is still loading (a few milliseconds when switching files): from its path, so the status
            // bar does not blink.
            None if crate::archive::Location::from_uri(&tab.source).is_none() => self.semantics.view_at(&tab.source, Self::tab_language(tab), false),
            None => None,
        }
    }
    /// A tab's language as last loaded, else as its path suggests.
    fn tab_language(tab: &Tab) -> Option<Language> {
        tab.language.unwrap_or_else(|| highlight::detect(&tab.source, ""))
    }
    /// The branches starred in this repository's Git Branches popup, by full name.
    pub fn favorite_branches(&self) -> std::collections::BTreeSet<String> {
        let key = self.repo.as_ref().map(crate::branches::Repo::common_dir);
        key.and_then(|k| self.settings.favorite_branches.get(&k).cloned()).unwrap_or_default()
    }
    /// The open project's own editing preferences (`None`: no folder is open).
    pub fn project_preferences(&self) -> Option<ProjectPreferences> {
        let root = self.project.as_ref()?.root();
        Some(self.settings.projects.get(root).copied().unwrap_or_default())
    }
    /// The active file's SQL dialect: its own choice, then its open project's default, else unset (`None`: no file
    /// is open). Taken from the settings file only; never from the document's text or a database.
    pub fn sql_dialect(&self) -> Option<crate::sql_dialect::Selection> {
        self.sql_dialect_for(self.active()?)
    }
    fn sql_dialect_for(&self, tab: &Tab) -> Option<crate::sql_dialect::Selection> {
        // A host's files take only the dialect it supplies; Lenz Code's per-file and project choices do not apply.
        if self.host.is_some() { return Some(crate::sql_dialect::Selection::resolve(self.host_sql(tab.id).and_then(|h| h.dialect), None)); }
        let file = if tab.is_file() { self.settings.sql_dialects.get(&tab.source).copied() } else { None };
        let project = self.project.as_ref().filter(|p| tab.source.starts_with(p.root())).and(self.project_preferences());
        Some(crate::sql_dialect::Selection::resolve(file, project.and_then(|p| p.sql_dialect)))
    }
    /// The active SQL file's dialect for a status bar (`None`: the file is not SQL). An unset dialect stays visible.
    pub fn sql_dialect_label(&self) -> Option<String> {
        let language = match self.current_source() { Some(d) => d.language(), None => Self::tab_language(self.active()?) };
        if language != Some(Language::Sql) { return None; }
        self.sql_dialect().map(|s| format!("SQL: {}", s.status()))
    }
    /// This file's own choice (`None`: it follows the project default).
    pub(crate) fn sql_dialect_override(&self) -> Option<crate::sql_dialect::Dialect> {
        let tab = self.active()?;
        if tab.is_file() { self.settings.sql_dialects.get(&tab.source).copied() } else { None }
    }
    fn project_provider(&self) -> Option<(usize, PathBuf)> {
        let (provider, Some(Some(root))) = self.semantics.resolved_source(self.current_source()?.source_meta())? else { return None };
        Some((provider, root))
    }
    /// The active file is outside its language server's build, which checks it for syntax only (JDT LS).
    pub fn outside_build(&self) -> Option<&semantics::Outside> {
        self.semantics.outside_build(self.current_source()?.source())
    }
    /// Compact status shown before paths and other notices so setup failures remain visible.
    pub fn language_server_label(&self) -> String {
        let open = self.current_source().is_some() || self.active().is_some_and(Tab::is_file);
        self.provider().map_or_else(|| if open { "LSP unsupported" } else { "LSP no file" }.to_owned(), |v| v.status_label())
    }
    pub fn server_runtime(&self) -> Option<&semantics::runtime::Runtime> { self.server_runtime.as_ref() }
    /// Tab `tab`'s path in the project, with `/` separators.
    #[cfg(feature = "ai")]
    fn project_file_of(&self, tab: TabId) -> Option<String> {
        canvas_work::project_file(self.project.as_ref()?.root(), &self.tabs.iter().find(|t| t.id == tab)?.source)
    }
    /// What a Walkthrough or a canvas shows in tab `tab`'s lines. Adapters ask once a frame for each pane.
    #[cfg(feature = "ai")]
    pub fn agent_marks(&self, tab: TabId) -> crate::agent_marks::AgentMarks {
        use crate::agent::canvas::hues;
        let mut marks = crate::agent_marks::AgentMarks::default();
        let Some((view, walk)) = self.told_in(tab) else { return marks };
        let p = self.palette();
        marks.ground = hues::lit(p, p.bg);
        marks.pointer = hues::pointer(p, marks.ground);
        let Some(file) = self.project_file_of(tab) else { return marks };
        if walk {
            marks.walk = crate::agent::walk::file_walk(view, &file);
            if !marks.walk.is_empty() && let Some(shown) = self.presentation_view(tab).map(|view| view.visible()) { marks.walk = marks.walk.folded(|line| shown.shown(line)); }
        }
        marks.step = view.place(view.at()).filter(|(at, ..)| *at == file).map(|(_, line, _)| line.saturating_sub(1) as usize);
        marks.chips = view.chips(&file).into_iter().map(|chip| {
            let line = (chip.line as usize).saturating_sub(1);
            let (fill, fg) = hues::value(p, if marks.lit(line) { marks.ground } else { p.bg }, chip.changed);
            crate::agent_marks::ValueChip { line, lead: crate::agent_marks::lead(chip.from_run), text: chip.text, fill, fg, quiet: hues::quiet(p, fill) }
        }).collect();
        marks
    }
    #[cfg(not(feature = "ai"))]
    pub fn agent_marks(&self, _: TabId) -> crate::agent_marks::AgentMarks { crate::agent_marks::AgentMarks::default() }
    /// Every language server of this session and its state.
    pub fn servers(&self) -> Vec<ProviderView> {
        self.semantics.views()
    }
    /// What the reader is asking a provider, while it waits (Escape cancels).
    /// The occurrences of the name at the caret, while they are about the active document as it is and the caret
    /// is on one of them.
    pub fn occurrences(&self) -> Option<&Occurrences> {
        let (o, t, caret) = (self.occurrences.as_ref()?, self.active()?, self.selection()?.head);
        let current = t.source == o.path && self.semantics.can_ask(o.session) && self.view(t.id).is_some_and(|v| o.source.matches(v.snapshot()));
        (current && o.ranges.iter().any(|(r, _)| r.start <= caret && caret <= r.end)).then_some(o)
    }

    /// The commit an annotation opened, while its tab is open.
    pub fn commit_popup(&self) -> Option<&crate::blame::CommitPopup> {
        self.commit.as_ref().filter(|c| self.tabs.iter().any(|t| t.id == c.tab))
    }

    /// The documentation to show, while it is about the active tab's document as it is.
    pub fn documentation(&self) -> Option<&Documentation> {
        let d = self.documentation.as_ref()?;
        let shown = [self.active, self.other].contains(&Some(d.tab));
        let t = self.tabs.iter().find(|t| t.id == d.tab)?;
        let current = if d.debug { self.execution_point().is_some() } else { d.session.is_none_or(|s| self.semantics.can_ask(s)) };
        (shown && current && self.view(t.id).is_some_and(|v| d.source.matches(v.snapshot()))).then_some(d)
    }

    /// Whether resting the pointer on a name shows its documentation.
    /// Whether long lines wrap (the setting; see [`State::wrap_cols`] for a tab).
    pub fn soft_wrap(&self) -> bool {
        self.settings.soft_wrap
    }
    /// Whether each pane pins the enclosing declarations at its top (the setting).
    pub fn sticky_scroll(&self) -> bool {
        self.settings.sticky_scroll
    }
    /// Whether each pane shows its breadcrumb bar (the setting).
    pub fn breadcrumbs(&self) -> bool {
        self.settings.breadcrumbs
    }
    /// Setting `id`'s state, for the menus (`None`: `id` is not one of these settings).
    pub(crate) fn setting(&self, id: CommandId) -> Option<bool> {
        match id {
            CommandId::ShowTerminal => Some(self.terminal.view(crate::terminal::Panel::Shells).shown()),
            CommandId::ShowAgentPanel => Some(self.terminal.view(crate::terminal::Panel::Agents).shown()),
            CommandId::AgentPanelLeft | CommandId::AgentPanelRight | CommandId::AgentPanelBottom => crate::actions::agent_side(id).map(|side| self.agent_side() == side),
            CommandId::ToggleResults => Some(self.results().is_some()),
            CommandId::CsvTable => Some(self.active().is_some_and(|tab| tab.csv.is_some())),
            CommandId::CsvHeader => self.active().and_then(|tab| tab.csv.as_ref()).map(|csv| csv.header),
            CommandId::PersistentIndex => Some(self.settings.persistent_index),
            CommandId::ExcludeRubyTooling => self.project_provider().map(|(_, root)| self.semantics.settings().ruby_tooling_excluded(&root)),
            CommandId::InlayTypes => Some(self.settings.inlay_types),
            CommandId::InlayParameters => Some(self.settings.inlay_parameters),
            CommandId::SemanticHighlighting => Some(self.settings.semantic_highlighting),
            CommandId::SoftWrap => Some(self.settings.soft_wrap),
            CommandId::RelativeLineNumbers => Some(self.settings.relative_line_numbers),
            CommandId::VimMode => Some(self.settings.vim_enabled),
            CommandId::StickyScroll => Some(self.settings.sticky_scroll),
            CommandId::Breadcrumbs => Some(self.settings.breadcrumbs),
            CommandId::ToolWindowBar => Some(self.settings.tool_window_bar),
            CommandId::HierarchyMarkers => Some(self.settings.hierarchy_markers),
            CommandId::DocumentationOnHover => Some(self.settings.documentation_on_hover),
            CommandId::AutoCompletion => Some(self.settings.auto_completion),
            CommandId::FileIcons => Some(self.settings.file_icons),
            CommandId::Animations => Some(self.animations()),
            CommandId::CanvasSheet => Some(self.settings.canvas_sheet),
            CommandId::AnnotateBlame => Some(self.active().is_some_and(|t| t.annotating())),
            CommandId::InlineBlame => Some(self.settings.inline_blame),
            CommandId::AiFeatures => Some(self.settings.ai_features),
            CommandId::AlwaysSelectOpenedFile => Some(self.settings.always_select_opened_file),
            CommandId::MacWordMotion => Some(self.settings.mac_word_motion),
            CommandId::SaveOnLeave => Some(self.settings.save_on_leave),
            CommandId::NameLetterSearch => Some(self.settings.name_letter_search),
            CommandId::OpenDiffOnMismatch => Some(self.settings.open_test_difference),
            CommandId::ShowFailedTestsOnly => Some(self.failed_tests_only()),
            CommandId::StopOnExceptions => Some(self.settings.debug_exceptions),
            CommandId::InlineValues => Some(self.settings.inline_values),
            CommandId::FocusOnBreakpoint => Some(self.settings.focus_on_breakpoint),
            CommandId::MuteBreakpoints => Some(self.breakpoints_muted),
            CommandId::ShowRunWindow => Some(self.bottom_panels(true)[crate::terminal::Panel::Run as usize]),
            CommandId::ShowDebugWindow => Some(self.debug_window_shown()),
            CommandId::RankNearbyFiles => Some(self.settings.rank_nearby_files),
            CommandId::IndentTabs | CommandId::IndentTwoSpaces | CommandId::IndentFourSpaces | CommandId::IndentInherit => {
                let indent = self.project_preferences()?.indent;
                Some(indent == match id { CommandId::IndentTabs => Some(Indent::Tabs), CommandId::IndentTwoSpaces => Some(Indent::Spaces(2)), CommandId::IndentFourSpaces => Some(Indent::Spaces(4)), _ => None })
            }
            CommandId::FormatOnSave => Some(self.project_preferences()?.format_on_save),
            CommandId::SqlDialectFollowProject | CommandId::SqlDialectPostgreSql | CommandId::SqlDialectDuckDb | CommandId::SqlDialectSqlite => {
                self.active().filter(|t| t.is_file())?;
                let file = self.sql_dialect_override();
                Some(match id {
                    CommandId::SqlDialectPostgreSql => file == Some(crate::sql_dialect::Dialect::PostgreSql),
                    CommandId::SqlDialectDuckDb => file == Some(crate::sql_dialect::Dialect::DuckDb),
                    CommandId::SqlDialectSqlite => file == Some(crate::sql_dialect::Dialect::Sqlite),
                    _ => file.is_none(),
                })
            }
            CommandId::ProjectSqlDialectPostgreSql | CommandId::ProjectSqlDialectDuckDb | CommandId::ProjectSqlDialectSqlite | CommandId::ProjectSqlDialectUnset => {
                let dialect = self.project_preferences()?.sql_dialect;
                Some(match id {
                    CommandId::ProjectSqlDialectPostgreSql => dialect == Some(crate::sql_dialect::Dialect::PostgreSql),
                    CommandId::ProjectSqlDialectDuckDb => dialect == Some(crate::sql_dialect::Dialect::DuckDb),
                    CommandId::ProjectSqlDialectSqlite => dialect == Some(crate::sql_dialect::Dialect::Sqlite),
                    _ => dialect.is_none(),
                })
            }
            _ => None,
        }
    }
    /// Whether type hints are shown (the setting).
    pub fn inlay_types(&self) -> bool {
        self.settings.inlay_types
    }
    /// Whether parameter-name hints are shown (the setting).
    pub fn inlay_parameters(&self) -> bool {
        self.settings.inlay_parameters
    }
    /// Whether semantic tokens colour names (the setting).
    pub fn semantic_highlighting(&self) -> bool {
        self.settings.semantic_highlighting
    }
    /// Pane `pane`'s breadcrumbs (`None` while they are off or the pane shows nothing).
    pub fn breadcrumbs_for(&self, pane: u8) -> Option<Breadcrumbs> {
        let tab = self.shown(pane).filter(|_| self.settings.breadcrumbs)?;
        Some(crate::breadcrumbs::build(tab, self.view(tab.id).as_ref(), self.project.as_ref()))
    }
    /// What is inside crumb `crumb` of pane `pane`'s bar.
    pub fn siblings(&self, pane: u8, crumb: usize) -> Vec<Sibling> {
        let (Some(bar), Some(tab)) = (self.breadcrumbs_for(pane), self.shown(pane)) else { return Vec::new() };
        crate::breadcrumbs::inside(&bar, crumb, tab, self.view(tab.id).as_ref(), self.project.as_ref(), &self.archive_tree)
    }
    /// Whether parses should find declarations (sticky scroll or breadcrumbs is on).
    fn wants_declarations(&self) -> bool {
        self.settings.sticky_scroll || self.settings.breadcrumbs
    }

    /// The adapter's current text viewport, in its own columns and rows.
    pub fn text_size(&self, pane: u8) -> Option<(usize, usize)> { self.text_size.get(pane as usize).copied() }

    /// Pane `pane`'s scrollbar in shown rows and the marks on its track; `None` unless it shows source text with a
    /// known size (not an image picture, a CSV table or a Markdown preview).
    pub fn scrollbar(&self, pane: u8) -> Option<(lenz_content::scrollbar::Scrollbar, Vec<lenz_content::scrollbar::Mark>)> {
        use lenz_content::scrollbar::{Mark, MarkKind, Scrollbar};
        let tab = self.shown(pane)?;
        let view = self.view(tab.id)?;
        let snapshot = view.snapshot();
        if self.csv(tab.id).is_some() || (snapshot.image().is_some() && !tab.image_source)
            || matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return None; }
        let rows = self.text_size(pane)?.1;
        let visible = view.visible();
        let at = |line: usize, kind, target| Mark { row: visible.rows_between(0, line) as f64, rows: 1.0, kind, target };
        let mut marks = Vec::new();
        if let Some(found) = self.diagnostics(tab.id) {
            for d in &found.items {
                let kind = match d.severity { crate::semantics::diagnostics::Severity::Error => MarkKind::Error, crate::semantics::diagnostics::Severity::Warning => MarkKind::Warning, _ => continue };
                let line = snapshot.line_of(d.range.start);
                marks.push(at(line, kind, line));
            }
        }
        if let Some(find) = tab.find() {
            for (i, (line, _)) in find.matches().iter().enumerate() {
                marks.push(at(*line, if find.current() == Some(i) { MarkKind::FindCurrent } else { MarkKind::Find }, *line));
            }
        }
        if let Some(markers) = self.markers(tab.id) {
            for (range, change) in markers.blocks() {
                let kind = match change { crate::markers::LineChange::Added => MarkKind::Added, crate::markers::LineChange::Modified => MarkKind::Modified };
                marks.push(Mark { rows: visible.rows_between(range.start, range.end) as f64, ..at(range.start, kind, range.start) });
            }
            for line in markers.deletions() { marks.push(Mark { rows: 0.0, ..at(line, MarkKind::Deleted, line) }); }
        }
        for m in self.places().bookmarks().iter().filter(|m| *m.source == *tab.source || tab.canonical.as_deref() == Some(&*m.source)) {
            marks.push(at(m.line, MarkKind::Bookmark, m.line));
        }
        if let Some(selection) = tab.selection() {
            let line = snapshot.line_of(selection.head);
            marks.push(at(line, MarkKind::Caret, line));
        }
        let bar = Scrollbar { total: (visible.rows_between(0, visible.last()) + 1) as f64, top: visible.rows_between(0, tab.top_line()) as f64, visible: rows as f64 };
        Some((bar, marks))
    }

    /// The columns `tab`'s lines wrap at: `None` when wrap is off, the width is not known yet, or the tab shows a
    /// large file, an image or a Markdown preview.
    pub fn wrap_cols(&self, tab: &Tab) -> Option<usize> {
        let cols = self.text_size.get(tab.pane as usize).map_or(0, |s| s.0);
        let doc = self.source(tab.id)?;
        let text = !doc.is_large() && (doc.image().is_none() || tab.image_source) && !matches!(self.view(tab.id).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending));
        (self.settings.soft_wrap && cols > 0 && text).then_some(cols)
    }

    pub fn documentation_on_hover(&self) -> bool {
        self.settings.documentation_on_hover
    }
    /// Whether a stopped program's values show beside the lines that name them (Show Values Inline).
    /// How many stops asked to bring Lenz forward (Bring Lenz Forward on Breakpoint): an adapter raises its window,
    /// or rings, when this grows.
    pub fn debug_attention(&self) -> u64 { self.debug_attention }

    /// Bring Lenz Forward on Breakpoint is on.
    pub fn focus_on_breakpoint(&self) -> bool { self.settings.focus_on_breakpoint }
    /// Whether the tool window buttons stand at the window's left edge (Tool Window Bar).
    pub fn tool_window_bar(&self) -> bool { self.settings.tool_window_bar }

    pub fn inline_values(&self) -> bool {
        self.settings.inline_values
    }
    /// Whether resting the pointer on a name asks about it: for documentation, or for its value while the program
    /// is stopped in the debugger.
    pub fn hover_asks(&self) -> bool {
        self.settings.documentation_on_hover || self.debugger_stopped()
    }
    /// Whether the program is stopped in the debugger, its frame's values readable.
    pub fn debugger_stopped(&self) -> bool {
        self.execution_point().is_some()
    }

    /// Whether files show their file-type icons (the setting; a terminal may override it at startup).
    /// Whether a canvas moves when it shows another of its states.
    pub fn animations(&self) -> bool { self.animates && self.settings.animations }
    /// Whether canvases show as Sheet (their code beside the agent's notes), else as Lines.
    pub fn canvas_sheet(&self) -> bool { self.settings.canvas_sheet }
    pub fn file_icons(&self) -> bool {
        self.settings.file_icons
    }

    pub fn asking(&self) -> Option<String> {
        let Some(a) = self.asking.as_ref() else { return self.formatting.as_ref().map(|f| format!("{}…", f.status())) };
        let what = match a.ask {
            Ask::Definition => "Finding the definition",
            Ask::Peek => "Peeking at the definition",
            Ask::Implementation => "Finding implementations",
            Ask::TypeDefinition => "Finding the type definition",
            Ask::CallHierarchy(_) => "Finding the call hierarchy",
            Ask::TypeHierarchy(_) => "Finding the type hierarchy",
            Ask::Usages => "Finding usages",
            Ask::Symbols => "Finding symbols",
            Ask::FileSymbols => "Listing the file's symbols",
            Ask::Super => "Finding supers",
            Ask::Subclasses => "Finding subclasses",
            Ask::Overrides => "Finding overriding methods",
            Ask::Frame => "Reading the library's source",
        };
        Some(match self.semantics.waiting() {
            Some(r) if r == a.request => format!("{what}: waiting for the language server to start…"),
            _ => format!("{what}…"),
        })
    }
}

pub struct Config {
    pub themes: ThemePaths,
    /// Where recent roots are kept, outside any checkout.
    pub recent: PathBuf,
    /// The reader's own settings (the tree's order), outside any checkout.
    pub settings: PathBuf,
    /// Explicit semantic provider settings, outside any checkout.
    pub providers: PathBuf,
    /// The reader's cache, outside any checkout (language servers' workspace data).
    pub cache: PathBuf,
    /// How long an unused language server stays warm.
    pub idle: std::time::Duration,
    /// The time, for idle expiry (tests drive it).
    pub clock: semantics::Clock,
    pub overrides: ThemeOverrides,
    /// The platform appearance at start.
    pub dark: bool,
}

impl Config {
    /// Shared Lenz appearance; Lenz Code's settings, providers, cache and recents stay independent.
    pub fn from_env(dark: bool) -> Self {
        let (config, state) = (code_folder(&xdg_config()), code_folder(&xdg_state()));
        Self {
            themes: ThemePaths::shared(),
            recent: state.join("recent-roots.json"),
            settings: config.join("settings.json"),
            providers: config.join("providers.json"),
            cache: code_folder(&xdg_cache()),
            idle: semantics::IDLE,
            clock: Arc::new(std::time::Instant::now),
            overrides: ThemeOverrides::shared_from_env(),
            dark,
        }
    }
}

/// A project inventory's identity: its root, walk, size, and whether that walk is complete (a rescan keeps the
/// old inventory until its walk ends; a walk's folders merge in as it goes).
type Inventory = (PathBuf, u64, usize, bool);
/// What a watched-folder set was built from: the inventory, and the tabs' folders outside it.
pub type WatchKey = (Option<Inventory>, std::collections::BTreeSet<PathBuf>);

/// Where a source opened by [`Command::OpenAt`] or a place jump goes once shown.
#[derive(Clone, Debug)]
enum Goto {
    At(lenz_content::goto::LineColumn),
    /// A mark, found again in the text as it is when shown.
    Mark(crate::places::Mark),
}

struct SemanticWait {
    tab: TabId,
    key: crate::text::SnapshotKey,
    metadata: std::sync::Weak<crate::document::SourceMeta>,
    project: u64,
    request: u64,
    offset: usize,
    question: semantics::Question,
    foreground: Option<Ask>,
}

#[derive(Clone)]
enum LayoutPurpose { Command(Command), Selection, Reveal { line: usize, byte: usize }, Band { line: usize, row: usize } }

struct LayoutIntent {
    request: crate::layout::Request, purpose: LayoutPurpose, selection: Option<Selection>, top: (usize, usize), visible: Arc<crate::folds::Visible>,
}

pub struct Session {
    /// pom.xml profiles and Lenz's Maven settings, parsed once per file version (menus ask on every frame).
    maven_files: semantics::maven::Cache<Vec<String>>,
    /// Each pom.xml's profiles and the source folders they add, parsed once per file version.
    maven_sources: semantics::maven::Cache<Vec<(String, Vec<String>)>>,
    /// Each tab's file and caret position as the status bar last drew them, kept while its text reloads.
    pub(crate) shown_position: std::cell::RefCell<std::collections::HashMap<TabId, (PathBuf, String)>>,
    /// The caret line's hierarchy marker text, kept for the tab, line and marker list it was read for (the terminal
    /// asks on every draw).
    pub(crate) hierarchy_tip: std::cell::RefCell<Option<hierarchy_marks::KeptTip>>,
    terminals: terminal_work::Terminals,
    test_runs: test_runs::TestRuns,
    launches: launches::Launches,
    text_input_enabled: bool,
    vim_group_edit: bool,
    comparison_seq: u64,
    id: crate::close::SessionId,
    external_seq: u64,
    external_pending: Option<external_work::Pending>,
    /// The external-change dialog: its captured identity and the file read behind it.
    reconcile_seq: u64,
    reconcile: Option<reconcile_work::Pending>,
    close_seq: u64,
    closing: Option<close_work::Pending>,
    closed: bool,
    last_close: Option<crate::close::Committed>,
    /// The window's project tabs as its host last reported them.
    pub(crate) projects_info: crate::projects::Info,
    /// What the last caret-only Copy or Cut took: whole lines, pasted above the caret's line when pasted back.
    pub(crate) line_clipboard: Option<String>,
    /// Where to open a chosen project, while asked (see [`crate::projects::OpenPrompt`]), and its tickets.
    pub(crate) open_prompt: Option<crate::projects::OpenPrompt>,
    pub(crate) open_project_seq: u64,
    /// A project the user chose to open in a new project tab, for the adapter's host.
    pub(crate) project_tab_request: Option<PathBuf>,
    /// Shortcut labels spelled as on macOS (see [`Session::set_mac_shortcuts`]).
    mac_shortcuts: bool,
    /// The Claude Code in Lenz's terminal.
    #[cfg(all(feature = "ai", unix))]
    companion: companion_work::Companion,
    #[cfg(feature = "ai")]
    canvas_env: canvas_work::CanvasEnv,
    state: State,
    cache: InactiveCache,
    index_cache_dir: PathBuf,
    index_cache: Option<Arc<std::sync::Mutex<crate::index_cache::Cache>>>,
    index_revision: Arc<AtomicU64>,
    index_rebuilding: bool,
    index_batch: Option<Arc<crate::index_work::Batch>>,
    index_batch_seq: u64,
    projections: crate::projection_jobs::Scheduler,
    layouts: crate::layout_jobs::Scheduler,
    layout_intents: [Option<LayoutIntent>; 2],
    /// A navigation's landing (a definition, Back/Forward) whose caret line must end below the sticky headers: kept
    /// until the tab's declarations, which make the headers, are known; any later user input gives it up.
    band_goal: Option<TabId>,
    /// Always Select Opened File: the active file it last revealed, and whether its row was selected (a library's
    /// folders may still be read).
    followed: Option<(Arc<str>, bool)>,
    native: crate::native::Reveals,
    jobs: Jobs,
    analysis: crate::analysis::Analysis,
    project_query: Option<project_search::ProjectQuery>,
    syntax_scan: Option<project_syntax::Work>,
    explorer_copy: Option<explorer_work::CopyWork>,
    explorer_clipboard: Vec<PathBuf>,
    #[cfg(any(test, feature = "test-support"))]
    skip_desktop_file_clipboard: bool,
    file_clipboard: explorer_work::ClipboardWork,
    navigation_query: Option<navigation_query::NavigationQuery>,
    save_seq: u64,
    archive_saves: archive_save_work::Saves,
    pub(crate) archive_browser: crate::archive_tree::Browser,
    /// Recoverable versions of unsaved work, offered at start and kept current off the UI thread.
    recovery: crate::recovery::Recovery,
    /// Names this session's New File identities, so another window's Untitled-1 is another document.
    recovery_token: String,
    /// The last untitled document's number (Untitled-N), and a Save As waiting for a Replace decision.
    untitled_seq: u64,
    replacing: Option<crate::save::Replacing>,
    /// The canvas files workers are reading.
    #[cfg(feature = "ai")]
    canvas_reading: Vec<canvas_files::Reading>,
    /// The file a canvas is being written to.
    canvas_saving: Option<PathBuf>,
    semantic_wait: std::collections::HashMap<semantics::Lane, SemanticWait>,
    themes: ThemeService,
    theme_preview: Option<String>,
    request: u64,
    /// Bumped whenever the active file's SQL dialect choice changes, so an earlier dialect request or result can be
    /// rejected by identity (see [`Session::sql_identity`]).
    sql_generation: u64,
    sql_work: sql_work::Work,
    inspected_change: Option<crate::markers::Inspection>,
    reverting_change: Option<(u64,crate::markers::Inspection)>,
    /// `request`, for jobs to skip work a later open or reload superseded.
    latest: Arc<AtomicU64>,
    /// The current document's version, read by syntax work to stop when superseded; and the other pane's.
    current: Arc<AtomicU64>,
    other_current: Arc<AtomicU64>,
    /// Bumped when a preview is no longer wanted (its tab shows the source): its work stops.
    renders: Arc<AtomicU64>,
    /// Each preview request's own identity with the analysis workers, so a preview shown again for a version it was
    /// already made for (a released tab shown once more) is made again rather than taken for a duplicate.
    render_seq: u64,
    versions: Arc<AtomicU64>,
    /// The tab the pending load or check is for, and whether it reloads shown content.
    pending: Option<(TabId, bool)>,
    reload_source: Option<SemanticSource>,
    checkout_sources: Vec<(crate::text::BufferId, SemanticSource)>,
    replacements: std::collections::HashMap<crate::text::BufferId, SemanticSource>,
    next_tab: u64,
    /// The current root's generation, for scans and rankings to stop when superseded.
    root_generation: Arc<AtomicU64>,
    /// The current project's generation (unchanged by rescans), for indexing to stop when the root is replaced.
    project_generation: Arc<AtomicU64>,
    /// The current finder query's sequence number.
    query_latest: Arc<AtomicU64>,
    navigation_latest: Arc<AtomicU64>,
    recent_file: PathBuf,
    scratch_dir: PathBuf,
    /// Where each project's places file is kept (`projects/` beside the recent roots).
    places_dir: PathBuf,
    places_saver: crate::places::Saver,
    /// Where the project's places are saved, once its file was read (or an unreadable one set aside): until then a
    /// save would replace them with what this session saw so far, so none is made.
    places_file: Option<PathBuf>,
    /// Bumped at each change of the places: a merge returned for an older save is not taken.
    places_seq: u64,
    /// Recent-root saves are numbered; a save older than the last one written is skipped.
    recent_saves: Arc<std::sync::Mutex<u64>>,
    recent_seq: u64,
    /// Where files opened without a folder are kept, numbered like the roots' saves.
    recent_alone_file: PathBuf,
    recent_alone_saves: Arc<std::sync::Mutex<u64>>,
    recent_alone_seq: u64,
    settings_file: PathBuf,
    settings_saves: Arc<std::sync::Mutex<u64>>,
    settings_seq: u64,
    /// The preset and overrides resolved once: labels and key dispatch share it.
    keymap: Keymap,
    installs: tools_work::Installs,
    runtime_request: u64,
    /// Numbers what a list of versions asked for; only the last one's answer is taken.
    tools_request: u64,
    restore_workspace: bool,
    /// Ended as an interruption would end it (tests): no clean-exit checkpoint.
    interrupted: bool,
    /// The home trash deletions go to (none: only a mount's own trash), and what this session put there, last last.
    trash_home: Option<PathBuf>,
    trashed: Vec<Vec<crate::trash::Trashed>>,
    /// The open folder with its links resolved, which folder trust is decided on.
    project_real: Option<PathBuf>,
    /// The home folder, for which Trust Parent Folder is never offered.
    home: Option<PathBuf>,
    watcher: Watcher,
    /// The project's folders to watch, for its root, walk and size (built once per inventory), and the tabs' folders
    /// outside them that were last added.
    watching: Option<WatchKey>,
    /// Markdown sources last switched to their preview: they open as previews again (others as source).
    previewed: std::collections::HashSet<PathBuf>,
    /// The inventory's folders as last built (off the UI thread), for tab-only changes to reuse.
    inventory_folders: Option<(Option<Inventory>, Arc<std::collections::BTreeSet<PathBuf>>)>,
    /// A project rescan is running; another one is due when it ends.
    rescanning: bool,
    rescan_again: bool,
    /// Coarse watch events stay pending through overlapping scans, so servers see the final inventory.
    rescan_changes: Change,
    /// Pre-overflow content, bounded by the declaration index; fresh indexing reads resolve these reports.
    overflow_fingerprints: std::collections::HashMap<Arc<str>, [u8; 32]>,
    refresh_seq: u64,
    /// The current search, for its job to stop when superseded.
    search_latest: Arc<AtomicU64>,
    /// Result lists the panel showed before (Previous Results returns to them), oldest first, and those stepped
    /// back from (Next Results).
    results_back: Vec<Results>,
    results_forward: Vec<Results>,
    /// Case, whole word, regular expression: the find box's and project search's options, while the reader runs.
    find_options: lenz_content::find::FindOptions,
    /// What Replace and Replace All write instead of a match, while the reader runs.
    replace_text: String,
    /// Find's replace row shows; Replace keeps each match's case shape.
    replace_open: bool,
    preserve_case: bool,
    /// Queries searched for, newest last (at most [`FIND_HISTORY`], each once), the one shown while walking it, and
    /// the text typed before the walk began.
    find_history: std::collections::VecDeque<String>,
    find_history_at: Option<usize>,
    find_history_draft: String,
    workspace_edit: workspace_edit::Work,
    find_seq: u64,
    /// Where to go once a source opened by [`Command::OpenAt`] or a place jump is shown.
    pending_goto: Option<(PathBuf, Goto)>,
    search_seq: u64,
    semantic_seq: u64,
    /// The latest Go to Definition on `this` parsing its file: an older parse stops.
    this_latest: Arc<std::sync::atomic::AtomicU64>,
    /// The documentation request: its id, and the tab, version, name and trigger it is about.
    pending_doc: Option<DocumentationRequest>,
    pending_completion: Option<completion::CompletionRequest>,
    /// The latest Markdown link work: headings for a link's fragment being suggested or followed.
    link_wait: Option<markdown_work::LinkWait>,
    link_seq: Arc<AtomicU64>,
    dbt: dbt_work::Work,
    pending_signature: Option<signature::SignatureRequest>,
    /// What the server inserts after the character just typed (a closing tag), on its way.
    pending_auto_insert: Option<auto_insert::AutoInsertRequest>,
    /// The tab whose typed character its server inserts after: asked once the command is over.
    auto_insert_due: Option<(TabId, char)>,
    pending_code_action: Option<code_action::CodeActionRequest>,
    /// The server command running for the user's pick.
    pending_command: Option<server_command::CommandWait>,
    /// Typing asked for parameter information; it is asked when the command that typed is over.
    signature_due: bool,
    /// The browsed suggestion's documentation being asked for: request, the list it is about, its row.
    pending_detail: Option<(u64, Arc<serde_json::Value>, usize)>,
    /// An accepted suggestion waiting for its imports.
    pending_resolve: Option<completion::ResolveWait>,
    doc_latest: Arc<AtomicU64>,
    /// The occurrences request: its id, and the file, version and caret it is about.
    pending_highlight: Option<HighlightRequest>,
    /// The tabs' document versions when language servers were last synchronized (0: synchronize next time).
    synced: u64,
    /// The latest hierarchy level asked for: a syntax-built level for another stops reading relations.
    hierarchy_latest: Arc<AtomicU64>,
    hierarchy_source: Option<(u64, SemanticSource)>,
    /// Per decoration kind: bumped when its setting changes, so decodes started before are dropped.
    decor_generation: [u64; 2],
    /// A memory sample is being taken.
    sampling: bool,
    /// The latest result-open or preview request; any other navigation supersedes a pending open.
    open_seq: u64,
    preview_latest: Arc<AtomicU64>,
    /// The latest preview colouring request; a parse stops once another replaces it.
    preview_parse: Arc<AtomicU64>,
    /// The snapshot being coloured for the preview (its version) and its request.
    preview_parsing: Option<(u64, u64)>,
    /// The latest selection-steps request; a parse stops once another replaces it.
    expand_latest: Arc<AtomicU64>,
    /// Steps being parsed for a tab's selection: the tab, its version, the selection and the request.
    /// Extend Selection waiting for its steps: tab, version, selection, request, and whether it scrolls to the result
    /// (not for a triple click).
    expanding: Option<(TabId, u64, Selection, u64, bool)>,
    /// The next Extend Selection comes from a triple click: it leaves the view where it was clicked.
    click_extend: bool,
    /// The last blame request made (each tab keeps the one it wants).
    blame_requests: u64,
    commit_requests: u64,
    checkout_requests: u64,
    /// The last lookup found no repository though a `.git` was there: the tick does not ask again.
    repo_git_seen: Option<PathBuf>,
    repo_requests: u64,
    /// What the running checkout does, to run again from its dialog when git refuses.
    pending_checkout: Option<crate::branches::Retry>,
    branches_requests: Arc<AtomicU64>,
    /// One repository's metadata, retained across popup dismissal; refreshed on every open.
    branches_cache: Option<(PathBuf, lenz_content::branches::Refs, Vec<lenz_content::branches::Worktree>)>,
    /// Each branch's chosen base: Lenz Diff's shared store for the user's own state, else one beside the recents.
    pub(crate) branch_bases: lenz_content::branch_bases::BranchBases,
    /// The last file-status read asked for; a running read stops when it is no longer this one.
    git_status_requests: Arc<AtomicU64>,
    git_status_running: bool,
    /// Something changed while a read ran: read again when it ends.
    git_status_again: bool,
    /// What changes when the index or HEAD may have (staging, a commit, a reset): checked on the tick.
    git_status_signal: Vec<Option<std::time::SystemTime>>,
    /// The drafts' change markers: their requests, the repository read they follow, and the rest after a keystroke.
    markers_requests: u64,
    markers_epoch: u64,
    markers_debounce: crate::markers::Debounce,
    tx: async_channel::Sender<Completion>,
    rx: async_channel::Receiver<Completion>,
}

/// Why Compare Selected cannot run yet, in words for both frontends.
const DOCUMENTATION: &str = "Documentation";
const MARK_TWO: &str = "Select two files or folders in the explorer (Ctrl+click, or Space)";

/// Lenz Diff beside `exe` (the terminal app when `terminal`), or why not, for the command `what`. Installed, it is
/// `lenz-diff`; in a Cargo build folder (marked by Cargo's `CACHEDIR.TAG` above the profile folder), where `lenz-code`
/// runs straight from `target/release`, it keeps its build name `lenz` (`lenz-tui`). Only there: installed, `lenz` is
/// the launcher.
pub(crate) fn lenz_diff(exe: &Path, terminal: bool, what: &str) -> Result<String, String> { lenz_diff_beside(exe, terminal, what, "Lenz Code") }

/// [`lenz_diff`] for the Lenz app `app` running as `exe`, which its messages name.
pub fn lenz_diff_beside(exe: &Path, terminal: bool, what: &str, app: &str) -> Result<String, String> {
    // The build name is also the Cargo package's.
    let (installed, built) = if terminal { ("lenz-diff-tui", "lenz-tui") } else { ("lenz-diff", "lenz") };
    let program = exe.with_file_name(installed);
    // On macOS its window has a bundle of its own, beside the one `exe` is in (packaging/package.sh).
    let bundled = exe.ancestors().nth(4).filter(|_| !terminal).map(|folder| folder.join("Lenz Diff.app/Contents/MacOS").join(installed));
    if let Some(found) = std::iter::once(&program).chain(&bundled).find(|program| program.is_file()) {
        return Ok(found.to_string_lossy().into_owned());
    }
    let cargo = exe.parent().and_then(Path::parent).is_some_and(|target| target.join("CACHEDIR.TAG").is_file());
    if !cargo {
        return Err(format!("{what}: Lenz Diff is not beside {app} ({}); reinstall Lenz", program.display()));
    }
    let program = exe.with_file_name(built);
    if !program.is_file() {
        return Err(format!("{what}: Lenz Diff is not beside {app} ({}); build it with `cargo build --release -p {built}`", program.display()));
    }
    Ok(program.to_string_lossy().into_owned())
}

impl Session {
    /// How many draft comparisons the shown files' change markers asked for (a test seam: they follow a rest, not a
    /// keystroke).
    #[cfg(test)]
    pub(crate) fn marker_requests(&self) -> u64 { self.markers_requests }
    pub fn native_viewport(&self, pane: u8) -> Option<NativeViewport> { NativeViewport::capture(&self.state, &self.native, pane) }
    pub fn native_context(&self, pane: u8) -> Option<u64> { self.native.context(pane) }
    pub fn native_reveal(&self, pane: u8) -> Option<&NativeReveal> { self.native.goal(pane, &self.state) }

    pub fn projection(&self, pane: u8) -> Option<&Arc<crate::projection::Batch>> {
        self.projections.ready(pane).filter(|b| projection_current(&self.state, &b.request))
    }
    pub fn new(config: Config) -> Self { Self::with_text_input(config, false) }
    /// Says that the app can animate; the terminal cannot.
    pub fn can_animate(&mut self) { self.state.animates = true; }
    /// The adapter supplies its validated native input capability once at construction.
    pub fn with_text_input(config: Config, text_input_enabled: bool) -> Self {
        // tests and other configurations keep their state apart, this store too
        let own_state = config.recent.parent().and_then(Path::parent) == Some(xdg_state().as_path());
        let branch_bases = if own_state { lenz_content::branch_bases::BranchBases::shared() }
            else { lenz_content::branch_bases::BranchBases::at(config.recent.with_file_name("branch-bases.json")) };
        let recent = read_recent(&config.recent);
        let recent_alone_file = config.recent.with_file_name("recent-files.json");
        let recent_alone = read_recent(&recent_alone_file);
        let settings = read_settings(&config.settings);
        let keymap = keymap_from_settings(&settings);
        let mut themes = ThemeService::new_deferred(config.themes, config.overrides, config.dark);
        let messages = themes.take_notices();
        // Bounded: a scan that outruns the UI waits instead of queueing the whole inventory.
        let (tx, rx) = async_channel::bounded(COMPLETIONS);
        let changes = tx.clone();
        let watcher = Watcher::new(move |c| changes.send_blocking(Completion::Changed(c)).is_ok());
        // Time passing: idle language servers stop, their memory is sampled. Ends with the session's channel.
        let ticks = tx.clone();
        let _ = std::thread::Builder::new().name("reader-tick".into()).spawn(move || {
            while !ticks.is_closed() {
                std::thread::sleep(TICK);
                if ticks.send_blocking(Completion::Semantic(semantics::Event::Tick)).is_err() {
                    return;
                }
            }
        });
        let merged = tx.clone();
        // A draft's change markers wait for it to rest, then compare once (one thread per session, like the tick's).
        let rested = tx.clone();
        // Blocking: a full inbox means a dispatch is already due, and a dropped wake would leave the markers pending.
        let markers_debounce = crate::markers::Debounce::new(move || { let _ = rested.send_blocking(Completion::MarkersDue); });
        // Recovered drafts live in the reader's own cache, outside every checkout.
        let recovery_dir = config.cache.join("recovery");
        let recovery = crate::recovery::Recovery::open(recovery_dir.clone());
        let mut session = Self {
            shown_position: Default::default(),
            hierarchy_tip: Default::default(),
            maven_files: Default::default(),
            maven_sources: Default::default(),
            terminals: terminal_work::Terminals::default(),
            test_runs: Default::default(),
            launches: Default::default(),
            text_input_enabled,
            vim_group_edit: false,
            comparison_seq: 0,
            id: crate::close::SessionId::allocate(), external_seq: 0, external_pending: None, reconcile_seq: 0, reconcile: None, close_seq: 0, closing: None, closed: false, last_close: None, projects_info: crate::projects::Info { count: 1, position: 0, layout: crate::projects::Layout::Tabs }, mac_shortcuts: false, line_clipboard: None, open_prompt: None, open_project_seq: 0, project_tab_request: None,
            #[cfg(all(feature = "ai", unix))]
            companion: Default::default(),
            #[cfg(feature = "ai")]
            canvas_env: Default::default(),
            state: State {
                host: None,
                animates: false,
                host_sql: Default::default(),
                host_mark: None,
                host_status: String::new(),
                host_warn: Vec::new(),
                host_runs: Default::default(),
                host_notes: Default::default(),
                host_run_click: None,
                host_search: Default::default(),
                host_action: None,
                host_place: None,
                start_selected: 0,
                recent_branches: Default::default(),
                terminal: crate::terminal::State::default(),
                test_results: Default::default(),
                tests_view: Default::default(),
                debug: Vec::new(),
                debug_shown: None,
                run_dialog: None,
                run_selected: None,
                breakpoints_muted: false,
                runs: Default::default(),
                found: Default::default(),
                debug_attention: 0,
                evaluate_window: None,
                breakpoints: Default::default(),
                presentation: None,
                comparison: None,
                sources: Sources::default(),
                tabs: Vec::new(),
                active: None,
                other: None,
                focused: 0,
                history: History::default(),
                loading: None,
                loading_since: None,
                messages: messages.into(),
                palette: themes.snapshot().palette,
                project: None,
            libraries: Default::default(),
            archive_tree: Default::default(),
            tree_revision: 0,
            tree_reveal: None,
            tree_follow: None,
                explorer: Default::default(), explorer_search: Default::default(), workspace_revision: 0,
                recent,
                recent_alone,
                places: Default::default(),
                missing: Default::default(),
                settings,
                vim: Default::default(),
                text_size: [(0, 0); 2],
                tools: None, offer: None, server_runtime: None, runtime_saving: None, provider_saves: 0,
                #[cfg(feature = "ai")]
                drawn: Vec::new(),
                #[cfg(feature = "ai")]
                closed_canvas: None,
                #[cfg(feature = "ai")]
                arrived: None,
                #[cfg(feature = "ai")]
                walk: None,
                results: None,
                navigation: None,
                index: DeclIndex::new(index::INDEX_BYTES),
                semantics: Semantics::new(config.providers, config.cache.clone(), config.idle, config.clock),
                asking: None,
                occurrences: None,
                documentation: None,
                completion: None,
                preview_point: None,
                signature: None,
                code_actions: None,
                formatting: None,
                sql_view: Default::default(),
                syntax_problems: Default::default(),
                merged_problems: Default::default(),
                dbt_problems: Default::default(),
                syntax_locations: Default::default(),
                snippet: None,
                commit: None,
                repo: None,
                repo_anchor: None,
                repo_answered: None,
            git_status: None,
                marker_sets: Default::default(),
                branches: None,
                branch_folders: Vec::new(),
                tree_marks: Vec::new(),
                tree_range: None,
                checkout_running: None,
                checkout_problem: None,
                trust_prompt: None,
                stash_conflicts: None,
                undecided_recovery: recovery.undecided_paths(),
            },
            cache: InactiveCache::new(INACTIVE_BYTES),
            index_cache_dir: config.cache,
            index_cache: None,
            index_revision: Arc::new(AtomicU64::new(0)),
            index_rebuilding: false,
            index_batch: None,
            index_batch_seq: 0,
            jobs: Jobs::new(),
            analysis: Default::default(),
            project_query: None,
            syntax_scan: None,
            explorer_copy: None,
            explorer_clipboard: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            skip_desktop_file_clipboard: false,
            file_clipboard: Default::default(),
            navigation_query: None,
            save_seq: 0,
            archive_saves: Default::default(),
            archive_browser: Default::default(),
            recovery,
            recovery_token: format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())),
            untitled_seq: 0, replacing: None, canvas_saving: None,
            #[cfg(feature = "ai")]
            canvas_reading: Vec::new(),
            semantic_wait: Default::default(),
            projections: Default::default(),
            layouts: Default::default(),
            layout_intents: Default::default(), band_goal: None, followed: None, native: Default::default(),
            themes,
            theme_preview: None,
            request: 0,
            sql_generation: 0,
            sql_work: Default::default(),
            inspected_change: None,
            reverting_change: None,
            latest: Arc::new(AtomicU64::new(0)),
            current: Arc::new(AtomicU64::new(0)),
            other_current: Arc::new(AtomicU64::new(0)),
            renders: Arc::new(AtomicU64::new(0)),
            render_seq: 0,
            versions: Arc::new(AtomicU64::new(0)),
            pending: None, reload_source: None, checkout_sources: Vec::new(), replacements: Default::default(),
            next_tab: 0,
            root_generation: Arc::new(AtomicU64::new(0)),
            project_generation: Arc::new(AtomicU64::new(0)),
            query_latest: Arc::new(AtomicU64::new(0)),
            navigation_latest: Arc::new(AtomicU64::new(0)),
            places_dir: config.recent.parent().map_or_else(PathBuf::new, |d| d.join("projects")),
            places_saver: crate::places::Saver::new(crate::places::DEBOUNCE, move |generation, seq, places| {
                let _ = merged.send_blocking(Completion::PlacesMerged { generation, seq, places });
            }),
            places_file: None,
            places_seq: 0,
            scratch_dir: config.recent.parent().unwrap_or(Path::new(".")).join("scratch-files"),
            recent_file: config.recent,
            recent_saves: Arc::default(),
            recent_seq: 0,
            recent_alone_file,
            recent_alone_saves: Arc::default(),
            recent_alone_seq: 0,
            settings_file: config.settings,
            settings_saves: Arc::default(),
            settings_seq: 0,
            keymap,
            installs: Default::default(),
            runtime_request: 0,
            tools_request: 0,
            restore_workspace: false,
            interrupted: false,
            trash_home: crate::trash::home_trash(),
            trashed: Vec::new(),
            project_real: None,
            home: lenz_content::dirs::home().map(PathBuf::from).filter(|h| h.is_absolute()),
            watcher,
            watching: None,
            inventory_folders: None,
            previewed: Default::default(),
            rescanning: false,
            rescan_again: false,
            rescan_changes: Change::default(),
            overflow_fingerprints: Default::default(),
            refresh_seq: 0,
            search_latest: Arc::new(AtomicU64::new(0)),
            results_back: Vec::new(),
            results_forward: Vec::new(),
            find_options: Default::default(),
            replace_text: String::new(),
            replace_open: false,
            preserve_case: false,
            find_history: Default::default(),
            find_history_at: None,
            find_history_draft: String::new(),
            workspace_edit: Default::default(),
            find_seq: 0,
            pending_goto: None,
            search_seq: 0,
            semantic_seq: 0,
            this_latest: Default::default(),
            pending_highlight: None,
            pending_doc: None,
            pending_completion: None,
            link_wait: None,
            link_seq: Default::default(),
            dbt: Default::default(),
            pending_signature: None,
            pending_auto_insert: None,
            auto_insert_due: None,
            pending_code_action: None,
            pending_command: None,
            signature_due: false,
            pending_detail: None,
            pending_resolve: None,
            doc_latest: Arc::default(),
            synced: 0,
            hierarchy_latest: Arc::default(),
            hierarchy_source: None,
            decor_generation: [0, 0],
            sampling: false,
            open_seq: 0,
            preview_latest: Arc::new(AtomicU64::new(0)),
            preview_parse: Arc::new(AtomicU64::new(0)),
            preview_parsing: None,
            expand_latest: Arc::new(AtomicU64::new(0)),
            expanding: None,
            click_extend: false,
            blame_requests: 0,
            commit_requests: 0,
            checkout_requests: 0,
            repo_git_seen: None,
            repo_requests: 0,
            pending_checkout: None,
            branches_requests: Arc::new(AtomicU64::new(0)),
            branches_cache: None,
            branch_bases,
            git_status_requests: Arc::new(AtomicU64::new(0)),
            git_status_running: false,
            git_status_again: false,
            git_status_signal: Vec::new(),
            markers_requests: 0,
            markers_epoch: 0,
            markers_debounce,
            tx,
            rx,
        };
        // The welcome screen and Open Recent Project show each recent project's branch: read off the UI thread.
        session.refresh_recent_branches();
        session
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Background results; the adapter feeds each one back through [`Session::dispatch`].
    pub fn completions(&self) -> async_channel::Receiver<Completion> {
        self.rx.clone()
    }

    /// Theme service updates; the adapter feeds each one back as [`Completion::Theme`].
    pub fn theme_updates(&self) -> async_channel::Receiver<ThemeUpdate> {
        self.themes.updates()
    }

    /// Start theme I/O after the first paint.
    pub fn start_themes(&mut self) {
        self.themes.start();
    }

    pub fn theme_entries(&self) -> &[ThemeEntry] {
        self.themes.entries()
    }

    pub fn theme_id(&self) -> String {
        self.themes.snapshot().selection.id().to_owned()
    }

    pub fn theme_source(&self) -> String {
        self.themes.snapshot().source
    }

    /// A background quit task can wait until metadata already submitted by SaveWorkspace is durable.
    pub fn workspace_saved(&self) -> std::sync::mpsc::Receiver<()> { self.places_saver.flush() }

    pub fn inactive_bytes(&self) -> usize {
        self.cache.used()
    }

    #[cfg(test)]
    fn cache_entries(&self) -> Vec<Arc<crate::text::TextSnapshot>> {
        self.cache.documents()
    }

    /// Why folding is unavailable in the active tab now.
    fn fold_unavailable(&self) -> Option<&'static str> {
        let Some(t) = self.state.active() else { return Some("No file is open") };
        let Some(doc) = self.state.source(t.id) else { return Some("No file is open") };
        if doc.image().is_some() && !t.image_source {
            return Some("Images have no folds");
        }
        if matches!(self.state.view(t.id).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) {
            return Some("The Markdown preview has no folds");
        }
        if doc.is_large() {
            return Some("Folding is off for large files");
        }
        if doc.language().is_none() {
            return Some("No folds for this file type");
        }
        self.state.view(t.id).is_none_or(|v| v.folds().is_none()).then_some("Folds are not ready yet")
    }

    /// `entries` without the commands that are hidden (a host's, and the AI commands while AI Features are off);
    /// under a host, also without a separator left first, last or doubled.
    pub(crate) fn shown_entries(&self, mut entries: Vec<MenuEntry>) -> Vec<MenuEntry> {
        if self.state.host.is_none() {
            // An AI command sits beside its neighbours without a separator of its own, so none is left over.
            entries.retain(|e| !matches!(e, MenuEntry::Command(id) if self.state.hidden(*id)));
            return entries;
        }
        let mut out: Vec<MenuEntry> = Vec::with_capacity(entries.len());
        for entry in entries {
            match entry {
                MenuEntry::Command(id) if self.state.hidden(id) => {}
                MenuEntry::Submenu(menu) if self.submenu_commands(menu).is_empty() => {}
                MenuEntry::Separator if out.last().is_none_or(|e| matches!(e, MenuEntry::Separator)) => {}
                entry => out.push(entry),
            }
        }
        if matches!(out.last(), Some(MenuEntry::Separator)) { out.pop(); }
        out
    }

    /// Whether menu group `g` holds a command the host does not hide, itself or in a group under it.
    pub(crate) fn group_shown(&self, g: crate::actions::CommandGroup) -> bool {
        let under = |mut group: crate::actions::CommandGroup| loop {
            if group == g { return true; }
            match group.parent() { Some(parent) => group = parent, None => return false }
        };
        CommandId::ALL.iter().any(|&id| !self.state.hidden(id) && under(id.group()))
    }

    /// Every command the menus offer: all of Lenz Code's, less those a host hides.
    pub fn actions(&self) -> Vec<Action> {
        CommandId::ALL.iter().filter(|&&id| !self.state.hidden(id)).map(|&id| self.menu_action(id)).collect()
    }

    /// The full command menu's rows in both adapters: every command, grouped ([`CommandId::grouped`]), less those a
    /// host hides.
    pub fn command_menu(&self) -> Vec<Action> {
        self.command_menu_ids().map(|id| self.menu_action(id)).collect()
    }

    /// The commands of [`Self::command_menu`]'s rows, without working out what each row shows.
    pub fn command_menu_ids(&self) -> impl Iterator<Item = CommandId> + '_ {
        CommandId::grouped().iter().copied().filter(|&id| !self.state.hidden(id))
    }

    fn menu_action(&self, id: CommandId) -> Action {
        Action { id, label: id.label(), disabled: self.disabled(id), on: self.on(id), shortcut: self.key_hint(id) }
    }

    /// Toggle `id`'s state for the menus (`None`: not a toggle): a setting, or a find option (the session's, which the
    /// active tab's find uses).
    fn on(&self, id: CommandId) -> Option<bool> {
        if id == CommandId::ProjectsSideBySide { return Some(self.projects_info.layout == crate::projects::Layout::SideBySide); }
        let o = self.find_options;
        match id {
            CommandId::KeymapIntelliJ => Some(self.state.settings.keymap == KeymapPreset::IntelliJ),
            CommandId::KeymapVsCode => Some(self.state.settings.keymap == KeymapPreset::VsCode),
            CommandId::ReadOnlyMode => self.state.active().and_then(|t| self.state.view(t.id())).map(|view| view.read_only()),
            CommandId::MatchCase => Some(o.case),
            CommandId::WholeWord => Some(o.word),
            CommandId::RegularExpression => Some(o.regex),
            CommandId::PreserveCase => Some(self.preserve_case),
            CommandId::ToggleReplace => Some(self.replace_open),
            CommandId::FindInSelection => Some(self.state.active().and_then(|t| t.find.as_ref()).is_some_and(|f| f.scope.is_some())),
            _ => self.state.setting(id),
        }
    }

    #[cfg(not(feature = "ai"))]
    fn canvas_disabled(&self, _: CommandId) -> Option<&'static str> { Some(NO_AI) }

    /// Without Lenz's terminal there is no Claude Code in it, and no AI Features to turn on.
    #[cfg(not(all(feature = "ai", unix)))]
    fn set_ai_features(&mut self, _: bool) -> Effect { Effect::default() }
    #[cfg(not(all(feature = "ai", unix)))]
    fn companion_disabled(&self, _: CommandId) -> Option<&'static str> { Some(NO_AI) }
    #[cfg(all(feature = "ai", not(unix)))]
    fn ask_claude_step(&mut self) -> Effect { Effect::default() }
    #[cfg(all(feature = "ai", not(unix)))]
    fn ask_label(&self) -> &'static str { CommandId::AskClaudeAboutThis.label() }
    #[cfg(not(feature = "ai"))]
    fn walk_disabled(&self, _: CommandId) -> Option<&'static str> { Some(NO_AI) }
    /// Whether a command's keys are Lenz's while the terminal has them; every other key goes to its program.
    #[cfg(not(feature = "ai"))]
    pub fn passes_terminal(&self, id: CommandId) -> bool { id.passes_terminal_focus() || self.reruns_from_terminal(id) }
    #[cfg(not(all(feature = "ai", unix)))]
    fn start_agent(&mut self, _: CommandId) -> Effect { Effect::default() }
    #[cfg(not(all(feature = "ai", unix)))]
    fn agent_used_last(&self) -> Option<crate::terminal::Id> { None }
    #[cfg(not(all(feature = "ai", unix)))]
    fn ask_claude(&mut self, _: bool) -> Effect { Effect::default() }
    #[cfg(not(all(feature = "ai", unix)))]
    fn point_agent(&mut self, _: Option<(PathBuf, (u32, u32))>) -> Effect { Effect::default() }

    /// The status bar's agent and what a click on it does; none without AI or Lenz's terminal.
    #[cfg(not(all(feature = "ai", unix)))]
    pub fn claude_status(&self) -> Option<ClaudeStatus> { None }
    #[cfg(not(all(feature = "ai", unix)))]
    pub fn claude_click(&self) -> Option<CommandId> { None }

    pub fn disabled(&self, id: CommandId) -> Option<&'static str> {
        if self.closed {return Some("This reader view is closed");}
        if !AI && (id.is_ai() || id == CommandId::AiFeatures) { return Some(NO_AI); }
        if id.is_ai() && !self.state.ai_on() { return Some(AI_OFF); }
        if self.state.hidden(id) { return Some(HOST_HIDDEN); }
        if self.state.explorer.selected.as_deref().is_some_and(|path| self.state.archive_tree.is_virtual(path)) && matches!(id,
            CommandId::NewExplorerFile | CommandId::NewExplorerFolder | CommandId::RenameExplorerEntry | CommandId::MoveExplorerEntry
            | CommandId::DeleteExplorerEntry | CommandId::DeleteExplorerPermanently | CommandId::CopyExplorerEntry | CommandId::PasteExplorerEntry) {
            return Some("Archive entries support content editing; filesystem entry operations are unavailable inside an archive");
        }
        if self.state.current_source().is_some_and(|source| source.source_meta().archive().is_some()) && matches!(id,
            CommandId::OpenInEditor | CommandId::OpenWithDefaultApp | CommandId::AnnotateBlame | CommandId::FormatDocument | CommandId::OrganizeImports | CommandId::QuickFix) {
            return Some("This action requires a file on disk; the current document is an archive entry");
        }
        if self.state.active().is_some_and(|tab| tab.csv.is_some()) && matches!(id,
            CommandId::Cut | CommandId::Paste | CommandId::Delete | CommandId::SelectAll | CommandId::ExtendSelection | CommandId::ShrinkSelection | CommandId::AddCursorBelow | CommandId::AddCursorAbove | CommandId::SelectNextOccurrence | CommandId::CollapseSelections | CommandId::IndentSelection | CommandId::OutdentSelection | CommandId::ToggleComment | CommandId::MoveLinesUp | CommandId::MoveLinesDown | CommandId::DuplicateLinesUp | CommandId::DuplicateLinesDown | CommandId::DeleteLine | CommandId::Completion | CommandId::FormatDocument | CommandId::FormatSelection | CommandId::OrganizeImports | CommandId::QuickFix | CommandId::ReplaceMatch | CommandId::ReplaceAll) { return Some("Use CSV cell editing or switch to Source"); }
        if self.csv_pending() && id.project_action().is_none() && !matches!(id, CommandId::ChooseTheme | CommandId::About | CommandId::StatusDetails | CommandId::NewWindow | CommandId::LanguageServer | CommandId::ServerDetails | CommandId::CopyServerDetails | CommandId::Copy) { return Some(csv_work::PENDING_FIELD); }
        if (self.state.runtime_saving.is_some() || self.state.provider_saves > 0) && matches!(id,
            CommandId::ServerRuntime | CommandId::MavenProfiles | CommandId::IncludeInBuild | CommandId::EnableServer | CommandId::DisableServer | CommandId::WorkspaceRoot
            | CommandId::TrustProjectTools | CommandId::UntrustProjectTools | CommandId::FolderTrust
            | CommandId::RestartServer | CommandId::RebuildIndex | CommandId::ExcludeRubyTooling | CommandId::ResetProjectServerSettings) {
            return Some("Waiting for language server settings to finish saving");
        }

        let current = self.state.current();
        let open = current.is_some();
        let tabs = self.state.pane_tabs(self.state.focused).count();
        match id {
            CommandId::ShowTerminal | CommandId::ShowAgentPanel | CommandId::MoveAgentPanel | CommandId::AgentPanelLeft | CommandId::AgentPanelRight | CommandId::AgentPanelBottom
            | CommandId::WidenAgentPanel | CommandId::NarrowAgentPanel | CommandId::FocusAgent | CommandId::NewTerminal | CommandId::FocusTerminal | CommandId::FocusEditor | CommandId::SendSelectionToTerminal | CommandId::PasteTerminalPath | CommandId::CloseTerminal | CommandId::StopTerminal | CommandId::RenameTerminal | CommandId::RestartTerminal | CommandId::NextTerminal | CommandId::PreviousTerminal | CommandId::CopyTerminalSelection | CommandId::FindTerminal => self.terminal_disabled(id),

            CommandId::CsvTable | CommandId::CsvHeader | CommandId::CsvFilter | CommandId::CsvSort | CommandId::CsvClearFilter | CommandId::CsvMoveLeft | CommandId::CsvMoveRight | CommandId::CsvDropColumn | CommandId::CsvEditCell => self.csv_disabled(id),
            CommandId::RelativeLineNumbers | CommandId::InlineBlame | CommandId::AlwaysSelectOpenedFile | CommandId::MacWordMotion | CommandId::SaveOnLeave | CommandId::NameLetterSearch | CommandId::RankNearbyFiles | CommandId::VimMode | CommandId::StatusDetails | CommandId::FindFile | CommandId::SearchEverywhere | CommandId::FindSymbol | CommandId::FindAction | CommandId::Open | CommandId::OpenFolder | CommandId::ChooseTheme | CommandId::About | CommandId::AiFeatures | CommandId::NewWindow | CommandId::CloseWindow | CommandId::QuitAll => None,
            CommandId::StartClaudeCode | CommandId::StartPi | CommandId::StartAgent | CommandId::AskClaudeAboutThis | CommandId::AskClaudeAboutEntry => self.companion_disabled(id),
            CommandId::CanvasFirst | CommandId::CanvasBack | CommandId::CanvasNext | CommandId::CanvasLast | CommandId::CanvasToggleStop | CommandId::CanvasHideStop
            | CommandId::CanvasOnlyLine | CommandId::CanvasShowAll | CommandId::CanvasExpandAll | CommandId::CanvasSwitchState | CommandId::OpenCanvasCode | CommandId::GoToCanvas => self.canvas_disabled(id),
            CommandId::ShowInFiles | CommandId::ShowAsCanvas | CommandId::CloseWalkthrough | CommandId::ShowValue => self.walk_disabled(id),
            CommandId::SplitRight => (self.state.settings.split == Some(Split::Columns)).then_some("Already split side by side"),
            CommandId::SplitDown => (self.state.settings.split == Some(Split::Rows)).then_some("Already split one above the other"),
            CommandId::Unsplit | CommandId::FocusOtherPane | CommandId::EnlargeFirstPane | CommandId::EnlargeSecondPane => self.state.settings.split.is_none().then_some("The file panel is not split"),
            CommandId::WidenExplorer | CommandId::NarrowExplorer => (!self.state.shows_explorer()).then_some("No folder or library is open"),
            CommandId::TallerResults | CommandId::ShorterResults => self.state.results().is_none().then_some("No search results are shown"),
            CommandId::TallerTerminal | CommandId::ShorterTerminal => (self.state.bottom_panels(true) == [false; 3]).then_some("The terminal is hidden"),
            CommandId::MoveTabToOtherPane => match (self.state.settings.split, self.state.active) {
                (None, _) => Some("The file panel is not split"),
                (_, None) => Some("No tab is open"),
                _ => None,
            },
            CommandId::FoldersFirst | CommandId::AllByName => ((id == CommandId::FoldersFirst) == self.state.settings.folders_first).then_some("Already sorted this way"),
            CommandId::ToggleExplorer => (!self.state.shows_explorer()).then_some("No folder or library is open"),
            CommandId::LocateFile => match self.state.active() {
                None => Some("No file is open"),
                _ if self.state.active_in_tree().is_none() => Some("The file is not in the explorer"),
                _ => None,
            },
            CommandId::Back => (!self.state.can_back()).then_some("Nothing to go back to"),
            CommandId::Forward => (!self.state.can_forward()).then_some("Nothing to go forward to"),
            CommandId::ToggleBookmark | CommandId::SetBookmarkMnemonic => match self.state.active() {
                Some(t) if t.untitled() => Some(UNTITLED_NO_FILE),
                Some(t) if self.state.view(t.id).is_some() && !shows_text(&self.state, t) => Some("Bookmarks need a text view"),
                Some(t) if self.state.view(t.id).is_some() => None,
                _ => Some("No file is open"),
            },
            CommandId::ShowBookmarks | CommandId::NextBookmark | CommandId::PreviousBookmark => self.state.places.bookmarks().is_empty().then_some("No bookmarks"),
            CommandId::RecentFiles => self.state.place_rows(PlaceList::RecentFiles, "").is_empty().then_some("No recent files"),
            CommandId::RecentLocations => self.state.places.recent_locations().is_empty().then_some("No recent locations"),
            CommandId::PinTab => match self.state.active() {
                None => Some("No tab is open"),
                Some(t) if t.retained => Some("This tab is already kept open"),
                Some(_) => None,
            },
            CommandId::NextTab | CommandId::PreviousTab => (tabs < 2).then_some("Only one tab is open"),
            CommandId::Close => (tabs == 0).then_some("No tab is open"),
            CommandId::CloseAllTabs | CommandId::CloseOtherTabs | CommandId::CloseTabsLeft | CommandId::CloseTabsRight => self.bulk_close_disabled(id),
            CommandId::NewScratch | CommandId::ScratchFiles => None,
            CommandId::OpenRecent => self.state.recent.is_empty().then_some("No recent folders"),
            CommandId::ProjectReplace | CommandId::RenameSymbol | CommandId::ApplyWorkspaceEdit | CommandId::CancelWorkspaceEdit => self.workspace_disabled(id),
            CommandId::SearchProject => self.state.project.is_none().then_some("No folder is open"),
            CommandId::FindInFile | CommandId::ToggleReplace => match self.state.active() {
                _ if !open => Some("No file is open"),
                Some(t) if matches!(self.state.view(t.id).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) => Some("Find works on the source; Ctrl+Shift+V shows it"),
                Some(t) if self.state.view(t.id).map(|view| view.snapshot()).is_some_and(|d| d.image().is_some()) && !t.image_source => Some("An image has no text to find"),
                _ => None,
            },
            CommandId::NextMatch | CommandId::PreviousMatch | CommandId::CloseFind | CommandId::ListMatches => self.state.active().and_then(|t| t.find.as_ref()).is_none().then_some("No find is open"),
            CommandId::MatchCase | CommandId::WholeWord | CommandId::RegularExpression | CommandId::PreserveCase => None,
            CommandId::ReplaceMatch | CommandId::ReplaceAll => self.find_action_disabled(id),
            CommandId::FindInSelection => match self.state.active().and_then(|t| t.find.as_ref()) {
                None => Some("No find is open"),
                Some(f) if f.scope.is_none() && f.origin.is_none() => Some("Select text, then open find"),
                Some(_) => None,
            },
            CommandId::SelectAllMatches => self.select_matches_disabled(),
            CommandId::FindToEditor => self.state.active().and_then(|t| t.find.as_ref()).is_none().then_some("No find is open"),
            CommandId::FindHistoryBack | CommandId::FindHistoryForward => match self.state.active().and_then(|t| t.find.as_ref()) {
                None => Some("No find is open"),
                Some(_) if self.find_history.is_empty() => Some("No earlier searches"),
                Some(_) if id == CommandId::FindHistoryForward && self.find_history_at.is_none() => Some("Already at the newest search"),
                Some(_) => None,
            },
            CommandId::SoftWrap => match self.state.active().and_then(|t| Some((t, self.state.view(t.id).map(|view| view.snapshot())?))) {
                Some((_, d)) if d.is_large() => Some("Too large to wrap"),
                Some((t, d)) if d.image().is_some() && !t.image_source => Some("An image has no lines"),
                Some((t, _)) if matches!(self.state.view(t.id).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) => Some("The preview wraps already; Ctrl+Shift+V shows the source"),
                _ => None,
            },
            CommandId::StickyScroll | CommandId::Breadcrumbs | CommandId::ToolWindowBar | CommandId::HierarchyMarkers | CommandId::PersistentIndex => None,
            CommandId::IndentTabs | CommandId::IndentTwoSpaces | CommandId::IndentFourSpaces | CommandId::IndentInherit | CommandId::FormatOnSave => {
                self.state.project.is_none().then_some("Open a folder to choose its editing preferences")
            }
            CommandId::InspectChange | CommandId::ShowChangeDiff | CommandId::RevertChange | CommandId::CloseChange => self.change_action_disabled(id),
            CommandId::ConfigureSqlMetadata | CommandId::ConnectSqlMetadata | CommandId::RefreshSqlMetadata | CommandId::DisconnectSqlMetadata => self.sql_metadata_disabled(id),
            CommandId::EditingPreferences | CommandId::SqlDialect => self.state.current_source().is_none().then_some("No file is open"),
            CommandId::SqlDialectPostgreSql | CommandId::SqlDialectDuckDb | CommandId::SqlDialectSqlite | CommandId::SqlDialectFollowProject => match self.state.active() {
                None => Some("No file is open"),
                Some(t) if t.untitled() => Some("Save this document as a file first"),
                Some(t) if !t.is_file() => Some("Only an opened file has a SQL dialect"),
                Some(_) => None,
            },
            CommandId::ProjectSqlDialectPostgreSql | CommandId::ProjectSqlDialectDuckDb | CommandId::ProjectSqlDialectSqlite | CommandId::ProjectSqlDialectUnset => {
                self.state.project.is_none().then_some("Open a folder to choose its SQL dialect")
            }
            CommandId::RebuildIndex => if self.state.project.is_none() { Some("Open a project folder first") } else if self.index_rebuilding { Some("The project index is being cleared") } else { None },
            CommandId::FocusBreadcrumbs if !self.state.settings.breadcrumbs => Some("Breadcrumbs are off"),
            CommandId::FocusBreadcrumbs => self.state.active().is_none().then_some("No file is open"),
            CommandId::GoToLine => match self.state.active() {
                _ if !open => Some("No file is open"),
                Some(t) if matches!(self.state.view(t.id).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) => Some("Lines are in the source; Ctrl+Shift+V shows it"),
                Some(t) if self.state.view(t.id).map(|view| view.snapshot()).is_some_and(|d| d.image().is_some()) && !t.image_source => Some("An image has no lines"),
                _ => None,
            },
            CommandId::Outline => match current.as_ref() {
                None => Some("No file is open"),
                Some(d) if d.is_large() => Some("Large file: no outline"),
                Some(d) if !d.language().is_some_and(lenz_content::highlight::has_declarations) => Some("No outline for this language"),
                Some(_) => None,
            },
            CommandId::FindDeclarations => self.state.project.is_none().then_some("No folder is open"),
            CommandId::RerunSearch | CommandId::CloseResults | CommandId::ToggleResults => self.state.results.is_none().then_some("No search results"),
            CommandId::NextResult | CommandId::PreviousResult => self.state.results.as_ref().is_none_or(|r| r.hits.is_empty()).then_some("No results to step through"),
            CommandId::PreviousResults => self.results_back.is_empty().then_some("No earlier result list"),
            CommandId::NextResults => self.results_forward.is_empty().then_some("No later result list"),
            CommandId::FoldAllResults => (!self.state.results().is_some_and(|r| r.grouped() && !r.hits().is_empty())).then_some("No results to fold"),
            CommandId::StopSearch => (!self.state.results.as_ref().is_some_and(|r| r.kind == ResultsKind::Text && !r.done)).then_some("No search is running"),
            CommandId::Reload if self.state.active().and_then(Tab::read_only_side).is_some() => self.state.active().and_then(Tab::read_only_side).and_then(ComparisonSide::read_only),
            CommandId::Reload if self.state.active().is_some_and(|t| t.retrieved.is_some()) => Some("Source a language server returned cannot be reloaded; ask for the definition again"),
            CommandId::Reload if self.state.active().is_some_and(Tab::untitled) => Some(UNTITLED_NO_FILE),
            CommandId::Reload | CommandId::SelectAll => (!open).then_some("No file is open"),
            CommandId::Collapse | CommandId::Expand | CommandId::CollapseAll | CommandId::ExpandAll | CommandId::CollapseCommentsImports => self.fold_unavailable(),
            CommandId::ExtendSelection => match self.state.active() {
                Some(t) if self.state.view(t.id).map(|view| view.snapshot()).is_some_and(|d| d.image().is_some()) && !t.image_source => Some("Only text has a selection to extend"),
                Some(t) if matches!(self.state.view(t.id).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) => Some("Only text has a selection to extend"),
                Some(t) if self.state.view(t.id).is_some() => None,
                _ => Some("No file is open"),
            },
            CommandId::ShrinkSelection => match self.state.active() {
                Some(t) if t.expansion.as_ref().is_some_and(|e| e.at > 0 && Some(e.current()) == t.selection()) => None,
                _ => Some("Nothing to shrink"),
            },
            // Each arrives with its own change.
            // The shown hierarchy turns around from its own root.
            CommandId::CallHierarchyCallers | CommandId::CallHierarchyCallees if self.state.results.as_ref().and_then(|r| r.hierarchy.as_ref()).is_some_and(|h| !h.direction.is_type() && !h.direction.is_dbt()) => None,
            CommandId::TypeHierarchySupertypes | CommandId::TypeHierarchySubtypes if self.state.results.as_ref().and_then(|r| r.hierarchy.as_ref()).is_some_and(|h| h.direction.is_type()) => None,
            CommandId::DocumentationOnHover | CommandId::FileIcons | CommandId::AutoCompletion => None,
            CommandId::Animations => (!self.state.animates).then_some("The terminal has no animations"),
            CommandId::CanvasSheet => None,
            CommandId::InlayTypes | CommandId::InlayParameters | CommandId::SemanticHighlighting => None,
            CommandId::CopyExplorerName | CommandId::CopyExplorerFullPath | CommandId::CopyExplorerRelativePath => self.explorer_paths().is_empty().then_some("Highlight a file or folder in the explorer"),
            CommandId::CopyExplorerEntry => self.explorer_targets().is_empty().then_some("Highlight a file or folder in the explorer"),
            CommandId::PasteExplorerEntry => if self.explorer_copy.is_some() { Some("A file copy is running") } else if self.state.project.is_none() { Some("Open a project folder first") } else { self.explorer_clipboard.is_empty().then_some("Copy a file or folder in the explorer first") },
            CommandId::CancelExplorerCopy => self.explorer_copy.is_none().then_some("No file copy is running"),
            CommandId::ExplorerHistory => self.explorer_history_disabled(),
            CommandId::CopyPath => match self.state.active() { None => Some("No file is open"), Some(t) if t.untitled() => Some(UNTITLED_NO_FILE), Some(_) => None },
            CommandId::OpenInEditor | CommandId::OpenWithDefaultApp => self.external_tab().err(),
            CommandId::ShowCommit | CommandId::ShowCommitDiff | CommandId::CopyRevision => self.commit_target().err(),
            CommandId::GitBranches | CommandId::NewBranch | CommandId::CheckoutRevision => match &self.state.repo {
                None => Some("Not in a Git repository"),
                Some(_) if self.state.checkout_running.is_some() => Some("A checkout is running"),
                Some(_) => None,
            },
            // Whether there is a base, a commit or another worktree is said when one runs (no git here).
            CommandId::ShowLocalChanges | CommandId::CompareWithRevision | CommandId::CompareWithBase | CommandId::ShowBranchChanges | CommandId::CompareWithWorktree => {
                self.state.repo.is_none().then_some("Not in a Git repository")
            }
            CommandId::ResolveConflicts => self.state.stash_conflicts.is_none().then_some("Smart Checkout left no conflicts"),
            CommandId::NarrowAnnotations | CommandId::WidenAnnotations => {
                if self.state.active().is_none_or(|t| !t.annotating()) { Some("Annotations are off") }
                else if id == CommandId::NarrowAnnotations && self.state.layout().annotation_cols() <= 12 { Some("Annotation gutter is at its minimum width") }
                else if id == CommandId::WidenAnnotations && self.state.layout().annotation_cols() >= 80 { Some("Annotation gutter is at its maximum width") }
                else { None }
            }
            CommandId::AnnotateBlame | CommandId::CloseAnnotations => match self.state.active() {
                None => Some("No file is open"),
                // Turning annotations off always works, also once the file has gone.
                Some(t) if t.annotating() => None,
                Some(t) if let Some(why) = self.blame_refused(t) => Some(why),
                Some(t) if id == CommandId::CloseAnnotations && !t.annotating() => Some("Annotations are off"),
                Some(_) => None,
            },
            // The explorer's selection, which only the adapter knows, is checked when it asks.
            CommandId::CompareSaved => self.compare_saved_disabled(),
            CommandId::ResolveExternalChange => self.resolve_external_disabled(),
            CommandId::CloseSavedComparison => self.state.comparison.is_none().then_some("No saved comparison is open"),
            CommandId::CompareWith => (self.state.active().is_none() && self.state.project.is_none()).then_some("No file or folder is open"),
            CommandId::CompareSelected => (self.state.tree_marks.len() != 2).then_some(MARK_TWO),
            CommandId::GoToTest => match self.state.active() {
                None => Some("No file is open"),
                Some(t) if t.untitled() => Some(UNTITLED_NO_FILE),
                Some(t) if self.state.project.as_ref().and_then(|p| p.relative(&t.source)).is_none() => Some("Open the file's project folder first"),
                Some(_) => None,
            },
            CommandId::RunTestAtCaret | CommandId::RunTestsInFile | CommandId::RunTestsInDirectory | CommandId::RunExplorerTests | CommandId::RerunTests | CommandId::RerunFailedTests | CommandId::StopTestRun
            | CommandId::ShowTestDifference | CommandId::ShowTestResults | CommandId::NextTestFailure | CommandId::PreviousTestFailure
            | CommandId::RunLocalChangesTests | CommandId::RunBranchChangesTests => self.test_disabled(id),
            CommandId::DbtActions | CommandId::DbtRows | CommandId::DbtCompiled | CommandId::DbtCompare | CommandId::DbtCompareBranch | CommandId::DbtUpstream | CommandId::DbtDownstream | CommandId::DbtColumnUpstream | CommandId::DbtColumnDownstream | CommandId::DbtStop => self.dbt_disabled(id),
            CommandId::OpenDiffOnMismatch => None,
            CommandId::RunSelectedTest | CommandId::DebugSelectedTest | CommandId::GoToSelectedTest | CommandId::GoToSelectedFailure | CommandId::CopyTestFailure | CommandId::ShowFailedTestsOnly => self.test_view_disabled(id),
            CommandId::RunConfiguration | CommandId::DebugConfiguration | CommandId::RunCurrentFile | CommandId::DebugCurrentFile | CommandId::DebugTestAtCaret
            | CommandId::Relaunch | CommandId::ChooseRunConfiguration | CommandId::RunSelectedConfiguration | CommandId::DebugSelectedConfiguration
            | CommandId::StopLaunch | CommandId::EditRunConfigurations | CommandId::ChooseTools | CommandId::OpenRunConfigurationFile | CommandId::ImportRunConfigurations | CommandId::ToggleBreakpoint | CommandId::ClearBreakpoints
            | CommandId::Resume | CommandId::Pause | CommandId::StepOver | CommandId::StepInto | CommandId::StepOut | CommandId::EvaluateExpression
            | CommandId::AddWatch | CommandId::ShowDebugger | CommandId::StopOnExceptions | CommandId::InlineValues | CommandId::FocusOnBreakpoint | CommandId::MuteBreakpoints | CommandId::ViewBreakpoints | CommandId::ShowRunWindow | CommandId::ShowDebugWindow | CommandId::EditBreakpointCondition | CommandId::SetLogpoint | CommandId::SetHitCount
            | CommandId::ToggleBreakpointEnabled | CommandId::RunToCursor | CommandId::AttachToDebugger | CommandId::RemoveWatch | CommandId::CopyDebugValue | CommandId::CopyDebugName | CommandId::WatchDebugValue | CommandId::EvaluateDebugValue | CommandId::SelectThread | CommandId::ChooseDebugSession => self.launch_disabled(id),
            // Path checks only: whether a test already exists is found when the command runs.
            CommandId::CreateTest => match self.state.active() {
                None => Some("No file is open"),
                Some(t) if t.untitled() => Some(UNTITLED_NO_FILE),
                Some(t) => match self.state.project.as_ref().and_then(|p| p.relative(&t.source)) {
                    None => Some("Open the file's project folder first"),
                    Some(rel) => match crate::run_config::made(&rel) {
                        None => Some("Lenz cannot create tests for this kind of file yet"),
                        Some(crate::run_config::Made::File(_)) => crate::run_config::test_path(&rel).then_some("This file is a test"),
                        Some(crate::run_config::Made::Here(_)) => None,
                    },
                },
            },
            CommandId::CopyPathLine | CommandId::CopyReference => match self.state.active() {
                None => Some("No file is open"),
                Some(t) if t.untitled() => Some(UNTITLED_NO_FILE),
                Some(t) if !t.loaded => Some("No text to point at"),
                Some(_) => None,
            },
            CommandId::NewDocument => None,
            CommandId::NewExplorerFile | CommandId::NewExplorerFolder => self.state.project.is_none().then_some("No folder is open"),
            CommandId::RenameExplorerEntry | CommandId::MoveExplorerEntry | CommandId::DeleteExplorerEntry | CommandId::DeleteExplorerPermanently
                if self.state.project.is_none() => Some("No folder is open"),
            CommandId::RenameExplorerEntry | CommandId::MoveExplorerEntry | CommandId::DeleteExplorerEntry | CommandId::DeleteExplorerPermanently
                => match self.explorer_targets().len() {
                    0 => Some("Highlight a file or folder in the explorer"),
                    1 => None,
                    _ => (id == CommandId::RenameExplorerEntry).then_some("Rename one file or folder at a time"),
                },
            CommandId::RestoreDeleted => self.trashed.is_empty().then_some("Nothing was moved to the trash in this session"),
            CommandId::RecoverDrafts if self.recovery.offers().is_empty() => Some("No recovered drafts are offered"),
            CommandId::RecoverDrafts => self.restore_workspace.then_some(recovery_work::RESTORING),
            CommandId::SaveAs => match self.state.active() {
                None => Some("No file is open"),
                Some(tab) => self.save_as_disabled(tab.id),
            },
            CommandId::Save if self.state.active().and_then(Tab::canvas_id).is_some_and(|of| of.file().is_some()) => Some("The canvas shows its file as it is"),
            CommandId::Save if self.state.active().is_some_and(|tab| tab.untitled() || tab.is_canvas()) => self.state.active().and_then(|tab| self.save_as_disabled(tab.id)),
            CommandId::SaveWithoutFormatting => match self.state.active() {
                None => Some("No file is open"),
                Some(tab) => self.save_disabled(tab.id),
            },
            CommandId::Save | CommandId::RecheckSave | CommandId::ConfirmRecheckedSave => match self.state.active() {
                None => Some("No file is open"),
                Some(tab) if id == CommandId::Save => self.save_disabled(tab.id),
                Some(tab) => match self.state.view(tab.id) {
                    None => Some("No file is open"),
                    Some(view) if view.save_status().busy() => Some("A save operation is running"),
                    Some(view) if id == CommandId::ConfirmRecheckedSave => (!matches!(view.save_status(), crate::save::Status::Checked(crate::save::DiskMatch::Baseline | crate::save::DiskMatch::Attempted))).then_some("Recheck must match the baseline or attempted save first"),
                    Some(view) => (!view.write_path_changed() && !self.archive_requires_recheck(view.snapshot().key().buffer) && !matches!(view.save_status(), crate::save::Status::Uncertain(_) | crate::save::Status::Rejected(_) | crate::save::Status::Checked(_))).then_some("No save outcome needs rechecking"),
                },
            },
            CommandId::Undo | CommandId::Redo => match self.state.active().and_then(|tab| self.state.view(tab.id)) {
                None => Some("No file is open"),
                Some(view) if view.edit_disabled().is_some() => view.edit_disabled(),
                Some(view) if id == CommandId::Undo && !view.can_undo() => Some("Nothing to undo"),
                Some(view) if id == CommandId::Redo && !view.can_redo() => Some("Nothing to redo"),
                Some(_) => None,
            },
            CommandId::Cut | CommandId::Paste | CommandId::Delete => self.text_action_disabled(id),
            CommandId::IndentSelection | CommandId::OutdentSelection | CommandId::ToggleComment
            | CommandId::MoveLinesUp | CommandId::MoveLinesDown | CommandId::DuplicateLinesUp | CommandId::DuplicateLinesDown | CommandId::DeleteLine => self.structural_action_disabled(id),
            CommandId::AddCursorBelow | CommandId::AddCursorAbove | CommandId::SelectNextOccurrence | CommandId::CollapseSelections => self.selection_action_disabled(id),
            CommandId::ReadOnlyMode => self.state.active().and_then(|t| self.state.view(t.id)).map_or(Some("No loaded file is open"), |view| view.intrinsic_edit_disabled()),
            CommandId::Copy if self.state.active().and_then(|tab| tab.csv.as_ref()).is_some() => {
                let table = self.state.active().and_then(|tab| tab.csv.as_ref())?;
                (table.input.is_none() && (table.pending || table.row_count() == 0)).then_some("No CSV cell is selected")
            }
            CommandId::Copy => match self.state.selection() {
                _ if !open => Some("No file is open"),
                // The adapter holds a preview's selection.
                _ if matches!(self.state.rendering(), Some(Rendering::Preview(_))) => None,
                // A caret copies its line.
                Some(_) => None,
                None => Some("Nothing is selected"),
            },
            CommandId::MarkdownSource => self.preview_control(self.state.focused_pane())
                .map_or(Some("Not a Markdown file"), |control| control.disabled),
            CommandId::PreviewBeside | CommandId::ShowInSource | CommandId::FollowLink | CommandId::CopyCodeBlock => self.markdown_action_disabled(id),
            CommandId::ImageSource => match current.as_ref().and_then(|d| d.image()) {
                Some(i) if i.format == lenz_content::image::Format::Svg && i.pixels.is_ok() => None,
                Some(i) if i.format == lenz_content::image::Format::Svg => Some("This SVG cannot be rendered"),
                Some(_) => Some("A raster image has no source text"),
                None => Some("Not an image"),
            },
            CommandId::Symbols => match &self.state.project {
                None => Some("No folder is open"),
                Some(p) => self.state.semantics.symbols_unavailable(Some(p.root())),
            },
            CommandId::LanguageServer | CommandId::ServerDetails | CommandId::CopyServerDetails | CommandId::LanguageTools | CommandId::InstallMissing => None,
            CommandId::InstallServer => self.state.tool_of_file(crate::tools::Role::Server).is_none().then_some("No language server for this file"),
            CommandId::InstallDebugger => self.state.tool_of_file(crate::tools::Role::Debugger).is_none().then_some("Lenz has no debugger for this file"),
            CommandId::ExcludeRubyTooling | CommandId::ResetProjectServerSettings => match self.state.project_provider() {
                None => Some("Open a source file and wait for its language server workspace"),
                Some((p, _)) if id == CommandId::ExcludeRubyTooling && semantics::provider::PROVIDERS[p].id != "ruby-lsp" => Some("Open a Ruby source file to configure Ruby indexing"),
                Some((_, root)) if id == CommandId::ExcludeRubyTooling && root.join(".index.yml").exists() => Some("Ruby indexing is configured by this project’s .index.yml"),
                Some((p, root)) if id == CommandId::ResetProjectServerSettings && !self.state.semantics.settings().has_project(semantics::provider::PROVIDERS[p].id, &root) => Some("This project already inherits global language server settings"),
                _ => None,
            },
            CommandId::IncludeInBuild => self.maven_suggestion().is_none().then_some("This file's folder is not added by an inactive Maven profile"),
            CommandId::MavenProfiles => match self.maven_project() {
                Err(why) => Some(why),
                Ok(project) if project.available.is_empty() => Some("This project's pom.xml declares no profiles"),
                Ok(_) => None,
            },
            CommandId::ServerRuntime => if self.runtime_kind().is_some_and(|kind| self.installs.provider() == Some(kind.provider())) { Some("Waiting for the current installation to finish or stop") }
                else if self.state.provider_saves > 0 { Some("Waiting for provider settings to finish saving") }
                else if self.runtime_kind().is_none() { Some("Open a Java or Node-based language source file to choose its server runtime") } else { None },
            CommandId::RestartServer => match self.state.provider() {
                None => Some("No language server for this file"),
                Some(v) if v.status == semantics::Status::Disabled => Some("Disabled for this folder"),
                Some(v) if v.root.is_none() || v.status == semantics::Status::Queued => Some("The language server has not started"),
                Some(_) => None,
            },
            CommandId::DisableServer | CommandId::EnableServer => match (self.state.provider(), self.state.project.is_some()) {
                (None, _) => Some("No language server for this file"),
                (_, false) => Some("No folder is open"),
                (Some(v), _) if (v.status == semantics::Status::Disabled) == (id == CommandId::DisableServer) => {
                    Some(if id == CommandId::DisableServer { "Already disabled for this folder" } else { "Not disabled" })
                }
                _ => None,
            },
            CommandId::NewProjectTab | CommandId::OpenFolderInProjectTab | CommandId::CloseProjectTab | CommandId::NextProjectTab | CommandId::PreviousProjectTab | CommandId::ProjectsSideBySide => id.project_action().and_then(|action| self.project_disabled(action)),
            CommandId::FormatSelection => self.format_selection_disabled(),
            // With well-formed JSON or XML selected, Format Document formats the selection (as IntelliJ's Reformat Code
            // does); any other selection leaves it formatting the file.
            CommandId::FormatDocument if self.format_selection_routes() => None,
            CommandId::TrustProjectTools | CommandId::UntrustProjectTools | CommandId::FolderTrust => match self.folder_trust() {
                None => Some("No folder is open: open the project's folder to trust its tools"),
                Some(trust) if (trust == semantics::provider::Trust::Trusted) == (id != CommandId::UntrustProjectTools) => {
                    Some(if id == CommandId::UntrustProjectTools { "This folder's project tools are not trusted" } else { "This folder's project tools are already trusted" })
                }
                _ => None,
            },
            CommandId::Completion | CommandId::ParameterInfo | CommandId::QuickFix | CommandId::FormatDocument | CommandId::OrganizeImports if self.text_action_disabled(id).is_some() => self.text_action_disabled(id),
            CommandId::Completion if self.state.dbt_completes() || self.state.dbt_sql() => None,
            CommandId::Completion | CommandId::ParameterInfo | CommandId::FormatDocument if current.as_ref().is_some_and(|d| d.language() == Some(Language::Sql)) => self.sql_action_disabled(id),
            CommandId::OrganizeImports if current.as_ref().is_some_and(|d| d.language() == Some(Language::Sql)) => Some("SQL files have no imports to organize"),
            CommandId::Completion if self.haml_markup_available() => None,
            CommandId::OrganizeImports if current.as_ref().is_some_and(|d| crate::template::Kind::of(d.source()) == Some(crate::template::Kind::Haml)) => Some("Haml templates have no imports to organize"),
            // Markdown's suggestions are Lenz's own (link destinations), whatever server there is.
            CommandId::Completion if current.as_ref().is_some_and(|d| d.language() == Some(Language::Markdown) && !d.is_large()) => self.state.selection().is_none().then_some("Place the caret in a link's destination first"),
            CommandId::OrganizeImports if current.as_ref().is_some_and(|d| d.language() == Some(Language::Bash)) => Some("Shell scripts have no imports to organize"),
            CommandId::OrganizeImports if current.as_ref().is_some_and(|d| format_work::erb(d.source())) => Some("ERB templates have no imports to organize"),
            // Shell scripts' quick fixes are ShellCheck's, as Lenz runs it, whatever bash-language-server's state.
            CommandId::QuickFix if current.as_ref().is_some_and(|d| d.language() == Some(Language::Bash)) => match current.as_ref() {
                _ if self.state.active().is_some_and(|t| t.retrieved.is_some()) => Some("Not available in source a language server returned"),
                Some(d) if d.is_large() => Some("Large file: not checked"),
                _ if self.state.selection().is_none() => Some("Place the caret on a problem first"),
                _ => None,
            },
            // Python, shell scripts and ERB templates format through the project's own formatter, whatever their language
            // server's state.
            CommandId::OrganizeImports if current.as_ref().is_some_and(|d| d.language() == Some(Language::Json)) => Some("JSON has no imports to organize"),
            CommandId::OrganizeImports if current.as_ref().is_some_and(|d| d.language() == Some(Language::Xml)) => Some("XML has no imports to organize"),
            // A plain-text document holding JSON or XML formats as that, offline.
            CommandId::FormatDocument if current.as_deref().and_then(format_work::plain_structured).is_some() => None,
            CommandId::FormatDocument | CommandId::OrganizeImports if current.as_deref().is_some_and(format_work::project_formats) => match current.as_ref() {
                _ if self.state.active().is_some_and(|t| t.retrieved.is_some()) => Some("Not available in source a language server returned"),
                Some(d) if d.is_large() => Some("Large file: not formatted"),
                _ => None,
            },
            CommandId::NextProblem | CommandId::PreviousProblem => match self.state.active() {
                None => Some("No file is open"),
                Some(t) if self.state.diagnostics(t.id).is_none_or(|d| d.items.is_empty()) => Some("No problems are reported for the text shown"),
                Some(_) => None,
            },
            CommandId::CheckProjectSyntax => match self.state.project.as_ref().map(|p| p.coverage()) {
                None => Some("Open a project folder first"),
                Some(project::Coverage::Scanning(_)) => Some("The project file list is still being scanned"),
                Some(project::Coverage::Unavailable(_)) => Some("The project file list is unavailable"),
                Some(project::Coverage::Complete(_)) => None,
            },
            CommandId::CancelProjectSyntax => self.syntax_scan.is_none().then_some("No project syntax check is running"),
            CommandId::ToggleActivityLog | CommandId::CopyActivityLog | CommandId::ClearActivityLog => None,
            CommandId::ShowProblems => (!open && self.state.project.is_none()).then_some("No file or project is open"),
            // While stopped, Quick Documentation on a variable shows its value, with or without a language server.
            CommandId::Documentation if self.state.active().zip(self.state.selection()).is_some_and(|(t, s)| self.state.debug_name_at(t.id, s.head).is_some()) => None,
            CommandId::Definition | CommandId::PeekDefinition | CommandId::Usages | CommandId::Documentation if self.state.dbt_answers() => None,
            CommandId::Definition | CommandId::PeekDefinition | CommandId::TypeDefinition | CommandId::Implementation | CommandId::Documentation | CommandId::Completion | CommandId::ParameterInfo | CommandId::QuickFix | CommandId::FormatDocument | CommandId::OrganizeImports | CommandId::CallHierarchy | CommandId::CallHierarchyCallers | CommandId::CallHierarchyCallees | CommandId::TypeHierarchy | CommandId::TypeHierarchySupertypes | CommandId::TypeHierarchySubtypes | CommandId::Usages | CommandId::FileSymbols => match (current.as_ref(), self.state.provider()) {
                (None, _) => Some("No file is open"),
                _ if self.state.active().is_some_and(|t| t.retrieved.is_some()) => Some("Not available in source a language server returned"),
                (Some(d), _) if d.is_large() => Some("Large file: no language server"),
                (Some(d), _) if d.language() == Some(Language::Env) => Some("Environment files go to no language server: their values stay private data"),
                (_, None) => Some("No language server for this language"),
                (_, Some(v)) => match v.status {
                    semantics::Status::Missing(ref why) if why.starts_with(semantics::UNMAPPED_TEMPLATE) => Some("This template's embedded languages are not mapped (the status bar and Server Details say why)"),
                    semantics::Status::Missing(_) => Some("The language server is unavailable (see the status bar)"),
                    semantics::Status::Failed(_) => Some("The language server stopped (see the status bar)"),
                    semantics::Status::Disabled => Some("The language server is disabled for this folder"),
                    _ if self.state.selection().is_none() && !matches!(id, CommandId::FileSymbols | CommandId::FormatDocument | CommandId::OrganizeImports) => Some("Place the caret on a name first"),
                    // Known once it has started; until then the request waits for it, as a definition does.
                    _ if !v.supports.is_empty() && id == CommandId::Implementation && !v.offers(semantics::Question::Implementation) => Some("The language server does not offer implementations"),
                    _ if !v.supports.is_empty() && id == CommandId::TypeDefinition && !v.offers(semantics::Question::TypeDefinition) => Some("The language server does not offer type definitions"),
                    _ if !v.supports.is_empty() && id == CommandId::Documentation && !v.offers(semantics::Question::Hover) => Some("The language server does not offer documentation"),
                    _ if !v.supports.is_empty() && id == CommandId::Completion && !v.offers(semantics::Question::Completion) => Some("The language server does not offer completion"),
                    _ if !v.supports.is_empty() && id == CommandId::ParameterInfo && !v.offers(semantics::Question::SignatureHelp) => Some("The language server does not offer parameter information"),
                    _ if !v.supports.is_empty() && id == CommandId::QuickFix && !v.offers(semantics::Question::CodeAction) => Some("The language server does not offer quick fixes"),
                    _ if !v.supports.is_empty() && id == CommandId::FormatDocument && !v.offers(semantics::Question::Formatting) => Some("The language server does not offer formatting"),
                    _ if !v.supports.is_empty() && id == CommandId::OrganizeImports && !v.offers(semantics::Question::OrganizeImports) => Some("The language server does not offer organize imports"),
                    _ if !v.supports.is_empty() && matches!(id, CommandId::CallHierarchy | CommandId::CallHierarchyCallers | CommandId::CallHierarchyCallees) && !v.offers(semantics::Question::PrepareCallHierarchy) => Some("The language server does not offer call hierarchy"),
                    _ if !v.supports.is_empty() && matches!(id, CommandId::TypeHierarchy | CommandId::TypeHierarchySupertypes | CommandId::TypeHierarchySubtypes) && !v.offers(semantics::Question::PrepareTypeHierarchy) && !v.offers(semantics::Question::Usages) => Some(no_type_hierarchy(v.name)),
                    _ => None,
                },
            },
            CommandId::GoToSuper => match current.as_ref() {
                None => Some("No file is open"),
                Some(d) if !d.language().is_some_and(highlight::has_relations) => Some("Supertypes are not read for this language"),
                _ if self.state.project.is_none() => Some("No folder is open: supertypes come from its symbol index"),
                _ if self.state.selection().is_none() => Some("Place the caret in a type or method first"),
                _ => None,
            },
            CommandId::WorkspaceRoot => match (current.as_ref(), self.state.project.is_some()) {
                (None, _) => Some("No file is open"),
                (_, false) => Some("No folder is open"),
                (Some(d), _) if d.language().and_then(semantics::provider::for_language).is_none() => Some("No language server for this language"),
                _ => None,
            },
            CommandId::Keymap => None,
            CommandId::KeymapIntelliJ => (self.state.settings.keymap == KeymapPreset::IntelliJ).then_some("The IntelliJ keymap is already in use"),
            CommandId::KeymapVsCode => (self.state.settings.keymap == KeymapPreset::VsCode).then_some("The VS Code keymap is already in use"),
            CommandId::ResetKeymap => self.keymap.overrides().is_empty().then_some("No shortcut is modified"),
        }
    }

    /// Of the Language Tools page's row while that is open, else of the open file.
    fn runtime_kind(&self) -> Option<semantics::runtime::Kind> {
        if let Some(page) = &self.state.tools { return page.runtime() }
        match self.state.current()?.language()? {
            highlight::Language::Java => Some(semantics::runtime::Kind::Java),
            _ => self.install_provider().filter(|p| semantics::installer::node_package(p.id).is_some()).map(|p| semantics::runtime::Kind::Node(p.id)),
        }
    }

    /// Stable management actions shared by the application menu and server status menu.
    pub fn language_server_rows(&self) -> Vec<(String, Option<CommandId>)> {
        let mut rows = Vec::new();
        let view = self.state.provider();
        // Recovery rows keep their identity while asynchronous status text changes or wraps.
        for id in [
            CommandId::ServerDetails,
            CommandId::InstallServer,
            CommandId::LanguageTools,
            CommandId::RestartServer,
            if view
                .as_ref()
                .is_some_and(|v| v.status == semantics::Status::Disabled)
            {
                CommandId::EnableServer
            } else {
                CommandId::DisableServer
            },
            CommandId::WorkspaceRoot,
            if self.folder_trust() == Some(semantics::provider::Trust::Trusted) {
                CommandId::UntrustProjectTools
            } else {
                CommandId::TrustProjectTools
            },
            CommandId::ServerRuntime,
            CommandId::ExcludeRubyTooling,
            CommandId::ResetProjectServerSettings,
            CommandId::PersistentIndex,
            CommandId::RebuildIndex,
        ] {
            rows.push((crate::chrome::toggle_text(id.label(), self.on(id)), Some(id)));
        }
        // Only for a language that has one.
        if self.state.tool_of_file(crate::tools::Role::Debugger).is_some() {
            rows.insert(2.min(rows.len()), (CommandId::InstallDebugger.label().to_owned(), Some(CommandId::InstallDebugger)));
        }
        // The file is outside the build and a Maven profile adds its folder: the fix, right below Server Details.
        if let Some((profile, _)) = self.maven_suggestion() {
            rows.insert(1.min(rows.len()), (format!("Activate Maven Profile “{profile}” for This File"), Some(CommandId::IncludeInBuild)));
        }
        // Only in a Maven project JDT LS imports: elsewhere it would be one more disabled row.
        if self.maven_project().is_ok_and(|p| !p.available.is_empty()) {
            let at = rows.iter().position(|(_, id)| *id == Some(CommandId::ServerRuntime)).map_or(rows.len(), |i| i + 1);
            rows.insert(at, (CommandId::MavenProfiles.label().to_owned(), Some(CommandId::MavenProfiles)));
        }
        rows
    }

    /// Where the server menu's sections start in [`Self::language_server_rows`]: Setup at enabling or disabling the
    /// server, Indexing at the Ruby tooling exclusions (rows offered only sometimes shift them).
    pub fn language_server_headings(&self) -> Vec<(usize, &'static str)> {
        let rows = self.language_server_rows();
        let at = |ids: &[CommandId]| rows.iter().position(|(_, id)| id.is_some_and(|id| ids.contains(&id)));
        [(at(&[CommandId::EnableServer, CommandId::DisableServer]), "Setup"), (at(&[CommandId::ExcludeRubyTooling]), "Indexing")]
            .into_iter().filter_map(|(row, title)| row.map(|r| (r, title))).collect()
    }

    /// The active file's editing preferences, each with its source, for either adapter. Paths and settings only:
    /// never file contents or environment values.
    pub fn editing_preferences_details(&self) -> String {
        let Some(file) = self.state.current_source().map(|d| d.source().to_owned()) else { return "No file is open.".into() };
        let language = self.state.current_source().and_then(|d| d.language());
        let root = self.state.project.as_ref().map(|p| p.root().to_owned()).filter(|r| file.starts_with(r));
        let project = root.as_ref().and(self.state.project_preferences());
        let r = crate::preferences::resolve(&file, project.and_then(|p| p.indent), language);
        let origin = |o: &crate::preferences::Origin| match o {
            crate::preferences::Origin::Language => "YAML indents with spaces only".into(),
            crate::preferences::Origin::EditorConfig(f) => format!("EditorConfig {}", f.display()),
            crate::preferences::Origin::Project => "this project's choice".into(),
            crate::preferences::Origin::Default => "language default".into(),
        };
        let mut rows = vec![
            format!("Editing preferences for {}", file.display()),
            "Precedence: EditorConfig, then this project's choice in Lenz, then the language default.".into(),
            format!("Indent style: {} ({})", if r.style.0 == crate::preferences::Style::Tab { "tabs" } else { "spaces" }, origin(&r.style.1)),
            format!("Indent size: {} ({})", r.size.0, origin(&r.size.1)),
            format!("Tab width: {} ({})", r.tab_width.0, origin(&r.tab_width.1)),
            match project {
                None => "Format on save: off. Open this file's folder to choose project preferences.".into(),
                Some(p) if p.format_on_save && language == Some(Language::Json) => "Format on save: on for this project (Save runs the built-in JSON formatter first)".into(),
                Some(p) if p.format_on_save && language == Some(Language::Python) => "Format on save: on for this project (Save runs the project's formatter first)".into(),
                Some(p) if p.format_on_save && language == Some(Language::Bash) => "Format on save: on for this project (Save runs shfmt first)".into(),
                Some(p) if p.format_on_save && format_work::erb(&file) => "Format on save: on for this project (Save runs the project's erb_lint first)".into(),
                Some(p) if p.format_on_save && crate::template::Kind::of(&file) == Some(crate::template::Kind::Haml) => "Format on save: on for this project (Save runs the configured haml-lint first)".into(),
                Some(p) if p.format_on_save => "Format on save: on for this project (Save asks the language server to format first)".into(),
                Some(_) => "Format on save: off. Formatting runs only when you ask for it.".into(),
            },
        ];
        if project.is_some() { rows.push(format!("Project preferences: saved by Lenz in {}, never in the project", self.settings_file.display())); }
        if language == Some(Language::Json) {
            rows.push("Formatter: built-in JSON formatting; only whitespace changes. Key order, duplicate keys, numbers and escapes stay intact; invalid JSON stays unchanged.".into());
            return rows.join("\n");
        }
        if crate::template::Kind::of(&file) == Some(crate::template::Kind::Haml) {
            rows.push("Formatter: Ruby's installed haml_lint, enabled by .haml-lint.yml in the file's folder or above it, never above the opened folder; it runs only in a folder you trust (it loads the project's bundle and RuboCop configuration); safe autocorrections through stdin, never writes the file; Ruby with haml_lint must be on PATH".into());
            return rows.join("\n");
        }
        let path = std::env::var_os("PATH");
        if format_work::erb(&file) {
            rows.push(match format_work::erb_formatter(&file, root.as_deref(), self.state.semantics.settings()).0 {
                Some(lint) => format!("Formatter: {}", lint.describe()),
                None => "Formatter: none configured for this project (an .erb_lint.yml for erb_lint; Ruby LSP does not format templates). Lenz never installs formatters.".into(),
            });
            return rows.join("\n");
        }
        let found = match language {
            Some(Language::Python) => root.as_deref().and_then(|root| format_work::python_formatter(&file, Some(root), self.state.semantics.settings(), path.as_deref())),
            Some(Language::Bash) => {
                let (options, path) = format_work::shell_settings(&file, root.as_deref(), self.state.semantics.settings());
                rows.push(match semantics::shell::shfmt(&options, path.as_deref()) {
                    found @ semantics::shell::Tool::Found { .. } => format!("Formatter: {}, run by Lenz as the script's shell (Server Details) with this file's indentation and its EditorConfig shfmt options, else bash-language-server's `shfmt` settings", found.identity("shfmt")),
                    other => format!("Formatter: {}. Lenz never installs or upgrades formatters.", other.identity("shfmt")),
                });
                return rows.join("\n");
            }
            _ => root.as_deref().and_then(|root| crate::preferences::formatter(&file, root, language, path.as_deref(), crate::preferences::Tools::Project)),
        };
        rows.push(match found {
            // Format Document asks yaml-language-server, which formats with the Prettier it bundles.
            _ if language == Some(Language::Sql) => format!("Formatter: the selected dialect's offline formatter, with this file's indent size ({}); no database connection or statement execution", r.size.0),
            _ if language == Some(Language::Yaml) => format!("Formatter: yaml-language-server's bundled Prettier, with this file's indent size ({}) and the `format` settings of its provider settings; a project's own Prettier configuration is not read", r.size.0),
            None => "Formatter: none configured for this project. Lenz never installs formatters.".into(),
            Some(f) => format!("Formatter: {} ({}); {}", f.tool, f.config.map_or_else(|| "tool defaults".into(), |c| format!("configured by {}", c.display())),
                f.executable.map_or_else(|| "not found in the project or on PATH. Lenz never installs or upgrades formatters.".into(), |e| format!("executable {}", e.display()))),
        });
        rows.join("\n")
    }

    /// The active SQL file's dialect for a status bar (`None`: the file is not SQL). An unset dialect stays visible.
    /// Under a plain host, the host's own status item instead (`None` while it is empty).
    pub fn sql_dialect_label(&self) -> Option<String> {
        if self.state.plain() { return Some(self.state.host_status.clone()).filter(|s| !s.is_empty()); }
        self.state.sql_dialect_label().map(|s| format!("{s} · {}", self.sql_metadata_status()))
    }

    /// The active file's SQL dialect, its project default and what can assist it, each with its source, for either
    /// adapter. Settings and paths only: never document contents, credentials or a connection.
    pub fn sql_dialect_details(&self) -> String {
        let Some(file) = self.state.current_source().map(|d| d.source().to_owned()) else { return "No file is open.".into() };
        let selection = self.state.sql_dialect().unwrap_or_else(crate::sql_dialect::Selection::unset);
        let root = self.state.project.as_ref().map(|p| p.root().to_owned()).filter(|r| file.starts_with(r));
        let project = root.as_ref().and(self.state.project_preferences());
        let project_row = match (&root, self.state.project.is_some()) {
            (Some(_), _) => format!("Project default: {}", project.and_then(|p| p.sql_dialect).map_or("not set".into(), |d| d.label().to_string())),
            (None, true) => "Project default: this file is outside the open folder".into(),
            (None, false) => "Project default: no folder is open".into(),
        };
        let mut rows = vec![
            format!("SQL dialect for {}", file.display()),
            format!("Dialect: {}", selection.label()),
            project_row,
            crate::sql_dialect::assistance_note(selection),
        ];
        if self.state.current_source().and_then(|d| d.language()) != Some(Language::Sql) {
            rows.push("This file is not detected as SQL; the choice is recorded and no SQL assistance runs for its language.".into());
        }
        if selection.dialect == Some(crate::sql_dialect::Dialect::DuckDb) {
            rows.push(self.sql_work.executable.as_ref().map_or_else(|| "DuckDB native tool: unavailable; install duckdb on PATH or set duckdb_executable in Lenz settings. Query-local completion remains offline and usable.".into(), |p| format!("DuckDB native tool: {}; in-memory parser/function help only; no metadata file is opened", p.display())));
        }
        if self.state.sql_dialect_override().is_some() {
            rows.push(format!("This file's choice is saved by Lenz in {}, never in the file or the project", self.settings_file.display()));
        }
        rows.push(self.sql_metadata_details());
        rows.join("\n")
    }

    /// The identity an SQL assistance request for the active file carries. Capture it before the request; publish a
    /// result only while [`Session::sql_identity_current`] still accepts it, so a dialect switch, an edit or another
    /// file cannot let an earlier reply change the document.
    pub fn sql_identity(&self) -> Option<crate::sql_dialect::Identity> {
        if self.state.current_source()?.language() != Some(Language::Sql) { return None; }
        let dialect = self.state.sql_dialect()?.dialect?;
        Some(crate::sql_dialect::Identity { dialect, generation: self.sql_generation, key: self.state.current_source()?.key() })
    }

    /// Whether `identity` still describes the active file: same dialect, same dialect generation, same version.
    pub fn sql_identity_current(&self, identity: crate::sql_dialect::Identity) -> bool {
        self.sql_identity() == Some(identity)
    }

    /// For a file its project's formatter formats (Python): which one Format Document and Organize Imports run.
    /// Reads project files: for a details snapshot, not each frame.
    fn project_formatter_row(&self) -> Option<String> {
        let snapshot = self.state.current_source()?;
        if !format_work::project_formats(snapshot) { return None; }
        if snapshot.language() == Some(Language::Json) { return Some("Format Document uses the built-in JSON formatter; it changes only whitespace. Organize Imports is unavailable for JSON.".into()); }
        if snapshot.language() == Some(Language::Bash) { return None; }
        let file = snapshot.source();
        let project = self.state.project.as_ref().map(|p| p.root().to_owned()).filter(|r| file.starts_with(r));
        if format_work::erb(file) {
            let lead = "Format Document runs the project's erb_lint, not a language server";
            return Some(match format_work::erb_formatter(file, project.as_deref(), self.state.semantics.settings()).0 {
                Some(lint) => format!("{lead}: {}", lint.describe()),
                None => format!("{lead}: {}", semantics::erb::NOT_CONFIGURED),
            });
        }
        let path = std::env::var_os("PATH");
        let lead = "Format Document and Organize Imports run the project's formatter, not the language server";
        Some(match format_work::python_formatter(file, project.as_deref(), self.state.semantics.settings(), path.as_deref()) {
            None => format!("{lead}: none is configured for this project (ruff.toml, .ruff.toml or [tool.ruff] in pyproject.toml for ruff; [tool.black] in pyproject.toml for black). Lenz never installs formatters."),
            Some(f) => format!("{lead}: {} ({}); {}{}", f.tool, f.config.map_or_else(|| "tool defaults".into(), |c| format!("configured by {}", c.display())),
                f.executable.map_or_else(|| "not found in the project's Python environment or on PATH. Lenz never installs formatters.".into(), |e| format!("executable {}", e.display())),
                if f.tool == "black" { ". black does not organize imports" } else { "" }),
        })
    }

    /// For a template: how each of its embedded languages is mapped (Server Details rows), and whether none can be.
    fn template_rows(&self) -> Option<(Vec<String>, bool)> {
        let snapshot = self.state.current_source()?;
        let kind = crate::template::Kind::of(snapshot.source())?;
        let project = self.project_generation.load(Ordering::Acquire);
        let Some(doc) = self.analysis.ready(snapshot, project) else {
            return Some((vec![format!("{} template: its embedded languages are being mapped for the version shown", kind.name())], false));
        };
        let views = doc.templates()?;
        Some((views.summary(), views.unmapped().is_some()))
    }

    /// Lenz's latest check of the active shell script.
    pub fn current_shell_lint(&self) -> Option<&Arc<semantics::shell::Lint>> {
        self.state.semantics.shell_lint(self.state.current_source()?.source())
    }

    /// Full, unwrapped diagnostic snapshot for display and copying in either adapter.
    pub fn language_server_details(&self) -> String {
        // One labelled line per fact, as Status Details lists them; the notices after a blank line.
        let notices = self.state.notices();
        let rows = self.server_detail_rows().join("\n");
        if notices.is_empty() { rows } else { format!("{rows}\n\n{}", notices.join("\n")) }
    }

    /// Server Details without the notices, which Status Details already lists first.
    pub(crate) fn server_detail_rows(&self) -> Vec<String> {
        let mut rows = Vec::new();
        let view = self.state.provider();
        let summary = match &view {
            Some(v) => v.summary(),
            None if self.state.current_source().is_some_and(|d| d.language() == Some(Language::Env)) => ENV_FILE_DETAILS.into(),
            None if self.state.current_source().is_some() => "No language server supports this document. Syntax highlighting and text search remain available.".into(),
            None => "Open a source file to start its language server automatically.".into(),
        };
        // The server's own summary is labelled; a reason no server applies reads as text.
        rows.push(if view.is_some() { format!("Server: {summary}") } else { summary });
        // The file itself is outside the build: what the server said and how to bring it in.
        let suggestion = self.maven_suggestion();
        if let Some(outside) = self.state.outside_build() && let Some((profile, folder)) = &suggestion {
            rows.push(format!("Build: {}.\nIts folder {folder} is added by the Maven profile {profile}, which is not active. Choose Activate Maven Profile “{profile}” for This File: Eclipse JDT LS restarts and imports the project with it.", outside.message.trim_end_matches('.')));
        } else if let Some(outside) = self.state.outside_build() {
            rows.push(format!("Build: {}.\n{}", outside.message.trim_end_matches('.'), if outside.no_project {
                "Open the folder of the project that contains it, or add it to a project's build, for navigation, completion and full checks."
            } else {
                "Its folder is not a source folder of the build. Add it in pom.xml or build.gradle (or activate the Maven profile that adds it) for navigation, completion and full checks."
            }));
        }
        // Right below its status: the reason it may not be working. Its first line (a stack trace's message); the
        // whole text is in Logs.
        // JDT LS's "… [in project] does not exist" for a file outside the build says what the row above explains.
        let explained = |first: &str| self.state.outside_build().is_some() && first.ends_with("does not exist");
        if let Some(error) = view.as_ref().and_then(|v| v.error.as_ref()).filter(|e| !explained(e.lines().next().unwrap_or_default())) {
            let first = error.lines().next().unwrap_or_default();
            let more = if error.lines().nth(1).is_some() { " Its full text is in Logs." } else { "" };
            rows.push(format!("Server error: {first}\nThe server may keep running with reduced results.{more}"));
        }
        let template = self.template_rows();
        let unmapped = template.as_ref().is_some_and(|(_, unmapped)| *unmapped);
        rows.extend(template.map(|(rows, _)| rows).unwrap_or_default());
        if let Some((p, root)) = self.state.project_provider() {
            rows.push(format!("Project settings: {}", if self.state.semantics.settings().has_project(semantics::provider::PROVIDERS[p].id, &root) { "this project overrides the global ones" } else { "the global ones" }));
            if let Some(maven) = self.maven_project().ok().filter(|m| !m.available.is_empty()) {
                rows.push(format!("Maven profiles: {} (pom.xml declares {}; Maven Profiles… changes them)", if maven.active.is_empty() { "the defaults".to_owned() } else { maven.active.join(", ") }, maven.available.join(", ")));
            }
            if semantics::provider::PROVIDERS[p].id == "ruby-lsp" {
                rows.push(format!("Ruby tooling gem exclusions: {}. Exclusions reduce navigation into tooling gems; project files keep their normal coverage. A project .index.yml takes precedence over editor indexing settings.", if self.state.semantics.settings().ruby_tooling_excluded(&root) { "enabled" } else { "not applied" }));
            }
        }
        if let Some(v) = view {
            let has_root = v.root.is_some();
            if let Some(root) = &v.root {
                rows.push(format!("Workspace: {}", semantics::runtime::shown_path(root)));
            }
            if let Some(Ok(environment)) = v.environment.as_ref().filter(|e| e.as_ref().is_ok_and(|e| !e.is_empty())) {
                rows.push(environment.clone());
            }
            let workspace = self.state.project_provider();
            rows.extend(workspace.as_ref().and_then(|(p, root)| crate::run_config::environment::of_server_said(self.state.semantics.settings(), semantics::provider::PROVIDERS[*p].id, root)));
            if let Some(p) = semantics::provider::PROVIDERS
                .iter()
                .find(|p| p.name == v.name)
            {
                let launch = self.state.semantics.settings().launch(p);
                let here = workspace.map(|(_, root)| self.state.semantics.settings().launch_in(p, &root, None));
                rows.push(format!("Executable: {}", here.as_ref().unwrap_or(&launch).executable.display()));
                if !launch.args.is_empty() { rows.push(format!("Arguments: {}", launch.args.join(" "))); }
                // Names only: values can hold tokens or paths a shared report must not carry.
                if !launch.env.is_empty() {
                    let names: Vec<&str> = launch.env.iter().map(|(k, _)| k.as_str()).collect();
                    rows.push(format!("Environment set by provider settings: {} (values not shown)", names.join(", ")));
                }
                if let Some(kind) = self.runtime_kind().filter(|k| k.provider() == p.id) {
                    rows.push(match semantics::runtime::configured(kind, self.state.semantics.settings()) {
                        Some(path) => format!("{} runtime: {} (chosen with Choose Language Server Runtime)", kind.label(), path.display()),
                        None => format!("{} runtime: the first one on PATH (Choose Language Server Runtime selects an installed one)", kind.label()),
                    });
                }
                rows.push(format!("Server version: {}", v.version.as_deref().unwrap_or("unknown (the server has not reported a version)")));
                if let Some(tested) = p.tested {
                    rows.push(format!("Tested with Lenz: {} {tested}. Other versions may work; compatibility is unverified.", p.name));
                }
                // Stopped for its project environment: the status says what to fix; the server itself is fine.
                let environment = matches!(v.environment, Some(Err(_)));
                if environment {
                    rows.push("Help: The language server was not started: correct the project environment named above, then choose Restart Language Server. Lenz never creates environments or installs packages.".into());
                } else if unmapped {
                    rows.push("Help: No language server is asked about this template until its embedded languages can be mapped (the template rows above say what is not).".into());
                } else if matches!(v.status, semantics::Status::Missing(_) | semantics::Status::Failed(_)) {
                    // The status says what installs it for the version chosen here.
                    if here.is_none_or(|l| l.lacks.is_none()) { rows.push(format!("Setup: {}", p.setup)) }
                    if self.runtime_kind().is_some() {
                        rows.push("Help: Choose Language Server Runtime to select an existing installation, validate it and restart the server. The failure may be a runtime selection or version problem; an exit code alone does not prove incompatibility.".into());
                    }
                }
                match v.status {
                    semantics::Status::Disabled => rows.push("Help: Disabled by your folder settings. Choose Enable Language Server for This Folder to activate it.".into()),
                    semantics::Status::Restricted(runs) => rows.push(format!("Help: {}: {runs}. Lenz runs no code from a folder until you trust it: with its folder open, choose Restricted in the status bar, Folder Trust… or Trust Project Tools in This Folder.", semantics::provider::RESTRICTED)),
                    semantics::Status::Missing(_) if self.state.current_source().is_some_and(|d| d.is_large()) => rows.push("Help: Large files do not start a language server. Open a smaller source file to use semantic navigation.".into()),
                    semantics::Status::Missing(_) if unmapped => {}
                    semantics::Status::Missing(_) if !has_root => rows.push("Help: No workspace was found. Choose Set Workspace Root, or open a file inside a supported project.".into()),
                    semantics::Status::Failed(_) if environment => {}
                    semantics::Status::Missing(_) | semantics::Status::Failed(_) => {
                        rows.push("Help: Check the error above, the executable and its runtime/toolchain in the same environment as Lenz. Check executable, args, env and workspace root in your provider settings. After fixing setup, choose Restart Language Server; if no workspace was found, set its root first. Lenz never installs servers automatically.".into());
                    }
                    semantics::Status::Queued | semantics::Status::Starting => rows.push("Help: Starts automatically when you open a supported source file. Startup is limited to 120 seconds; a failure will be shown here.".into()),
                    semantics::Status::Indexing(_) => rows.push("Help: The server is still loading the project. Results may be incomplete until indexing finishes.".into()),
                    semantics::Status::Ready => rows.push("Help: The server is running. If navigation fails, check the workspace root and server capabilities, or restart it.".into()),
                }
                rows.push(format!("Provider limits: {}", p.limits));
                let script = self.state.current_source().is_some_and(|d| d.language() == Some(Language::Bash));
                rows.push(assistance(&v, if script { &[semantics::Question::CodeAction, semantics::Question::Formatting] } else { &[] }));
                if let Some(row) = self.project_formatter_row() { rows.push(row); }
                // A shell script's rows (its shell, ShellCheck and shfmt) come from Lenz's latest check of it.
                if script {
                    match self.current_shell_lint() {
                        Some(lint) => rows.extend(lint.details()),
                        None => rows.push("Shell: not identified yet; ShellCheck and shfmt are looked for once Lenz first checks the script (reopen Server Details in a moment).".into()),
                    }
                }
            }
        }
        rows.push(
            format!(
                "Provider settings: {}",
                semantics::runtime::shown_path(self.state.semantics.settings_file())
            ),
        );
        rows
    }

    /// The context menu for the active tab: navigation and copying for text; for an image or a Markdown preview
    /// only its path and its place in the explorer. Then opening elsewhere, comparing and splitting.
    pub fn context_menu(&self) -> Vec<MenuEntry> { self.shown_entries(self.context_menu_entries()) }
    fn context_menu_entries(&self) -> Vec<MenuEntry> {
        use self::Submenu as Go;
        use MenuEntry::{Command as C, Separator, Submenu};
        let tab = self.state.active();
        if tab.is_some_and(|tab| tab.csv.is_some()) {
            return [CommandId::Copy, CommandId::CsvEditCell, CommandId::CsvFilter, CommandId::CsvClearFilter, CommandId::CsvSort, CommandId::CsvHeader, CommandId::CsvMoveLeft, CommandId::CsvMoveRight, CommandId::CsvDropColumn, CommandId::CsvTable].into_iter().map(C).collect();
        }
        let text = tab.is_some_and(|t| t.loaded) && !matches!(self.state.rendering(), Some(Rendering::Preview(_) | Rendering::Pending));
        let mut entries = Vec::new();
        if text {
            entries.extend([C(CommandId::Definition), C(CommandId::PeekDefinition), C(CommandId::Usages), C(CommandId::Documentation), C(CommandId::RenameSymbol), Submenu(Go::GoTo)]);
            entries.extend([Separator, C(CommandId::Copy), C(CommandId::Cut), C(CommandId::Paste), C(CommandId::Delete), Submenu(Go::CopyAs), C(CommandId::SendSelectionToTerminal), C(CommandId::AskClaudeAboutThis)]);
        } else {
            if matches!(self.state.rendering(), Some(Rendering::Preview(_))) {
                entries.extend([C(CommandId::Copy), C(CommandId::CopyCodeBlock), Separator, C(CommandId::ShowInSource), C(CommandId::FollowLink), Separator]);
            }
            entries.push(C(CommandId::CopyPath));
            if tab.is_some_and(|t| t.loaded) {
                entries.push(C(CommandId::CopyPathLine));
            }
        }
        // Running tests leads the menu for a Ruby test (the one clicked: the click moved the caret) or source file.
        if text && tab.is_some_and(|t| self.offers_test_runs(t)) {
            let mut run = Vec::new();
            if tab.and_then(Tab::runnable_tests).is_some() { run.extend([C(CommandId::RunTestAtCaret), C(CommandId::DebugTestAtCaret)]); }
            run.extend(self.run_file_entries());
            entries.splice(0..0, run);
        }
        if text && tab.is_some_and(|t| self.state.dbt_runs(t)) { entries.splice(0..0, [C(CommandId::DbtActions), C(CommandId::DbtRows), C(CommandId::DbtCompiled), Separator]); }
        if text {
            match tab.is_some_and(|t| t.annotating()) {
                true => entries.extend([Separator, C(CommandId::ShowCommit), C(CommandId::ShowCommitDiff), C(CommandId::CopyRevision), C(CommandId::CloseAnnotations), Separator]),
                false => entries.extend([Separator, C(CommandId::AnnotateBlame)]),
            }
            entries.push(Submenu(Go::Folding));
        } else { entries.push(Separator); }
        entries.push(Submenu(Go::File));
        // Selected code leads with the agent, whose entry is near the end otherwise. Hidden with AI off, the separator too.
        let ask = C(CommandId::AskClaudeAboutThis);
        if text && !self.state.hidden(CommandId::AskClaudeAboutThis) && self.state.selection().is_some_and(|s| !s.range().is_empty()) {
            entries.retain(|e| *e != ask);
            entries.splice(0..0, [ask, Separator]);
        }
        #[cfg(feature = "ai")]
        if self.state.canvas_source().is_some() { entries.splice(0..0, [C(CommandId::ShowAsCanvas), Separator]); }
        entries.push(Submenu(Go::Split));
        if matches!(self.state.rendering(), Some(Rendering::Source)) {
            entries.push(C(CommandId::PreviewBeside));
        }
        if text { entries.push(C(CommandId::ReadOnlyMode)); }
        entries
    }

    /// The commands of a submenu of [`Self::context_menu`], without the hidden ones.
    fn submenu_commands(&self, menu: Submenu) -> Vec<MenuEntry> {
        use MenuEntry::{Command as C, Separator};
        let mut entries = match menu {
            Submenu::GoTo => vec![C(CommandId::TypeDefinition), C(CommandId::Implementation), C(CommandId::GoToSuper), Separator, C(CommandId::CallHierarchy), C(CommandId::TypeHierarchy)],
            Submenu::CopyAs => vec![C(CommandId::CopyPath), C(CommandId::CopyPathLine), C(CommandId::CopyReference)],
            Submenu::Folding => vec![C(CommandId::Collapse), C(CommandId::Expand), C(CommandId::CollapseAll), C(CommandId::ExpandAll)],
            Submenu::File => vec![C(CommandId::LocateFile), C(CommandId::OpenInEditor), C(CommandId::OpenWithDefaultApp), Separator,
                C(CommandId::CompareWith), C(CommandId::CompareSaved), C(CommandId::CloseSavedComparison), C(CommandId::ResolveExternalChange)],
            Submenu::Split => vec![C(CommandId::SplitRight), C(CommandId::SplitDown)],
        };
        if menu == Submenu::GoTo && self.state.has_dbt() { entries.extend([Separator, C(CommandId::DbtUpstream), C(CommandId::DbtDownstream), C(CommandId::DbtColumnUpstream), C(CommandId::DbtColumnDownstream)]); }
        if menu == Submenu::Split && self.state.settings.split.is_some() { entries.push(C(CommandId::Unsplit)); }
        self.shown_entries(entries)
    }

    /// The menu that choosing `entry` puts in the open menu's place, and its row to highlight; none for an entry
    /// that runs or does nothing.
    pub fn context_step(&self, entry: MenuEntry) -> Option<(Vec<MenuEntry>, usize)> {
        match entry {
            MenuEntry::Submenu(menu) => Some(([MenuEntry::Back(menu)].into_iter().chain(self.submenu_commands(menu)).collect(), 1)),
            MenuEntry::Back(menu) => {
                let entries = self.context_menu();
                let at = entries.iter().position(|e| *e == MenuEntry::Submenu(menu)).unwrap_or(0);
                Some((entries, at))
            }
            MenuEntry::Command(_) | MenuEntry::Separator => None,
        }
    }

    /// The menu of Move Agent Panel….
    pub fn agent_side_menu(&self) -> Vec<MenuEntry> {
        self.shown_entries([CommandId::AgentPanelLeft, CommandId::AgentPanelRight, CommandId::AgentPanelBottom].map(MenuEntry::Command).into())
    }
    /// The menu of Start Agent….
    pub fn agent_menu(&self) -> Vec<MenuEntry> { self.shown_entries([CommandId::StartClaudeCode, CommandId::StartPi].map(MenuEntry::Command).into()) }

    /// The explorer's row menu, shared by both adapters: what can be made in the highlighted folder, and what can be
    /// done with the highlighted entry.
    pub fn tree_menu(&self) -> Vec<MenuEntry> { self.shown_entries(self.tree_menu_entries()) }
    fn tree_menu_entries(&self) -> Vec<MenuEntry> {
        use MenuEntry::{Command as C, Separator};
        vec![C(CommandId::NewExplorerFile), C(CommandId::NewExplorerFolder), Separator,
            C(CommandId::CopyExplorerName), C(CommandId::CopyExplorerFullPath), C(CommandId::CopyExplorerRelativePath), C(CommandId::PasteTerminalPath), C(CommandId::AskClaudeAboutEntry), Separator,
            C(CommandId::CopyExplorerEntry), C(CommandId::PasteExplorerEntry), C(CommandId::CancelExplorerCopy), Separator,
            C(CommandId::RunExplorerTests), Separator,
            C(CommandId::RenameExplorerEntry), C(CommandId::MoveExplorerEntry), Separator,
            C(CommandId::DeleteExplorerEntry), C(CommandId::DeleteExplorerPermanently), C(CommandId::RestoreDeleted), Separator,
            C(CommandId::ExplorerHistory)]
    }

    /// Line `line`'s annotation in tab `tab`, while its annotations are on and git has reached it.
    pub fn annotation(&self, tab: TabId, line: usize) -> Option<crate::blame::Annotation<'_>> {
        crate::blame::annotation(self.state.tabs.iter().find(|t| t.id == tab)?.blame.as_ref().filter(|b| b.column)?, line, self.state.layout().annotation_cols())
    }

    /// Why tab `t` cannot be attributed with Git blame, if it cannot.
    fn blame_refused(&self, t: &crate::tabs::Tab) -> Option<&'static str> {
        if t.read_only_side().is_some() { Some("A comparison side has no live Git attribution") }
        else if t.retrieved.is_some() { Some("Source from a language server has no Git history") }
        else if t.untitled() { Some(UNTITLED_NO_FILE) }
        else if t.unavailable.is_some() { Some("The file is unavailable") }
        else if !t.loaded && self.state.loading().is_some() { Some("The file is still loading") }
        // An SVG shown as its source is text.
        else if self.state.view(t.id).map(|view| view.snapshot()).is_none_or(|d| d.image().is_some() && !t.image_source) { Some("Only text can be annotated") }
        else { None }
    }

    /// Inline blame keeps attribution for the shown tabs, without their annotation column, and drops it elsewhere.
    /// A pass over the tabs; the blame itself runs only for content not yet attributed.
    fn sync_inline_blame(&mut self) {
        let on = self.state.settings.inline_blame;
        let (mut start, mut stop) = (Vec::new(), Vec::new());
        for t in &self.state.tabs {
            let wanted = on && self.is_shown(t.id) && self.blame_refused(t).is_none();
            match &t.blame {
                None if wanted => start.push(t.id),
                Some(b) if !b.column && !wanted => stop.push((t.id, t.buffer)),
                _ => {}
            }
        }
        for (id, buffer) in stop {
            if let Some(t) = self.tab_mut(id) { t.blame = None; }
            if let Some(buffer) = buffer { self.analysis.cancel_consumer(buffer, crate::analysis::Consumer::Blame(id)); }
        }
        for id in start {
            if let Some(t) = self.tab_mut(id) { t.blame = Some(crate::blame::Blame::inline()); }
            self.annotate(id);
        }
    }

    /// A new request for the checkout about to run (an older one's answer is then dropped).
    fn begin_checkout(&mut self) -> u64 {
        self.checkout_requests += 1;
        self.state.checkout_running = Some(self.checkout_requests);
        self.state.checkout_problem = None;
        self.checkout_requests
    }

    /// The repository a checkout may write in: none outside git, and none while another checkout runs (said so).
    fn writable_repo(&mut self) -> Option<PathBuf> {
        let root = self.state.repo.as_ref()?.root.clone();
        if self.state.checkout_running.is_some() {
            self.state.messages.push("A checkout is running; wait for it to finish".into());
            return None;
        }
        Some(root)
    }

    /// Runs a checkout or a new branch (checked out) in `mode`; a refusal opens the dialog to run it again.
    fn retry(&mut self, retry: crate::branches::Retry, mode: lenz_content::branches::Mode) -> Effect {
        let Some(root) = self.writable_repo() else { return Effect { repaint: true, copy: None, ..Effect::default() } };
        let request = self.begin_checkout();
        let label = retry.label().to_string();
        self.state.messages.push(match &retry {
            crate::branches::Retry::Checkout(_) => format!("Checking out {label}…"),
            crate::branches::Retry::NewBranch { .. } => format!("Creating branch {label}…"),
        });
        self.pending_checkout = Some(retry.clone());
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Visible, move || {
            let result = lenz_content::branches::attempt(&root, &retry, mode);
            let _ = tx.send_blocking(Completion::CheckedOut { request, root, label, made: false, result });
        });
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// After a checkout: every tab checked against the disk, the folder rescanned, annotations blamed again (the
    /// history moved even where the bytes did not).
    fn checked_out(&mut self) {
        for t in &mut self.state.tabs {
            if let Some(b) = t.blame.as_mut() {
                b.stamp = None;
            }
        }
        self.changed(crate::watch::Change { overflow: true, ..Default::default() });
        for id in [self.state.active, self.state.other].into_iter().flatten() {
            self.annotate(id);
        }
        self.markers_moved();
    }

    /// Looks up the repository when what it is looked up for changed: the folder, else the active file's folder.
    fn sync_repo(&mut self) {
        let anchor = self.state.project.as_ref().map(|p| p.root().to_path_buf())
            .or_else(|| self.state.active().filter(|t| t.is_file()).and_then(|t| t.source.parent().map(Path::to_path_buf)));
        if anchor == self.state.repo_anchor {
            return;
        }
        self.state.repo_anchor = anchor.clone();
        self.state.repo_answered = None;
        self.repo_git_seen = None;
        self.repo_requests += 1;
        let request = self.repo_requests;
        self.state.repo = None;
        self.state.git_status = None;
        self.git_status_requests.fetch_add(1, Ordering::Relaxed);
        (self.git_status_running, self.git_status_again) = (false, false);
        self.markers_epoch += 1;
        self.state.marker_sets.clear();
        self.state.branches = None;
        self.branches_requests.fetch_add(1, Ordering::Relaxed);
        self.branches_cache = None;
        self.state.checkout_problem = None;
        self.state.stash_conflicts = None;
        let Some(anchor) = anchor else { return };
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Background, move || {
            let git_seen = repo_marker(&anchor);
            let result = lenz_content::branches::locate(&anchor).and_then(|(root, git_dir)| {
                let head = lenz_content::branches::head(&root, &git_dir).ok_or("HEAD is unreadable")?;
                let signal = lenz_content::branches::head_signal(&git_dir);
                Ok(crate::branches::Repo { root, git_dir, head, signal })
            });
            let _ = tx.send_blocking(Completion::Repo { request, anchor, git_seen, result });
        });
    }

    /// Reads the repository's file statuses again off the UI thread: one read at a time, a change meanwhile reading
    /// again after it. Drafts, tabs and history are not touched.
    fn refresh_git_status(&mut self) {
        let Some(r) = self.state.repo.as_ref() else { return };
        if self.git_status_running {
            self.git_status_again = true;
            return;
        }
        self.git_status_running = true;
        self.git_status_signal = git_status_signal(&r.git_dir);
        let request = self.git_status_requests.fetch_add(1, Ordering::Relaxed) + 1;
        let (root, anchor, current, tx) = (r.root.clone(), self.state.repo_anchor.clone(), self.git_status_requests.clone(), self.tx.clone());
        self.jobs.submit(Priority::Background, move || {
            // Where the anchor is in the repository, however its path is spelled (git names the real folder).
            let anchor = anchor.and_then(|a| {
                let inside = a.canonicalize().ok()?.strip_prefix(&root).ok()?.to_path_buf();
                Some((a, inside))
            }).unwrap_or_else(|| (root.clone(), PathBuf::new()));
            let result = checked_git_status(|| lenz_content::branches::status(&root, crate::branches::STATUS_LIMIT, &|| current.load(Ordering::Relaxed) != request));
            let _ = tx.send_blocking(Completion::GitStatus { request, root, anchor, result });
        });
    }

    /// The commit the commit commands act on: the popup's, else the caret line's. (Its id and repository root.)
    fn commit_target(&self) -> Result<(String, PathBuf), &'static str> {
        if let Some(c) = self.state.commit_popup() {
            return Ok((c.sha.clone(), c.root.clone()));
        }
        let t = self.state.active().ok_or("No file is open")?;
        let b = t.blame.as_ref().filter(|b| b.column).ok_or("Annotations are off")?;
        if b.error.is_some() { return Err("Blame failed"); }
        if !b.done { return Err("Blame pending"); }
        let line = self.state.source(t.id).zip(t.selection()).map(|(d, s)| d.line_of(s.head)).ok_or("No line is selected")?;
        match (b.lines.get(line), &b.root) {
            (Some(Some(c)), _) if !c.is_committed() => Err("This line is not committed"),
            (Some(Some(c)), Some(root)) => Ok((c.sha.clone(), root.clone())),
            _ => Err("This line is not annotated yet"),
        }
    }

    /// The caret line's annotation in the active tab (the status line's commit).
    pub fn caret_annotation(&self) -> Option<crate::blame::Annotation<'_>> {
        let t = self.state.active()?;
        let b = t.blame.as_ref().filter(|b| b.column)?; // nothing more while annotations are off
        let line = self.state.source(t.id).zip(t.selection()).map(|(d, s)| d.line_of(s.head))?;
        crate::blame::annotation(b, line, self.state.layout().annotation_cols())
    }

    /// The commit popup's text, the same in both frontends.
    pub fn commit_text(&self) -> Option<String> {
        self.state.commit_popup().map(crate::blame::CommitPopup::text)
    }

    /// Lenz Diff on the commit the commit commands act on, against its first parent (or the empty tree for a root
    /// commit), started from `exe`'s folder: the window app, or the terminal app when `terminal`.
    pub fn commit_diff_launch(&self, exe: &Path, terminal: bool) -> Result<lenz_content::open::Launch, String> {
        let (sha, root) = self.commit_target().map_err(|e| format!("Show Diff: {e}"))?;
        let program = lenz_diff(exe, terminal, "Show Diff")?;
        // ponytail: one quick `git rev-parse` on the UI thread
        let base = lenz_content::blame::parent_or_empty_tree(&root, &sha).map_err(|e| format!("Show Diff: {e}"))?;
        Ok(lenz_content::open::Launch { program, args: vec![base, sha], cwd: Some(root) })
    }


    /// The active tab, when its file is on disk for another app to open.
    fn external_tab(&self) -> Result<&Tab, &'static str> {
        match self.state.active() {
            None => Err("No file is open"),
            Some(t) if t.read_only_side().is_some() => Err("A comparison's read-only side is an immutable snapshot; open the current side externally"),
            Some(t) if t.retrieved.is_some() => Err("Source from a language server has no file to open"),
            Some(t) if crate::archive::Location::from_uri(&t.source).is_some() => Err("An archive entry has no standalone file to open; use Save As to export it"),
            Some(t) if t.untitled() => Err(UNTITLED_NO_FILE),
            Some(t) if t.unavailable.is_some() => Err("The file is unavailable"),
            Some(t) => Ok(t),
        }
    }

    /// Open in Editor (`default_app` false: the user's editor at the caret, from the environment, else `configured`,
    /// the settings file's) or Open with Default App; the adapter spawns the launch and shows its toast.
    pub fn editor_plan(&self, host: &lenz_content::open::Host, configured: Option<&str>, default_app: bool) -> Result<lenz_content::open::Plan, &'static str> {
        if self.state.active().is_some_and(|tab| self.state.tab_dirty(tab.id)) { return Err("Choose Save and Open or Open Saved Version first"); }
        self.editor_plan_at(host, configured, default_app, false)
    }

    fn editor_plan_at(&self, host: &lenz_content::open::Host, configured: Option<&str>, default_app: bool, saved: bool) -> Result<lenz_content::open::Plan, &'static str> {
        let t = self.external_tab()?;
        let at = self.state.source(t.id).zip(t.selection()).map(|(d, s)| {
            let line = d.line_of(s.head);
            (line + 1, d.column_of(s.head) + 1)
        });
        let target = lenz_content::open::Target {
            file: &t.source,
            // Images and other files without text go to the system.
            binary: !t.loaded,
            line: (!saved).then_some(at.map_or(1, |a| a.0)),
            column: (!saved).then_some(at).flatten().map(|a| a.1),
            cwd: self.state.project.as_ref().map(|p| p.root()),
        };
        Ok(lenz_content::open::plan_with(host, &target, configured, default_app))
    }

    /// The left side of Compare With: the explorer row `tree_row` (its stable path) when the explorer has focus,
    /// else the active file.
    pub fn compare_source(&self, tree_row: Option<&str>) -> Result<PathBuf, &'static str> {
        let Some(row) = tree_row else { return self.external_tab().map(|t| t.source.clone()) };
        if row.contains("://") {
            return Err("This entry has no file on disk");
        }
        match (Path::new(row).is_absolute(), self.state.project.as_ref()) {
            (true, _) => Ok(PathBuf::from(row)),
            (false, Some(p)) => Ok(p.root().join(row)),
            (false, None) => Err("No folder is open"),
        }
    }

    /// Lenz Diff comparing `left` with `right` (two files or two folders), started from `exe`'s folder: the window
    /// app, or the terminal app when `terminal`.
    pub fn compare_launch(&self, left: &Path, right: &Path, exe: &Path, terminal: bool) -> Result<lenz_content::open::Launch, String> {
        self.compare_launch_as("Compare With", left, right, exe, terminal)
    }

    /// [`Session::compare_launch`] for the command `what`, which its messages name.
    pub(super) fn compare_launch_as(&self, what: &str, left: &Path, right: &Path, exe: &Path, terminal: bool) -> Result<lenz_content::open::Launch, String> {
        let right = std::path::absolute(right).map_err(|e| format!("{what}: {e}"))?;
        let metadata = |p: &Path| std::fs::metadata(p).map_err(|_| format!("{what}: no such file or folder: {}", p.display()));
        let (l, r) = (metadata(left)?, metadata(&right)?);
        if l.is_dir() != r.is_dir() {
            return Err(format!("{what}: pick a file to compare with a file, or a folder with a folder"));
        }
        if std::fs::canonicalize(left).ok() == std::fs::canonicalize(&right).ok() {
            return Err(format!("{what}: pick a different file or folder"));
        }
        let program = lenz_diff(exe, terminal, what)?;
        // ponytail: non-UTF-8 paths go lossy, as in lenz_content::open
        let args = ["--no-index".into(), left.to_string_lossy().into_owned(), right.to_string_lossy().into_owned()];
        let cwd = self.state.project.as_ref().map(|p| p.root().to_path_buf());
        Ok(lenz_content::open::Launch { program, args: args.to_vec(), cwd })
    }

    /// Compare Selected (Ctrl+D): Lenz Diff on the two explorer entries selected, while both are still listed.
    pub fn compare_selected_launch(&self, exe: &Path, terminal: bool) -> Result<lenz_content::open::Launch, String> {
        // Checked now: a marked entry may have been collapsed away, deleted or renamed since.
        let listed = |m: &Arc<str>| self.state.tree_rows().any(|r| r.path == *m);
        let [a, b] = self.state.tree_marks.as_slice() else { return Err(format!("Compare Selected: {MARK_TWO}")) };
        if !listed(a) || !listed(b) {
            return Err(format!("Compare Selected: {MARK_TWO}; one of them is no longer listed"));
        }
        let source = |row: &str| self.compare_source(Some(row)).map_err(|e| format!("Compare Selected: {e}"));
        let (left, right) = (source(a)?, source(b)?);
        self.compare_launch(&left, &right, exe, terminal).map_err(|e| e.replacen("Compare With:", "Compare Selected:", 1))
    }

    pub fn dispatch(&mut self, input: impl Into<Input>) -> Effect {
        let input = input.into();
        let vim_tab = self.state.active;
        // Only direct source input joins a Vim Insert group; asynchronous formatter/provider edits do not.
        self.vim_group_edit = self.state.vim_enabled() && self.state.vim_mode() == VimMode::Insert
            && matches!(&input, Input::Command(Command::InsertText { .. } | Command::Delete { .. } | Command::Paste(_) | Command::Edit { .. } | Command::Indent { .. } | Command::AcceptCompletion | Command::InsertSnippet { .. }));
        // Authorized windows are immutable while platform ownership and metadata cleanup finish.
        if self.closed { return match input { Input::Command(Command::SaveWorkspace) => self.command(Command::SaveWorkspace), _ => Effect::default() }; }
        if matches!(&input,Input::Command(Command::Save {..}|Command::SaveAs {..}|Command::ChooseReplace {..}|Command::RecheckSave {..}|Command::ConfirmRecheckedSave {..}|Command::SaveWithoutFormatting {..})) { self.cancel_close(); self.replacements.clear(); self.checkout_sources.clear(); }
        // A later semantic input supersedes a cold navigation even if it leaves the visible state unchanged
        // (Home while an End seek is pending, for example). Adapter layout/metric feedback is not user input.
        if matches!(&input, Input::Command(command) if !matches!(command, Command::PrepareLayout { .. } | Command::PrepareProjection(_) | Command::CancelProjection { .. } | Command::ClampColumn { .. } | Command::SetTextSize { .. } | Command::SetNativeContext { .. } | Command::MeasuredReveal { .. } | Command::TakeExternal { .. }) && !matches!(command, Command::Terminal(terminal) if terminal.measures())) {
            self.layout_intents = Default::default();
            self.band_goal = None;
            self.native.cancel();
        }
        if !self.vim_group_edit && matches!(&input, Input::Command(command) if !matches!(command, Command::Edit { .. } | Command::Delete { .. } | Command::InsertText { .. }
            | Command::PrepareLayout { .. } | Command::PrepareProjection(_) | Command::CancelProjection { .. }
            | Command::ClampColumn { .. } | Command::SetTextSize { .. } | Command::SetNativeContext { .. } | Command::MeasuredReveal { .. } | Command::TakeExternal { .. }) && !matches!(command, Command::Terminal(terminal) if terminal.measures())) {
            for entry in self.state.sources.buffers.values_mut() {
                if let Some(draft) = &mut entry.draft { draft.end_group(); }
            }
        }
        let laid_out = matches!(&input, Input::Completion(Completion::LaidOut(_)));
        if matches!(&input, Input::Command(Command::CompareSaved | Command::OpenArchiveEntry(_) | Command::ArchiveTreeParent { .. } | Command::Open(_) | Command::OpenRetained(_) | Command::NewScratch(_) | Command::NewScratchFile(_) | Command::OpenScratch(_) | Command::OpenAt { .. } | Command::ActivateTab(_) | Command::Close | Command::CloseTab(_) | Command::CloseTabs { .. } | Command::Pin(_) | Command::Back | Command::Forward | Command::Select(_) | Command::MoveCaret(_) | Command::SelectAll | Command::AddCursorBelow | Command::AddCursorAbove | Command::CollapseSelections | Command::Scroll(_) | Command::ScrollRows(_) | Command::ScrollColumn(_) | Command::GoToLine(_) | Command::GoToPlace(_) | Command::Split(_) | Command::Unsplit | Command::FocusPane(_) | Command::MoveTab { .. } | Command::SetExplorer(_) | Command::ToggleDir(_) | Command::ActivateTree { .. } | Command::SetLayout(_) | Command::ResizeAnnotations { .. } | Command::SetSoftWrap(_))) { self.restore_workspace = false; }
        let expansion_completion = match &input {
            Input::Completion(Completion::SelectionSteps { request, .. }) => Some(*request),
            Input::Completion(Completion::Analyzed { result, .. }) => match result.as_ref() { Completion::SelectionSteps { request, .. } => Some(*request), _ => None },
            Input::Command(_) | Input::Completion(_) => None,
        };
        let edit_reveal = matches!(&input, Input::Command(Command::Cut | Command::Paste(_) | Command::Delete { .. } | Command::InsertText { .. } | Command::AddCursorBelow | Command::AddCursorAbove
            | Command::Indent { .. } | Command::ToggleComment | Command::MoveLines { .. } | Command::DuplicateLines { .. } | Command::DeleteLines | Command::InsertSnippet { .. })) || matches!(&input, Input::Command(Command::Edit { tab, .. } | Command::Undo { tab } | Command::Redo { tab }) if self.state.active == Some(*tab));
        let reveal_selection = (edit_reveal || matches!(&input, Input::Command(Command::VimKey(_) | Command::MoveCaret(_) | Command::Extend(_) | Command::ExtendSelection | Command::ShrinkSelection)) || expansion_completion.is_some())
            && !expansion_completion.is_some_and(|request| self.expanding.is_some_and(|e| e.3 == request && !e.4));
        let markers_due = matches!(input, Input::Completion(Completion::MarkersDue));
        // Transient messages answer the previous action; the next edit or caret move retires them.
        let retire_messages = matches!(&input, Input::Command(_)) && (edit_reveal || reveal_selection) && !self.state.messages.is_empty();
        if retire_messages { self.state.messages.clear(); }
        // Tabs and layout, not each caret move: what an interrupted session reopens.
        let arranged = matches!(&input, Input::Command(Command::OpenArchiveEntry(_) | Command::ArchiveTreeParent { .. } | Command::ActivateTree { .. } | Command::Open(_) | Command::OpenRetained(_) | Command::NewScratch(_) | Command::NewScratchFile(_) | Command::OpenScratch(_) | Command::OpenAt { .. } | Command::ActivateTab(_) | Command::Close | Command::CloseTab(_) | Command::CloseTabs { .. }
            | Command::Pin(_) | Command::Split(_) | Command::Unsplit | Command::FocusPane(_) | Command::MoveTab { .. } | Command::SetExplorer(_) | Command::ToggleDir(_)
            | Command::SetLayout(_) | Command::ResizeAnnotations { commit: true, .. } | Command::SetSoftWrap(_) | Command::ChooseRecoveredDraft { .. }));
        let input = match input {
            Input::Command(c) if self.csv_blocks_source(&c) => return Effect::default(),
            input => input,
        };
        let mut effect = match input {
            Input::Command(c) => self.command(c),
            Input::Completion(Completion::Semantic(semantics::Event::Tick)) => self.tick(),
            Input::Completion(c) => self.complete(c),
        };
        self.vim_group_edit = false;
        effect.repaint |= retire_messages;
        #[cfg(feature = "ai")]
        { effect.repaint |= self.canvas_watch(); }
        #[cfg(all(feature = "ai", unix))]
        { effect.repaint |= self.companion_watch(); }
        self.prepare_clipboard_text(&mut effect);
        if self.closed {
            self.file_clipboard.cancel();
            self.cancel_explorer_copy();
            self.installs.stop();
        }
        if arranged { self.checkpoint_workspace(); }
        if std::mem::take(&mut self.signature_due) { effect.repaint |= self.signature_at_caret(false).repaint; }
        if let Some((tab, typed)) = self.auto_insert_due.take() { effect.repaint |= self.auto_insert_at_caret(tab, typed).repaint; }
        if self.pending_auto_insert.as_ref().is_some_and(|p| !p.current(&self.state)) { self.cancel_auto_insert(); }
        if self.pending_doc.as_ref().is_some_and(|p| !self.is_shown(p.tab) || !self.state.view(p.tab).is_some_and(|v| p.source.matches(v.snapshot()))) { self.cancel_documentation(); }
        // A popup or request whose tab, version, caret or server is no longer current is gone, not hidden.
        if self.pending_completion.as_ref().is_some_and(|p| !p.current(&self.state)) { self.cancel_completion(); }
        if self.state.completion.is_some() && self.state.completion().is_none() { self.state.completion = None; effect.repaint = true; }
        if self.pending_signature.as_ref().is_some_and(|p| !p.current(&self.state)) { self.cancel_signature(); }
        if self.state.signature.is_some() && self.state.signature_help().is_none() { self.state.signature = None; effect.repaint = true; }
        if self.pending_code_action.as_ref().is_some_and(|p| !p.current(&self.state)) { self.cancel_code_action(); }
        if self.state.code_actions.is_some() && self.state.code_actions().is_none() { self.state.code_actions = None; effect.repaint = true; }
        // A snippet's placeholders belong to the text they were inserted into and to the view showing it: once that
        // is no longer true (a move, an undo, another tab, a reload) it is over, never left stale.
        if self.state.snippet.is_some() && self.state.snippet().is_none() { self.state.snippet = None; effect.repaint = true; }
        if self.project_query.as_ref().is_some_and(|q| self.state.results.as_ref().is_none_or(|r| r.id != q.id)) { self.project_query = None; }
        if self.navigation_query.as_ref().is_some_and(|q| self.state.navigation.as_ref().is_none_or(|n| n.request != q.request)) { self.navigation_query = None; }
        effect.repaint |= self.refresh_saved_comparison();
        // A dialog for a file, project or tab that is gone describes nothing: it is dropped, never applied later.
        if self.reconcile.as_ref().is_some_and(|pending| !pending.comparing && !self.reconcile_current(pending)) {
            self.reconcile = None; effect.repaint = true;
        }
        self.invalidate_result_analysis();
        self.sync_project_syntax();
        effect.repaint |= self.settle_band_goal();
        effect.repaint |= self.follow_active_file();
        self.sync_inline_blame();
        self.refresh_blame();
        // A shown draft's change markers follow its text: only a version or baseline that changed is compared again.
        self.refresh_markers(markers_due);
        self.analysis.pump(&self.jobs, &self.tx, &self.project_generation);
        effect.repaint |= self.fail_blame_analysis();
        for (fence, why) in self.analysis.take_result_failures() { effect.repaint |= self.result_failed(&fence, why).repaint; }
        if let Some(batch) = self.index_batch.as_ref() && batch.ready()
            && self.tx.try_send(Completion::Indexed { generation: batch.generation, revision: batch.revision, files: Vec::new() }).is_ok()
        { batch.queued.store(true, Ordering::Release); }
        if reveal_selection && effect.repaint {
            self.keep_selection_visible();
        }
        // Language servers follow the documents shown (cheap: a pass over the tabs).
        self.sync_semantics();
        effect.repaint |= self.sync_csv();
        effect.repaint |= self.retry_semantic_analysis();
        self.analysis.pump_requested(&self.jobs, &self.tx, &self.project_generation);
        effect.repaint |= self.account_saves();
        effect.repaint |= self.refresh_saved_comparison();
        effect.repaint |= self.advance_close();
        effect.repaint |= self.fail_blame_analysis();
        for (fence, why) in self.analysis.take_result_failures() { effect.repaint |= self.result_failed(&fence, why).repaint; }
        for reply in self.state.semantics.take_failures() { effect.repaint |= self.semantic_reply(reply).repaint; }
        self.sync_repo();
        // Search rows retain their identity while background server availability changes.
        if let Some(n) = &self.state.navigation {
            let updates: Vec<_> = n.rows.iter().enumerate().filter_map(|(i, row)| match row.target {
                crate::navigation::Target::Action(id) => Some((i, self.disabled(id), self.on(id))),
                crate::navigation::Target::Recent {ref path,..} => Some((i, self.state.missing.contains(path).then_some("File missing"), None)),
                crate::navigation::Target::Host(_) | crate::navigation::Target::Dbt(_) | crate::navigation::Target::Open {..} | crate::navigation::Target::Run {..} | crate::navigation::Target::Select {..} | crate::navigation::Target::Evaluate {..} | crate::navigation::Target::Breakpoint {..} | crate::navigation::Target::Attach {..} | crate::navigation::Target::Thread {..} | crate::navigation::Target::Session {..} => None,
            }).collect();
            if let Some(n) = &mut self.state.navigation {
                for (i, disabled, on) in updates {
                    if let Some(row) = n.rows.get_mut(i) {
                        effect.repaint |= row.disabled != disabled || row.on != on;
                        row.disabled = disabled; row.on = on;
                    }
                }
            }
        }
        effect.repaint |= self.follow_programs();
        effect.repaint |= self.sync_test_view();
        if !self.state.debug.is_empty() { effect.repaint |= self.after_debug_input(); }
        // Documentation whose tab is no longer shown as it was is closed, not kept for its return.
        if self.state.documentation.is_some() && self.state.documentation().is_none() {
            self.state.documentation = None;
        }
        if self.state.presentation.as_ref().is_some_and(|p| !p.current(&self.state)) {
            self.state.presentation = None; effect.repaint = true;
        }
        for intent in &mut self.layout_intents {
            if intent.as_ref().is_some_and(|intent| !layout_intent_current(&self.state, intent)) { *intent = None; }
        }
        if laid_out { for pane in 0..2 { self.native.regenerate(&self.state, pane); } }
        self.native.invalidate(&self.state);
        self.layouts.invalidate(|r| layout_current(&self.state, r));
        self.layouts.pump(&self.jobs, &self.tx);
        self.projections.invalidate(|r| projection_current(&self.state, r));
        self.projections.pump(&self.jobs, &self.tx);
        effect.repaint |= self.advance_external();
        if self.state.vim_enabled() && vim_tab != self.state.active { self.state.vim.normal(); self.state.vim.context = None; }
        effect
    }

    fn edit(&mut self, tab: TabId, expected: crate::text::SnapshotKey, edits: Vec<crate::text::TextEdit>, kind: crate::text::EditKind) -> Effect {
        let Some(view) = self.state.view(tab) else { return Effect::default() };
        if view.snapshot().key() != expected || view.edit_disabled().is_some() { return Effect::default(); }
        let current = view.snapshot().clone();
        let version = self.versions.fetch_add(1, Ordering::Relaxed) + 1;
        let Some(entry) = self.state.sources.buffers.get_mut(&expected.buffer) else { return Effect::default() };
        let draft = entry.draft.get_or_insert_with(|| crate::draft::Draft::new(current.clone()));
        draft.explicit((self.vim_group_edit && self.state.active == Some(tab)).then_some(tab));
        let result = draft.edit(&current, version, edits.clone(), tab, kind, self.state.semantics.now());
        if !draft.can_undo() && !draft.can_redo() && !draft.dirty() { entry.draft = None; }
        match result {
            Ok(Some(next)) => {
                let key = next.key();
                let effect = self.publish_edit(tab, current, Arc::new(next), &edits);
                self.completion_edited(tab, &edits, kind);
                self.signature_edited(tab, &edits, kind);
                self.auto_insert_edited(tab, &edits, kind);
                self.snippet_edited(tab, key, &edits);
                effect
            }
            Ok(None) | Err(_) => Effect::default(),
        }
    }

    fn undo(&mut self, tab: TabId, redo: bool) -> Effect {
        self.end_snippet();
        let Some(view) = self.state.view(tab) else { return Effect::default() };
        if view.edit_disabled().is_some() { return Effect::default(); }
        let buffer = view.snapshot().key().buffer;
        let steps = self.state.sources.buffers.get(&buffer).and_then(|entry| entry.draft.as_ref()).map_or(0, |draft| draft.undo_steps(redo));
        let mut effect = Effect::default();
        // Each compact transaction has its own coordinates; replay through the existing mapping/publication seam.
        for _ in 0..steps {
            let Some(current) = self.state.view(tab).map(|view| view.snapshot().clone()) else { break };
            let version = self.versions.fetch_add(1, Ordering::Relaxed) + 1;
            let Some(draft) = self.state.sources.buffers.get_mut(&buffer).and_then(|entry| entry.draft.as_mut()) else { break };
            match draft.undo(&current, version, redo) {
                Ok(Some((next, edits))) => effect.repaint |= self.publish_edit(tab, current, Arc::new(next), &edits).repaint,
                Ok(None) | Err(_) => {
                    self.state.messages.push("Undo/Redo stopped: history could not be applied; the current draft is retained".into());
                    effect.repaint = true;
                    break;
                }
            }
        }
        effect
    }

    fn publish_edit(&mut self, edited: TabId, previous: Arc<crate::text::TextSnapshot>, next: Arc<crate::text::TextSnapshot>, edits: &[crate::text::TextEdit]) -> Effect {
        // A previously clean, evicted buffer may not have had a snapshot fence when close was prepared.
        self.cancel_close();
        let buffer = next.key().buffer;
        self.replacements.remove(&buffer);
        self.checkout_sources.retain(|(id, _)| *id != buffer);
        let transform = |byte| crate::text::edited_byte(byte, edits);
        let paths: std::collections::HashSet<_> = self.state.sources.aliases.iter().filter(|(_, id)| **id == buffer).map(|(path, _)| path.clone())
            .chain(self.state.tabs.iter().filter(|tab| tab.buffer == Some(buffer)).flat_map(|tab| std::iter::once(tab.source.clone()).chain(tab.canonical.clone())))
            .chain([previous.source().to_path_buf(), next.source().to_path_buf()]).collect();
        self.state.history.edited(&paths, &previous, &next, edits);
        if Arc::make_mut(&mut self.state.places).edited(&paths, &previous, &next, edits) { self.places_changed(); }
        let moved = self.state.breakpoints.edited(&paths, &previous, &next, edits);
        if !moved.is_empty() { self.breakpoints_changed(&moved); }
        let Some(entry) = self.state.sources.buffers.get_mut(&buffer) else { return Effect::default() };
        entry.snapshot = Some(next.clone());
        entry.document = Default::default();
        let mut changed = Vec::new();
        for tab in self.state.tabs.iter_mut().filter(|tab| tab.buffer == Some(buffer)) {
            let top = previous.reader_line_range(tab.top_line.min(previous.line_count() - 1)).start;
            let held = tab.hold_preview(&previous, edits);
            let held_highlights = tab.hold_highlights(&previous, edits);
            let held_tokens = tab.hold_tokens(&previous, edits);
            tab.new_content();
            tab.held = held;
            tab.held_highlights = held_highlights;
            tab.held_tokens = held_tokens;
            tab.tests = tab.tests.take().filter(|t| t.version() == previous.key().version).map(|t| t.edited(&previous, &next, transform));
            tab.hierarchy = tab.hierarchy.take().filter(|h| h.version == previous.key().version).map(|h| h.edited(&previous, &next, transform));
            tab.edit_selections(transform, (tab.id == edited).then_some(Selection { anchor: top, head: top }));
            if let Some(find) = &mut tab.find {
                // A range keeps the text edited at its start; its end follows what was written at its end.
                let carry = |r: std::ops::Range<usize>| crate::text::edited_start(r.start, edits)..transform(r.end);
                find.scope = find.scope.take().map(carry);
                find.origin = find.origin.take().map(carry);
            }
            tab.set_top(next.line_of(transform(top)), tab.top_row());
            if let Some(restore) = &mut tab.restore { restore.edited(&previous, &next, edits); }
            if tab.id == edited { tab.retained = true; }
            changed.push(tab.id);
        }
        self.mark_draft_results_stale(&next);
        self.analysis.invalidate(&next, self.project_generation.load(Ordering::Relaxed));
        for tab in changed {
            if self.is_shown(tab) { self.mark_shown(tab, next.key().version); self.decorate(tab); }
            if let Some(query) = self.state.tabs.iter().find(|t| t.id == tab).and_then(|t| t.find.as_ref()).map(|f| f.query.clone()) { self.find_in(tab, query, false); }
            self.annotate(tab);
        }
        self.synced = 0;
        self.recovery_changed(buffer);
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn admit_current(&mut self, id: TabId, doc: &Arc<Document>, stamp: Option<Stamp>) {
        let previous = self.state.source(id).map(|snapshot| SemanticSource::new(snapshot));
        let changed = self.state.admit_current(id, doc, stamp);
        let version = self.state.source(id).map_or(0, |snapshot| snapshot.key().version);
        if let Some(snapshot) = self.state.source(id).cloned()
            && previous.is_some_and(|source| !source.matches(&snapshot))
        { self.mark_draft_results_stale(&snapshot); }
        if let Some(view) = self.state.view(id) { self.analysis.invalidate(view.snapshot(), self.project_generation.load(Ordering::Relaxed)); }
        for id in changed {
            if self.is_shown(id) {
                self.mark_shown(id, version);
                self.decorate(id);
            }
            if let Some(query) = self.state.tabs.iter().find(|tab| tab.id == id).and_then(|tab| tab.find.as_ref()).map(|find| find.query.clone()) { self.find_in(id, query, false); }
            self.annotate(id);
        }
        self.release_current();
    }

    fn release_current(&mut self) {
        self.state.sources.buffers.retain(|id, entry| {
            let loaded = self.state.tabs.iter().any(|tab| tab.buffer == Some(*id) && tab.loaded);
            let cached = entry.snapshot.as_ref().is_some_and(|snapshot| self.cache.contains(snapshot.source()));
            // A closed untitled document has no other copy to keep it for.
            let pinned = entry.pinned() && !(entry.untitled && !self.state.tabs.iter().any(|tab| tab.buffer == Some(*id)));
            if !loaded && !cached && !pinned { entry.snapshot = None; }
            loaded || cached || pinned || self.state.tabs.iter().any(|tab| tab.buffer == Some(*id))
        });
        self.state.sources.aliases.retain(|_, id| self.state.sources.buffers.contains_key(id));
        self.analysis.retain_sources(|id| self.state.sources.buffers.get(&id).is_some_and(|e| e.snapshot.is_some()));
    }

    fn cache_document(&mut self, stamp: Stamp, doc: Arc<Document>) {
        // A search/semantic preview is an immutable result. It may populate reloadable inactive
        // storage, but it cannot replace the source of an already loaded view.
        if self.state.sources.buffers.values().any(|entry| entry.pinned()
            && entry.snapshot.as_ref().is_some_and(|source| source.source() == doc.source())) { return; }
        if self.state.tabs.iter().any(|tab| tab.read_only_side().is_none() && tab.loaded && (tab.source == doc.source()
            || tab.canonical.as_deref() == Some(doc.source())
            || self.state.source(tab.id).is_some_and(|source| source.source() == doc.source()))) { return; }
        let id = self.state.sources.admit(doc.source(), None, &doc, Some(stamp));
        if self.state.sources.buffers[&id].pinned() { return; }
        if let Some(snapshot) = self.state.sources.buffers[&id].snapshot.clone() { self.cache.put(stamp, snapshot); }
        self.release_current();
    }

    fn defer_layout(&mut self, tab: TabId, work: crate::layout::Work, purpose: LayoutPurpose) -> Effect {
        let Some(view) = self.state.presentation_view(tab) else { return Effect::default() };
        let pane = view.tab().pane();
        let request = crate::layout::Request { pane, tab, work };
        self.layout_intents[pane as usize] = Some(LayoutIntent { request: request.clone(), purpose,
            selection: view.tab().selection(), top: (view.tab().top_line(), view.tab().top_row()), visible: view.visible() });
        self.prepare_layout(request);
        Effect::default()
    }

    fn prepare_layout(&mut self, request: crate::layout::Request) {
        if layout_current(&self.state, &request) && let Some(snapshot) = self.state.layout_view(&request).map(|view| view.snapshot().clone()) {
            self.layouts.prepare(request, snapshot);
        }
    }

    fn command(&mut self, command: Command) -> Effect {
        if self.csv_pending_blocks(&command) {
            self.state.messages.push(csv_work::PENDING_FIELD.into());
            return Effect { repaint: true, ..Effect::default() };
        }
        if self.state.comparison.is_some()
            && (matches!(&command, Command::Split(_) | Command::OpenRoot(_) | Command::MoveTab { .. } | Command::SetLayout(_) | Command::Back | Command::Forward)
                || matches!(&command, Command::ActivateTab(id) if self.state.tabs.iter().any(|t| t.id == *id && t.comparison_side.is_none())))
        { self.close_saved_comparison(); }

        // AI Features off: a canvas's command does nothing, however it was reached.
        #[cfg(feature = "ai")]
        if !self.state.ai_on() && matches!(&command, Command::Canvas(_) | Command::ShowCanvas(_) | Command::GoToCanvas { .. } | Command::OpenCanvasCode | Command::Walk(_) | Command::ShowValue(_)) { return Effect::default(); }

        let repaint = Effect { repaint: true, copy: None, ..Effect::default() };
        match command {
            Command::PreviewProjectReplace(text) => self.preview_project_replace(text),
            Command::RenameSymbol(name) => self.rename_symbol(name),
            Command::ApplyWorkspaceEdit => self.apply_workspace_edit(),
            Command::CancelWorkspaceEdit => self.cancel_workspace_edit(),
            Command::MoveWorkspaceFile(by) => self.move_workspace_file(by),
            Command::ToggleCurrentWorkspaceFile => self.toggle_current_workspace_file(),
            Command::ToggleWorkspaceFile(i) => self.toggle_workspace_file(i),
            Command::Terminal(command) => {
                if matches!(command, crate::terminal::Command::Restart) && let Some(effect) = self.restart_program() { return effect }
                let watched = self.test_run_tab();
                let mut effect = self.terminal_command(command);
                // Closing or restarting the Tests tab ends its run even when no more output wakes it.
                if let Some((id, _)) = watched && self.test_run_tab() != watched { effect.repaint |= self.test_run_wake(id).repaint; }
                effect
            }
            Command::Csv(command) => self.csv_command(command),
            Command::PresentText { tab, base, base_selection, edit, selected } => self.present_text(tab, base, base_selection, edit, selected),
            Command::ClearPresentation => Effect { repaint: self.state.presentation.take().is_some(), ..Effect::default() },
            Command::CompareSaved => self.compare_saved(),
            Command::ToggleMarkdownSource if self.state.comparison.is_some() => Effect::default(),
            Command::CloseSavedComparison => match self.state.comparison.as_ref() {
                Some(c) => self.prepare_close(crate::close::Intent::Tab(c.current_tab()), None),
                None => Effect::default(),
            },
            Command::Edit { tab, expected, edits, kind } => self.edit(tab, expected, edits, kind),
            Command::InsertSnippet { tab, expected, range, body } => self.insert_snippet_body(tab, expected, range, &body),
            Command::Undo { tab } => self.undo(tab, false),
            Command::Redo { tab } => self.undo(tab, true),
            Command::Save { tab } => self.save_command(tab),
            Command::SaveAs { tab, path } => self.save_as(tab, path),
            Command::ChooseReplace { ticket, choice } => self.choose_replace(ticket, choice),
            Command::NewDocument => self.new_document(),
            Command::SetHost(host) => {
                let changed = self.state.host != host;
                if host.is_none() {
                    // Lenz Code's own again: nothing the host supplied stays.
                    let s = &mut self.state;
                    (s.host_sql, s.host_runs, s.host_mark, s.host_warn, s.host_run_click, s.host_search, s.host_action) = Default::default();
                    s.host_notes.clear();
                    s.host_status.clear();
                    s.host_place = None;
                }
                self.state.host = host;
                #[cfg(all(feature = "ai", unix))]
                if changed { self.reopen_door(); }
                if changed { self.sql_generation += 1; self.sql_context_changed(); }
                Effect { repaint: changed, ..Effect::default() }
            }
            Command::SetHostSql { path, dialect, catalog } => self.set_host_sql(path, dialect, catalog),
            Command::SetHostStatus(status) => {
                let changed = self.state.host_status != status;
                self.state.host_status = status;
                Effect { repaint: changed, ..Effect::default() }
            }
            Command::SetHostSearch(search) => {
                if self.state.host_search == search { return Effect::default(); }
                self.state.host_search = search;
                if self.state.navigation.as_ref().is_some_and(|n| !n.scope.standalone()) { self.rank_navigation(); }
                Effect { repaint: true, ..Effect::default() }
            }
            Command::ChooseHostAction(i) => {
                self.state.host_action = Some((self.state.host_action.map_or(0, |c| c.0) + 1, i));
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetHostPlace(folder) => {
                self.state.host_place = folder;
                Effect::default()
            }
            Command::PointAgent(place) => self.point_agent(place),
            Command::SetHostWarn(files) => {
                let changed = self.state.host_warn != files;
                self.state.host_warn = files;
                Effect { repaint: changed, ..Effect::default() }
            }
            Command::SetHostRuns { path, runs } => {
                let changed = self.state.host_runs.get(&path).map_or(!runs.is_empty(), |old| *old != runs);
                if runs.is_empty() { self.state.host_runs.remove(&path); } else { self.state.host_runs.insert(path, runs); }
                Effect { repaint: changed, ..Effect::default() }
            }
            Command::SetHostNotes { path, mut notes } => {
                notes.sort_by_key(|n| n.line);
                let changed = self.state.host_notes.get(&path).map_or(!notes.is_empty(), |old| *old != notes);
                if notes.is_empty() { self.state.host_notes.remove(&path); } else { self.state.host_notes.insert(path, notes); }
                Effect { repaint: changed, ..Effect::default() }
            }
            Command::SetHostMark { path, range } => {
                let mark = range.map(|r| (path, r));
                let changed = self.state.host_mark != mark;
                self.state.host_mark = mark;
                Effect { repaint: changed, ..Effect::default() }
            }
            Command::NewScratch(name) => self.new_scratch(name),
            Command::NewScratchFile(kind) => self.new_scratch_file(kind),
            Command::OpenScratch(path) => self.open_scratch(path),
            Command::CopyExplorerPath { kind } => self.copy_explorer_path(kind),
            Command::CopyExplorerEntry => self.copy_explorer_entry(),
            Command::ClipboardTextPublished(ticket) => self.clipboard_text_published(ticket),
            Command::PasteExplorerEntry { request, name } => self.paste_explorer_entry(request, name),
            Command::CancelExplorerCopy => self.cancel_explorer_copy(),
            Command::CreateEntry { kind, dir, name } => self.create_entry(kind, dir.to_string(), name),
            Command::RelocateEntry { kind, from, input } => self.relocate_entry(kind, from, input),
            Command::DeleteEntry { removal, from } => self.delete_entry(removal, from),
            Command::RestoreDeleted => self.restore_deleted(),
            Command::ShowRecoveredDrafts => self.show_recovered_drafts(),
            Command::ChooseRecoveredDraft { ticket, choice } => self.choose_recovered_draft(ticket, choice),
            Command::RecheckSave { tab } => self.recheck_save(tab),
            Command::ConfirmRecheckedSave { tab } => self.confirm_rechecked_save(tab),
            Command::ResolveExternalChange => self.resolve_external_change(),
            Command::ChooseReconcile { ticket, choice } => self.choose_reconcile(ticket, choice),
            Command::PrepareLayout { pane, tab, work } => {
                if self.layout_intents.get(pane as usize).is_some_and(Option::is_some) { return Effect::default(); }
                self.prepare_layout(crate::layout::Request { pane, tab, work });
                Effect::default()
            }
            Command::SetNativeContext { pane, context } => {
                Effect { repaint: self.native.set_context(&self.state, pane, context), copy: None, ..Effect::default() }
            }
            Command::MeasuredReveal { goal, cols, bounds } => {
                let Some(column) = self.native.measured(&self.state, &goal, cols, bounds) else { return Effect::default() };
                match self.state.display_tab_mut(goal.tab) {
                    Some(tab) if tab.column != column => { tab.column = column; repaint }
                    _ => Effect::default(),
                }
            }
            Command::PrepareProjection(request) => {
                if projection_current(&self.state, &request)
                    && let Some(snapshot) = self.state.projection_view(&request).map(|v| v.snapshot().clone())
                {
                    self.projections.prepare(request, snapshot);
                }
                Effect::default()
            }
            Command::CancelProjection { pane, request } => {
                self.projections.cancel(pane, request);
                Effect::default()
            }
            Command::ActivateNavigation { revision, index } => self.activate_navigation(revision, index),
            Command::Dbt(command) => self.dbt_command(command),
            Command::SearchEverywhere {scope, query} => {
                if scope == crate::navigation::Scope::Dbt && self.state.navigation.as_ref().is_none_or(|n| n.scope != scope) { self.dbt_menu_opens(); }
                if scope == crate::navigation::Scope::Recent && self.state.navigation.as_ref().is_none_or(|n| n.scope != scope) {
                    self.command(Command::CheckPlaces);
                }
                self.state.navigation = Some(crate::navigation::Search {scope, query, rows: Vec::new(), revision: 0, pending: false, request: 0, dirty: false, matched: 0, message: None});
                self.rank_navigation();
                repaint
            }
            Command::CloseSearchEverywhere => {
                self.navigation_latest.fetch_add(1, Ordering::Relaxed);
                Effect {repaint: self.state.navigation.take().is_some(), copy: None, ..Effect::default() }
            }
            Command::ForgetNavigation { revision, index } => {
                let Some(search) = self.state.navigation.as_ref().filter(|s| s.scope == crate::navigation::Scope::Recent && s.revision == revision) else { return Effect::default() };
                let Some(crate::navigation::Row {target: crate::navigation::Target::Recent {path,..},..}) = search.rows.get(index) else { return Effect::default() };
                let path = path.clone();
                self.command(Command::ForgetPlace(Place::File(path)))
            }
            Command::Open(path) => {
                if self.state.project.is_none() && !is_virtual(&path) { self.remember_alone(normalized(&path)); }
                self.open_file(path, false)
            }
            Command::OpenArchiveEntry(location) => if location.members.is_empty() { self.browse_archive(location) } else { self.navigate(location.to_uri(), true, None, true) },
            Command::ArchiveTreeParent { path } => self.archive_tree_parent(&path).unwrap_or_default(),
            Command::OpenRetained(path) => self.open_file(path, true),
            Command::ActivateTab(id) => {
                let Some(pane) = self.state.tabs.iter().find(|t| t.id == id).map(|t| t.pane) else { return Effect::default() };
                let focused = self.focus_pane(pane);
                if self.state.active == Some(id) {
                    return Effect { repaint: focused, copy: None, ..Effect::default() };
                }
                self.open_seq += 1;
                let from = self.here();
                self.activate(id);
                let to = self.here();
                if let Some(to) = to {
                    self.visit(from, to);
                }
                repaint
            }
            Command::ToggleBookmark | Command::SetMnemonic(_) => {
                let Some(mark) = self.caret_mark() else {
                    // Keys reach here without a menu's check: say why nothing happens.
                    if let Some(why) = self.disabled(CommandId::ToggleBookmark) {
                        self.state.messages.push(why.into());
                    }
                    return Effect::default();
                };
                match command {
                    Command::SetMnemonic(key) => Arc::make_mut(&mut self.state.places).set_mnemonic(mark, key),
                    _ => {
                        Arc::make_mut(&mut self.state.places).toggle(mark);
                    }
                }
                self.places_changed();
                repaint
            }
            Command::JumpMnemonic(key) => match self.state.places.mnemonic(key).cloned() {
                Some(m) => self.jump_to_mark(m),
                None => {
                    self.state.messages.push(format!("Bookmark {} is not set", key.to_ascii_uppercase()));
                    repaint
                }
            },
            Command::StepBookmark { forward } => {
                let (source, line, last) = self.state.active().and_then(|t| {
                    let doc = self.state.source(t.id)?;
                    Some((t.source.clone(), doc.line_of(t.selection().map_or(0, |s| s.head)), doc.line_count() - 1))
                }).unwrap_or((PathBuf::new(), 0, usize::MAX));
                match self.state.places.step(&source, line, last, forward).cloned() {
                    Some(m) => self.jump_to_mark(m),
                    None => Effect::default(),
                }
            }
            Command::GoToPlace(place) => match place {
                Place::File(path) => self.open_file(path, false),
                Place::Bookmark(source, line) => match self.state.places.bookmark(&source, line).cloned() {
                    Some(m) => self.jump_to_mark(m),
                    None => Effect::default(),
                },
                Place::Location(source, line) => match self.state.places.recent_locations().iter().find(|m| *m.source == *source && m.line == line).cloned() {
                    Some(m) => self.jump_to_mark(m),
                    None => Effect::default(),
                },
            },
            Command::ForgetPlace(place) => {
                let places = Arc::make_mut(&mut self.state.places);
                match &place {
                    Place::Bookmark(s, l) => places.remove_bookmark(s, *l),
                    Place::File(p) => places.forget_file(p),
                    Place::Location(s, l) => places.forget_location(s, *l),
                }
                self.places_changed();
                repaint
            }
            Command::CheckPlaces => {
                let p = &self.state.places;
                let files: std::collections::BTreeSet<PathBuf> = p.bookmarks().iter().map(|m| m.source.to_path_buf()).chain(p.recent_files().iter().cloned()).chain(p.recent_locations().iter().map(|m| m.source.to_path_buf())).collect();
                let (tx, generation) = (self.tx.clone(), self.project_generation.load(Ordering::Relaxed));
                self.jobs.submit(Priority::Background, move || {
                    let missing = files.into_iter().filter(|f| !crate::archive::physical_path(f).exists()).collect();
                    let _ = tx.send_blocking(Completion::PlacesChecked { generation, missing });
                });
                Effect::default()
            }
            Command::BeginExternal(request) => self.begin_external(*request),
            Command::ChooseExternal { ticket, choice } => self.choose_external(ticket, choice),
            Command::TakeExternal { ticket } => self.take_external(ticket),
            Command::ChooseClose { ticket, buffer, choice } => self.choose_close(ticket, buffer, choice),
            Command::PrepareClose { batch, intent } => self.prepare_close(intent,Some(batch)),
            Command::CancelClose { ticket } => { if self.close_ticket()==ticket {self.cancel_close();} repaint }
            Command::CommitClose(permit) => self.commit_close(permit),
            Command::PrepareTerminalClose(permit) => {
                if permit.session == self.id && self.close_consented(permit.ticket) { self.terminal_begin_close_stop(permit.ticket); }
                Effect { repaint: true, ..Effect::default() }
            }
            Command::CloseTab(id) => self.prepare_close(crate::close::Intent::Tab(id), None),
            Command::CloseTabs { anchor, scope } => self.prepare_close(crate::close::Intent::Tabs { anchor, scope }, None),
            Command::Close => match self.state.active {
                Some(id) => self.prepare_close(crate::close::Intent::Tab(id), None),
                None => Effect::default(),
            },
            Command::Pin(id) => match self.state.tabs.iter_mut().find(|t| t.id == id && !t.retained) {
                Some(t) => {
                    t.retained = true;
                    repaint
                }
                None => Effect::default(),
            },
            Command::Back | Command::Forward => {
                let back = command == Command::Back;
                let to = match (back, self.here()) {
                    (true, Some(here)) => self.state.history.back(here),
                    (false, Some(here)) => self.state.history.forward(here),
                    // Every tab closed: history still remembers where it was.
                    (true, None) => self.state.history.back_from_nowhere(),
                    (false, None) => self.state.history.forward_from_nowhere(),
                };
                match to {
                    Some(to) => self.navigate(to.source.clone(), false, Some(to), false),
                    None => Effect::default(),
                }
            }
            Command::Recheck => {
                // Coming back to the window: another window may have changed folder trust.
                let trust = self.trust_changed_elsewhere();
                for id in self.state.tabs.iter().map(|t| t.id).collect::<Vec<_>>() {
                    self.refresh(id);
                }
                if !self.watcher.available() {
                    self.rescan();
                }
                Effect { repaint: trust, ..Effect::default() }
            }
            Command::Search { query, scope } => {
                let (scope, pattern) = match scope {
                    SearchIn::Project => (Scope::Project, String::new()),
                    SearchIn::Matching(pattern) => (Scope::Project, pattern),
                    SearchIn::ActiveFile => match self.state.current_source() {
                        Some(doc) => (Scope::File(doc.source().to_owned()), String::new()),
                        None => return Effect::default(),
                    },
                };
                self.search(query, scope, pattern)
            }
            Command::ToggleResultGroup(group) => match self.state.results.as_mut().filter(|r| r.grouped()) {
                Some(r) => {
                    r.toggle(group);
                    repaint
                }
                None => Effect::default(),
            },
            Command::RevealResult(i) => match self.state.results.as_mut().filter(|r| r.grouped()) {
                Some(r) => {
                    for g in r.groups_of(i) {
                        r.collapsed.remove(&g);
                    }
                    r.rebuild_rows();
                    repaint
                }
                None => Effect::default(),
            },
            Command::ColourResults(wanted) => {
                if self.state.results.as_ref().is_some_and(|r| matches!(r.kind, ResultsKind::Problems | ResultsKind::ProjectSyntax | ResultsKind::Debug)) { return Effect::default(); }
                let Some(r) = self.state.results.as_mut() else { return Effect::default() };
                if r.spans_asked.len() > search::SPANS_KEPT {
                    r.spans.clear();
                    r.spans_asked.clear();
                }
                let lines: Vec<_> = wanted.into_iter().filter(|&i| r.hits.get(i).is_some_and(|h| h.decl.is_none()) && r.spans_asked.insert(i)).map(|i| (i, r.hits[i].clone())).collect();
                if !lines.is_empty() {
                    let (id, latest, tx) = (r.id, self.search_latest.clone(), self.tx.clone());
                    self.jobs.submit(Priority::Visible, move || {
                        if latest.load(Ordering::Relaxed) != id {
                            return;
                        }
                        let spans = lines.iter().map(|(i, h)| (*i, search::snippet_spans(h))).collect();
                        let _ = tx.send_blocking(Completion::ResultSpans { id, spans });
                    });
                }
                Effect::default()
            }
            // The same query over the same scope (the same file, whichever tab is active now) and files.
            Command::Find(text) => match self.state.active {
                Some(id) => {
                    self.find_history_at = None;
                    self.find_in(id, text, true)
                }
                None => Effect::default(),
            },
            Command::OpenFind { replace } => self.open_find(replace),
            Command::SetReplaceOpen(on) => {
                self.replace_open = on;
                Effect { repaint: true, ..Effect::default() }
            }
            Command::ToggleFindInSelection => self.toggle_find_in_selection(),
            Command::TogglePreserveCase => {
                self.preserve_case = !self.preserve_case;
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SelectAllMatches => self.select_all_matches(),
            Command::FindHistory { back } => self.walk_find_history(back),
            Command::FindStep { forward } => {
                self.remember_find();
                self.find_step(forward)
            }
            Command::CloseFind => {
                self.remember_find();
                // A search still running for a find that would reveal its match finishes first: keys typed ahead
                // (the query, Enter, Escape) land where an instant search would have.
                let finishing = self.state.active().and_then(|t| t.find.as_ref()).is_some_and(|f| f.pending && f.reveal && f.error.is_none());
                if !finishing && let Some((tab, buffer)) = self.state.active().and_then(|t| Some((t.id, t.buffer?))) {
                    self.analysis.cancel_consumer(buffer, crate::analysis::Consumer::Find(tab));
                }
                if let Some(t) = self.active_mut() {
                    let find = t.find.take();
                    t.closing_find = find.filter(|_| finishing);
                }
                Effect { repaint: true, ..Effect::default() }
            }
            Command::ToggleFindOption(option) => {
                self.find_options = self.find_options.toggled(option);
                match self.state.active().and_then(|t| Some((t.id, t.find.as_ref()?.query.clone()))) {
                    Some((id, text)) => self.find_in(id, text, true),
                    None => Effect { repaint: true, ..Effect::default() },
                }
            }
            Command::SetReplaceText(text) => {
                self.replace_text = text;
                Effect { repaint: true, ..Effect::default() }
            }
            Command::ReplaceFind { all } => {
                self.remember_find();
                self.replace_find(all)
            }
            Command::ListMatches => match self.state.active().and_then(|t| t.find.as_ref()).map(|f| f.query.clone()) {
                Some(query) => {
                    self.remember_find();
                    self.command(Command::Search { query, scope: SearchIn::ActiveFile })
                }
                None => Effect::default(),
            },
            Command::GoToLine(at) => self.go_to_line(at),
            Command::SetRelativeLineNumbers(on) => {
                self.state.settings.relative_line_numbers = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetSaveOnLeave(on) => {
                self.state.settings.save_on_leave = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetMacWordMotion(on) => {
                self.state.settings.mac_word_motion = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetRankNearbyFiles(on) => {
                self.state.settings.rank_nearby_files = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetNameLetterSearch(on) => {
                self.state.settings.name_letter_search = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetAlwaysSelectOpenedFile(on) => {
                self.state.settings.always_select_opened_file = on;
                self.followed = None;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetInlineBlame(on) => {
                self.state.settings.inline_blame = on;
                self.save_settings();
                self.sync_inline_blame();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetVimEnabled(on) => self.set_vim_enabled(on),
            Command::VimKey(key) => self.vim_key(key),
            Command::SetSoftWrap(on) => {
                self.state.settings.soft_wrap = on;
                self.save_settings();
                for t in &mut self.state.tabs {
                    t.set_top(t.top_line, 0);
                    if on {
                        t.column = 0;
                    }
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::RevealInTree(rel) => {
                if let Some(effect) = self.archive_reveal(&rel) { return effect; }
                let changed = self.state.project.as_mut().is_some_and(|p| p.reveal(&rel) || p.reveal_folder(&rel));
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            Command::SetStickyScroll(on) => {
                self.state.settings.sticky_scroll = on;
                self.settings_changed_declarations()
            }
            Command::SetToolWindowBar(on) => {
                self.state.settings.tool_window_bar = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetBreadcrumbs(on) => {
                self.state.settings.breadcrumbs = on;
                self.settings_changed_declarations()
            }
            Command::SetHierarchyMarkers(on) => {
                self.state.settings.hierarchy_markers = on;
                self.save_settings();
                self.refresh_hierarchy(None);
                Effect { repaint: true, ..Effect::default() }
            }
            Command::HierarchyMark { line, up } => self.hierarchy_mark(line, up),
            Command::SetInlayTypes(on) => {
                self.state.settings.inlay_types = on;
                self.decorations_changed(Decor::Hints, on)
            }
            Command::SetInlayParameters(on) => {
                self.state.settings.inlay_parameters = on;
                self.decorations_changed(Decor::Hints, on)
            }
            Command::SetSemanticHighlighting(on) => {
                self.state.settings.semantic_highlighting = on;
                self.decorations_changed(Decor::Tokens, on)
            }
            Command::OpenAt { path, at } => {
                self.pending_goto = Some((normalized(&path), Goto::At(at)));
                let effect = self.command(Command::Open(path));
                self.apply_pending_goto();
                Effect { repaint: true, ..effect }
            }
            Command::SetTextSize { pane, cols, rows } => {
                let Some(old_size) = self.state.text_size(pane) else { return Effect::default() };
                let changed = old_size != (cols, rows);
                let rewrap = old_size.0 != cols;
                let goal = self.native.goal(pane, &self.state).cloned();
                let intent = changed.then(|| self.layout_intents[pane as usize].take()).flatten()
                    .filter(|intent| layout_intent_current(&self.state, intent));
                self.state.text_size[pane as usize] = (cols, rows);
                if rewrap {
                    // Wrapped rows change with the width: the top line stays, from its first row.
                    self.state.tabs.iter_mut().filter(|t| t.pane == pane).for_each(|t| t.set_top(t.top_line, 0));
                }
                let mut effect = Effect { repaint: rewrap && self.state.settings.soft_wrap, copy: None, ..Effect::default() };
                if changed {
                    self.native.regenerate(&self.state, pane);
                    if let Some(intent) = intent {
                        let resumed = self.resume_layout(intent);
                        effect.repaint |= resumed.repaint;
                        effect.copy = resumed.copy;
                    } else if let Some(goal) = goal {
                        let target = self.state.presentation_view(goal.tab).map(|view| {
                            let line = view.snapshot().line_of(goal.source);
                            (line, goal.source.saturating_sub(view.snapshot().reader_line_range(line).start))
                        });
                        if let Some((line, byte)) = target { self.bring_into_view(goal.tab, line, byte); }
                    }
                }
                effect
            }
            Command::RerunSearch => match self.state.results.as_ref().map(|r| (r.kind, r.query.clone(), r.scope.clone())) {
                Some((ResultsKind::Problems, _, _)) => self.show_problems(),
                Some((ResultsKind::Debug, _, _)) => self.show_debug_view(),
                Some((ResultsKind::Counterparts, _, _)) => Effect::default(),
                Some((ResultsKind::ProjectSyntax, _, _)) => self.check_project_syntax(),
                Some((ResultsKind::Text, query, scope)) => {
                    let pattern = self.state.results.as_ref().map(|r| r.pattern.clone()).unwrap_or_default();
                    self.search(query, scope, pattern)
                }
                Some((ResultsKind::Outline, _, _)) => self.outline(),
                Some((ResultsKind::Declarations, query, _)) => self.find_declarations(query),
                Some((ResultsKind::Symbols, query, _)) => self.symbols(query),
                Some((ResultsKind::Hierarchy, _, _)) => match self.state.results.as_ref().and_then(|r| r.hierarchy_direction()) {
                    Some(direction) => self.hierarchy_direction(direction),
                    None => Effect::default(),
                },
                Some((kind @ (ResultsKind::Supers | ResultsKind::Subclasses | ResultsKind::Overrides), _, _)) => {
                    let ask = match kind { ResultsKind::Supers => Ask::Super, ResultsKind::Subclasses => Ask::Subclasses, _ => Ask::Overrides };
                    let asked = self.state.results.as_ref().and_then(|r| r.asked.clone());
                    match asked.and_then(|(path, offset)| Some((self.state.tabs.iter().find(|t| t.source == path && t.loaded)?.id, offset))) {
                        Some((tab, offset)) => self.related_at(tab, offset, ask),
                        None => {
                            self.state.messages.push(format!("{}: open the file it was asked in to ask again", ask.label()));
                            Effect { repaint: true, copy: None, ..Effect::default() }
                        }
                    }
                }
                // The same question: about the place first asked about, in the snapshot a tab holds now.
                Some((kind @ (ResultsKind::Definitions | ResultsKind::Implementations | ResultsKind::TypeDefinitions | ResultsKind::Peek | ResultsKind::Usages | ResultsKind::FileSymbols), _, _)) => {
                    let ask = Ask::of(kind).unwrap_or(Ask::Definition);
                    let asked = self.state.results.as_ref().and_then(|r| r.asked.clone());
                    let doc = asked.as_ref().and_then(|(path, _)| self.state.tabs.iter().find(|t| t.source == *path && t.loaded).map(|t| t.id));
                    match (doc, asked) {
                        (Some(doc), Some((_, offset))) => self.ask_at(doc, offset, ask),
                        _ => {
                            self.state.messages.push(format!("{}: open the file it was asked in to ask again", ask.label()));
                            Effect { repaint: true, copy: None, ..Effect::default() }
                        }
                    }
                }
                None => Effect::default(),
            },
            Command::CloseResults => {
                let open = self.state.results.take().is_some();
                self.search_latest.fetch_add(1, Ordering::Relaxed); // stops a running search
                self.highlight_preview(); // and colouring its preview
                Effect { repaint: open, copy: None, ..Effect::default() }
            }
            Command::StopSearch => match self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Text && !r.done) {
                Some(r) => {
                    self.search_latest.fetch_add(1, Ordering::Relaxed); // its workers stop at their next file
                    self.project_query = None; // and no further steps are started, open documents included
                    r.done = true;
                    r.stopped = true;
                    r.rebuild_rows();
                    repaint
                }
                None => Effect::default(),
            },
            Command::FoldAllResults => match self.state.results.as_mut().filter(|r| !r.hidden && r.grouped()) {
                Some(r) => {
                    // Fold everything unless everything already is; then unfold all.
                    if !r.all_folded() {
                        let groups: Vec<_> = r.row_dirs.iter().map(|d| search::Group::Dir(d.clone())).chain(r.hits.iter().map(|h| search::Group::File(h.path.clone()))).collect();
                        r.collapsed.extend(groups);
                    } else {
                        r.collapsed.clear();
                    }
                    r.rebuild_rows();
                    repaint
                }
                None => Effect::default(),
            },
            Command::StepResult { forward } => {
                let Some(r) = self.state.results.as_ref().filter(|r| !r.hits.is_empty()) else { return Effect::default() };
                let n = r.hits.len();
                let to = match r.selected {
                    None if forward => 0,
                    None => n - 1,
                    Some(at) if forward => (at + 1) % n,
                    Some(at) => (at + n - 1) % n,
                };
                self.command(Command::RevealResult(to));
                self.select_result(to);
                self.validate_result(to)
            }
            Command::ResultsHistory { back } => {
                let (from, to) = if back { (&mut self.results_back, &mut self.results_forward) } else { (&mut self.results_forward, &mut self.results_back) };
                let Some(mut shown) = from.pop() else { return Effect::default() };
                if let Some(current) = self.state.results.take() { to.push(Self::archived(current)); }
                shown.hidden = false;
                // The list shown is the current one: its line colours are made again, and the archived list's
                // workers stop.
                self.search_latest.store(shown.id, Ordering::Relaxed);
                let selected = shown.selected.unwrap_or(0);
                let empty = shown.hits.is_empty();
                self.state.results = Some(shown);
                if empty { repaint } else { self.select_result(selected) }
            }
            Command::ToggleResults => match self.state.results.as_mut() {
                Some(r) => {
                    r.hidden = !r.hidden;
                    repaint
                }
                None => Effect::default(),
            },
            Command::Outline => self.outline(),
            Command::FindDeclarations(query) => self.find_declarations(query),
            Command::SelectResult(i) if self.state.results.as_ref().is_some_and(|r| r.kind == ResultsKind::Debug) => self.debug_row(i, false),
            Command::OpenResult(i) if self.state.results.as_ref().is_some_and(|r| r.kind == ResultsKind::Debug) => self.debug_row(i, true),
            Command::SelectResult(i) => self.select_result(i),
            Command::OpenResult(i) => self.validate_result(i),
            Command::ClampColumn { viewport, max } => {
                if !viewport.current(&self.state, &self.native) { return Effect::default(); }
                let tab = viewport.tab();
                match self.state.display_tab_mut(tab) {
                    Some(t) if t.column > max => { t.column = max; repaint }
                    _ => Effect::default(),
                }
            }
            Command::ScrollColumn(column) => match self.active_mut() {
                Some(t) if t.column != column => {
                    t.column = column;
                    repaint
                }
                _ => Effect::default(),
            },
            Command::SaveWorkspace => { self.checkpoint_workspace(); self.places_saver.flush(); Effect::default() }
            Command::SetExplorer(explorer) => { self.state.explorer = explorer; repaint }
            // The folder already open keeps its tabs, index and language servers; it may have become a repository since.
            Command::OpenRoot(root) if self.state.project.as_ref().is_some_and(|p| p.root() == normalized(&root)) => {
                if self.state.repo.is_none() { self.state.repo_anchor = None; self.sync_repo(); }
                repaint
            }
            Command::OpenRoot(root) => self.prepare_transition(transition_work::Transition::Root(root)),
            Command::ActivateTree { path, retain } => self.activate_tree(path, retain),
            Command::ExplorerSearch(input) => self.explorer_search(input),
            Command::ToggleDir(dir) => {
                if let Some(effect) = self.activate_archive_tree(&dir, false) { return effect; }
                self.state.explorer_search = Default::default();
                if self.state.libraries.rows().iter().any(|r| r.path.as_ref() == dir) {
                    let requests = self.state.libraries.toggle(&dir, self.state.settings.folders_first);
                    self.read_libraries(requests);
                    return repaint;
                }
                let changed = self.state.project.as_mut().is_some_and(|p| p.toggle(&dir));
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            Command::Locate => {
                if let Some(path) = self.state.active().map(|tab| tab.source.to_string_lossy().into_owned())
                    && let Some(effect) = self.archive_reveal(&path) { return effect; }
                if let Some(path) = self.state.active().map(|t| t.source.clone()) && self.state.libraries.contains(&path) {
                    let requests = self.state.libraries.reveal(&path, self.state.settings.folders_first);
                    self.read_libraries(requests);
                    return repaint;
                }
                let rel = self.state.active_in_tree();
                let changed = rel.zip(self.state.project.as_mut()).is_some_and(|(rel, p)| p.reveal(&rel));
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            Command::SetFoldersFirst(on) => {
                if self.state.settings.folders_first == on {
                    return Effect::default();
                }
                self.state.explorer_search = Default::default();
                self.state.settings.folders_first = on;
                self.state.libraries.rebuild(on);
                if let Some(p) = &mut self.state.project {
                    p.set_folders_first(on);
                }
                self.save_settings();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::Split(split) => {
                let was = self.state.settings.split.replace(split);
                self.save_settings();
                // A result has one tab: it goes to the new pane, and the code it is about stays.
                if was.is_none() && let Some(id) = self.state.active().filter(|t| t.is_canvas()).map(Tab::id) { return self.move_tab(id, 1 - self.state.focused, 0); }
                if was.is_none() && let Some(t) = self.state.active() {
                    // The new pane shows the active source too, at the same place, sharing its snapshot.
                    let pane = 1 - self.state.focused;
                    self.next_tab += 1;
                    let copy = t.duplicate(TabId(self.next_tab), pane);
                    self.state.other = Some(copy.id);
                    self.other_current.store(self.state.source(copy.id).map_or(0, |s| s.key().version), Ordering::Relaxed);
                    let id = copy.id;
                    self.state.tabs.push(copy);
                    self.focus_pane(pane);
                    self.annotate(id);
                }
                repaint
            }
            Command::Unsplit => self.prepare_close(crate::close::Intent::Unsplit, None),
            Command::FocusPane(pane) => Effect { repaint: self.focus_pane(pane), copy: None, ..Effect::default() },
            Command::MoveTab { tab, pane, index } => self.move_tab(tab, pane, index),
            Command::SetLayout(layout) => {
                if self.state.settings.layout != layout {
                    self.state.settings.layout = layout;
                    self.save_settings();
                }
                repaint
            }
            Command::ResizeAnnotations { width, commit } => {
                self.state.settings.layout.annotation_width = Some(width.clamp(12, 80) as u32);
                if commit { self.save_settings(); }
                repaint
            }
            Command::FindFile(query) => {
                let Some(p) = &mut self.state.project else { return Effect::default() };
                if p.finder.as_ref().is_some_and(|f| f.query == query) {
                    return Effect::default();
                }
                p.finder = Some(Finder { query, hits: Vec::new(), matched: 0, searched: 0, ready: false });
                self.rank();
                repaint
            }
            Command::CloseFinder => {
                let Some(p) = &mut self.state.project else { return Effect::default() };
                let open = p.finder.take().is_some();
                self.query_latest.fetch_add(1, Ordering::Relaxed); // stops a running ranking
                Effect { repaint: open, copy: None, ..Effect::default() }
            }
            Command::Reload if self.disabled(CommandId::Reload).is_some() => Effect::default(),
            Command::Reload => match self.state.active.filter(|_| self.state.current_source().is_some()) {
                Some(tab) => self.prepare_transition(transition_work::Transition::Reload(tab)),
                None => Effect::default(),
            },
            Command::Select(s) => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                let clamp = |b: usize| doc.floor_char_boundary(b);
                let s = Selection { anchor: clamp(s.anchor), head: clamp(s.head) };
                let changed = t.selection() != Some(s) || !t.extra_selections().is_empty();
                t.place_selection(Some(s));
                t.approximate = false;
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            c @ (Command::OpenBranches | Command::OpenWorktrees | Command::OpenRevisions | Command::CompareBranchWith(_)) => {
                let (worktrees_only, revisions_only) = (matches!(c, Command::OpenWorktrees), matches!(c, Command::OpenRevisions | Command::CompareBranchWith(_)));
                let compare_left = match &c { Command::CompareBranchWith(left) => Some(left.clone()), _ => None };
                let id = match c { Command::OpenWorktrees => CommandId::CompareWithWorktree, Command::OpenRevisions | Command::CompareBranchWith(_) => CommandId::CompareWithRevision, _ => CommandId::GitBranches };
                if self.disabled(id).is_some() {
                    return Effect::default();
                }
                let Some(root) = self.state.repo.as_ref().map(|r| r.root.clone()) else { return Effect::default() };
                let mut view = crate::branches::BranchesView { loading: true, worktrees_only, revisions_only, compare_left, ..Default::default() };
                if let Some((_, refs, worktrees)) = self.branches_cache.as_ref().filter(|(cached, _, _)| *cached == root) {
                    view.refs = refs.clone();
                    view.refs.current = self.state.repo.as_ref().and_then(|r| r.head.branch.clone());
                    view.worktrees = worktrees.clone();
                    view.has_snapshot = true;
                }
                self.state.branches = Some(view);
                let request = self.branches_requests.fetch_add(1, Ordering::Relaxed) + 1;
                let (latest, tx) = (self.branches_requests.clone(), self.tx.clone());
                self.jobs.submit(Priority::Visible, move || {
                    if latest.load(Ordering::Relaxed) != request { return; }
                    let refs = if worktrees_only { Ok(Default::default()) } else { lenz_content::branches::refs(&root) };
                    let result = refs.and_then(|r| {
                        if latest.load(Ordering::Relaxed) != request { return Err("superseded".into()); }
                        // This is a navigation inventory: do not enumerate changed/untracked files
                        // in every worktree just to let the user choose a branch.
                        let worktrees = if revisions_only { Vec::new() } else { lenz_content::branches::worktree_list(&root)? };
                        Ok((r, worktrees))
                    });
                    let listed = result.is_ok();
                    if latest.load(Ordering::Relaxed) == request {
                        let _ = tx.send_blocking(Completion::Branches { request, root: root.clone(), result });
                    }
                    // The lists show first; how far each branch is from its upstream follows (git walks history).
                    if listed && !worktrees_only && latest.load(Ordering::Relaxed) == request {
                        let result = lenz_content::branches::tracking(&root);
                        if latest.load(Ordering::Relaxed) == request {
                            let _ = tx.send_blocking(Completion::BranchTracking { request, root, result });
                        }
                    }
                });
                repaint
            }
            Command::CloseBranches => {
                self.branches_requests.fetch_add(1, Ordering::Relaxed);
                Effect { repaint: self.state.branches.take().is_some(), copy: None, ..Effect::default() }
            }
            Command::ToggleBranchFolder(section, name) => {
                let folders = &mut self.state.branch_folders;
                match folders.iter().position(|(s, n)| *s == section && *n == name) {
                    Some(at) => { folders.remove(at); }
                    None => folders.push((section, name)),
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::ToggleFavoriteBranch(name) => {
                let Some(key) = self.state.repo.as_ref().map(crate::branches::Repo::common_dir) else { return Effect::default() };
                let favorites = &mut self.state.settings.favorite_branches;
                let set = favorites.entry(key.clone()).or_default();
                if !set.remove(&name) { set.insert(name); }
                if set.is_empty() { favorites.remove(&key); }
                self.save_settings();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::ExpandBranches(section) => {
                let Some(v) = self.state.branches.as_mut().filter(|v| !v.expanded.contains(&section)) else { return Effect::default() };
                v.expanded.push(section);
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::MarkTreeRow { path, selected } => {
                if path.contains("://") {
                    self.state.messages.push("This entry has no file on disk, so it cannot be selected with others".into());
                    return repaint;
                }
                let selected = selected.filter(|s| !s.contains("://"));
                self.state.tree_range = None;
                let marks = &mut self.state.tree_marks;
                if let Some(at) = marks.iter().position(|m| *m == path) {
                    marks.remove(at);
                } else {
                    // The first Ctrl+click keeps the selected entry too, as a selection would.
                    if marks.is_empty() && let Some(sel) = selected.filter(|s| *s != path) {
                        marks.push(sel);
                    }
                    marks.push(path);
                }
                repaint
            }
            Command::MarkTreeRange { selected, to } => {
                let start = match self.state.tree_range.take() {
                    Some((start, end)) if Some(&end) == selected.as_ref() => start,
                    _ => selected.unwrap_or_else(|| to.clone()),
                };
                let at = |path: &Arc<str>| self.state.tree_rows().position(|r| r.path == *path);
                let Some(end) = at(&to) else { return Effect::default() };
                let (first, last) = at(&start).map_or((end, end), |start| (start.min(end), start.max(end)));
                let marks = self.state.tree_rows().skip(first).take(last - first + 1).map(|r| r.path.clone())
                    .filter(|path| !path.contains("://") && !self.state.archive_tree.is_virtual(path)).collect();
                self.state.tree_marks = marks;
                self.state.tree_range = Some((start, to));
                repaint
            }
            Command::ClearTreeMarks => {
                self.state.tree_range = None;
                Effect { repaint: !std::mem::take(&mut self.state.tree_marks).is_empty(), copy: None, ..Effect::default() }
            }
            Command::Checkout(target) => self.prepare_transition(transition_work::Transition::Checkout(crate::branches::Retry::Checkout(target), lenz_content::branches::Mode::Normal)),
            Command::CheckoutChoice(choice) => {
                use crate::branches::CheckoutChoice as C;
                let Some(p) = self.state.checkout_problem.clone() else { return Effect::default() };
                if !self.checkout_choices().iter().any(|c| c.1 == choice) {
                    return Effect::default();
                }
                match choice {
                    C::Cancel => self.state.checkout_problem = None,
                    C::Smart => {
                        self.state.checkout_problem = None;
                        return self.prepare_transition(transition_work::Transition::Checkout(p.retry, lenz_content::branches::Mode::Smart));
                    }
                    C::Force => {
                        let Some(root) = self.state.repo.as_ref().map(|r| r.root.clone()) else { return Effect::default() };
                        match lenz_content::branches::discarded_by_force(&root) {
                            Ok(files) => self.state.checkout_problem = Some(crate::branches::CheckoutProblem { discards: Some(files), ..p }),
                            Err(e) => {
                                self.state.checkout_problem = None;
                                self.state.messages.push(e);
                            }
                        }
                    }
                    C::ConfirmForce => {
                        self.state.checkout_problem = None;
                        return self.prepare_transition(transition_work::Transition::Checkout(p.retry, lenz_content::branches::Mode::Force));
                    }
                }
                repaint
            }
            Command::NewBranch { name, from, checkout: true } => self.prepare_transition(transition_work::Transition::Checkout(crate::branches::Retry::NewBranch { name: name.trim().to_string(), from }, lenz_content::branches::Mode::Normal)),
            Command::NewBranch { name, from, checkout: false } => {
                let Some(root) = self.writable_repo() else { return repaint };
                let request = self.begin_checkout();
                let tx = self.tx.clone();
                self.jobs.submit(Priority::Visible, move || {
                    let name = name.trim().to_string();
                    let result = lenz_content::branches::create_branch(&root, &name, from.as_deref(), false, lenz_content::branches::Mode::Normal);
                    let _ = tx.send_blocking(Completion::CheckedOut { request, root, label: name, made: true, result });
                });
                repaint
            }
            Command::OpenWorktree(path) => self.command(Command::OpenRoot(path)),
            Command::SetAnnotate(on) => {
                if on && self.disabled(CommandId::AnnotateBlame).is_some() {
                    return Effect::default();
                }
                let Some(t) = self.active_mut() else { return Effect::default() };
                if on == t.annotating() {
                    return Effect::default();
                }
                // Inline blame's attribution becomes the column's, and stays when the column goes (it drops it
                // itself once it is off).
                match (on, t.blame.as_mut()) {
                    (_, Some(b)) => b.column = on,
                    (true, None) => t.blame = Some(crate::blame::Blame::new()),
                    (false, None) => {}
                }
                let id = t.id;
                if !on && !self.state.settings.inline_blame {
                    if let Some(t) = self.tab_mut(id) { t.blame = None; }
                    if let Some(buffer) = self.tab_mut(id).and_then(|t| t.buffer) { self.analysis.cancel_consumer(buffer, crate::analysis::Consumer::Blame(id)); }
                }
                self.annotate(id);
                repaint
            }
            Command::ShowCommitAt { tab, line } => {
                let Some(doc) = self.state.source(tab).cloned() else { return Effect::default() };
                let Some(t) = self.tab_mut(tab) else { return Effect::default() };
                let Some(b) = t.blame.as_ref().filter(|b| b.done && b.error.is_none() && b.matches(&doc)) else { return Effect::default() };
                let (Some(Some(commit)), Some(root)) = (b.lines.get(line), b.root.clone()) else { return Effect::default() };
                if !commit.is_committed() {
                    return Effect::default();
                }
                let sha = commit.sha.clone();
                let start = doc.reader_line_range(line).start;
                t.place_selection(Some(Selection { anchor: start, head: start }));
                self.commit_requests += 1;
                let (request, tx) = (self.commit_requests, self.tx.clone());
                self.state.commit = Some(crate::blame::CommitPopup { tab, sha: sha.clone(), root: root.clone(), details: None, request });
                self.jobs.submit(Priority::Visible, move || {
                    let _ = tx.send_blocking(Completion::CommitLoaded { request, result: lenz_content::blame::commit_details(&root, &sha) });
                });
                repaint
            }
            Command::CloseCommit => Effect { repaint: self.state.commit.take().is_some(), copy: None, ..Effect::default() },
            Command::CopyRevision => match self.commit_target() {
                Ok((sha, _)) => {
                    self.state.messages.push(format!("Copied {}", sha.get(..7).unwrap_or(&sha)));
                    Effect { repaint: true, copy: Some(sha), ..Effect::default() }
                }
                Err(_) => Effect::default(),
            },
            Command::ClickSelect { at, clicks } => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let at = doc.floor_char_boundary(at);
                let s = match clicks {
                    0 | 1 => Selection { anchor: at, head: at },
                    _ => {
                        let word = doc.word_at(at);
                        Selection { anchor: word.start, head: word.end }
                    }
                };
                let effect = self.command(Command::Select(s));
                match clicks {
                    0..=2 => effect,
                    _ => {
                        self.click_extend = true;
                        Effect { repaint: effect.repaint | self.command(Command::ExtendSelection).repaint, copy: None, ..Effect::default() }
                    }
                }
            }
            Command::MoveCaret(motion) => {
                if matches!(self.state.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return Effect::default(); }
                let cols = self.state.active().and_then(|t| self.state.wrap_cols(t));
                let Some(doc) = self.state.current() else { return Effect::default() };
                let wrapped = if matches!(motion, Motion::Up | Motion::Down) {
                    let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
                    match layout_moved(&view, view.tab().selection().map(|selection| selection.head), motion == Motion::Down, cols) {
                        crate::layout::Query::Ready(head) => Some(head),
                        crate::layout::Query::Pending(work) => return self.defer_layout(view.tab().id(), work, LayoutPurpose::Command(Command::MoveCaret(motion))),
                    }
                } else { None };
                let spaces = self.state.settings.mac_word_motion;
                let Some(t) = self.active_mut() else { return Effect::default() };
                if doc.source_meta().image().is_some() && !t.image_source { return Effect::default(); }
                let s = t.selection().unwrap_or_else(|| {
                    let origin = if cols.is_none() { doc.reader_line_range(t.top_line).start } else { 0 };
                    Selection { anchor: origin, head: origin }
                });
                let visible = t.visible_for(&doc);
                let line = doc.line_of(s.head);
                let range = doc.reader_line_range(line);
                let head = match motion {
                    Motion::Left if s.anchor != s.head => s.anchor.min(s.head),
                    Motion::Right if s.anchor != s.head => s.anchor.max(s.head),
                    Motion::Left if s.head <= range.start && line > 0 => doc.reader_line_range(visible.step(line,-1)).end,
                    Motion::Right if s.head >= range.end && visible.step(line,1) > line => doc.reader_line_range(visible.step(line,1)).start,
                    Motion::Up | Motion::Down => wrapped.unwrap_or_else(|| moved(&doc, &visible, s.head, motion, spaces)),
                    _ => moved(&doc, &visible, s.head, motion, spaces),
                };
                let head = if visible.hidden(doc.line_of(head)) { doc.reader_line_range(visible.shown(doc.line_of(head))).end } else { head };
                t.place_selection(Some(Selection {anchor:head,head}));
                t.approximate = false;
                t.show_head(&doc);
                repaint
            }
            Command::Extend(motion) => {
                let wrap_cols = self.state.active().and_then(|t| self.state.wrap_cols(t));
                let cols = wrap_cols.filter(|_| matches!(motion, Motion::Up | Motion::Down));
                let Some(doc) = self.state.current() else { return Effect::default() };
                let wrapped = if let Some(cols) = cols {
                    let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
                    match layout_moved(&view, Some(view.tab().selection().map_or(0, |selection| selection.head)), motion == Motion::Down, Some(cols)) {
                        crate::layout::Query::Ready(head) => Some(head),
                        crate::layout::Query::Pending(work) => return self.defer_layout(view.tab().id(), work, LayoutPurpose::Command(Command::Extend(motion))),
                    }
                } else { None };
                let spaces = self.state.settings.mac_word_motion;
                let Some(t) = self.active_mut() else { return Effect::default() };
                let s = t.selection().unwrap_or_else(|| {
                    let origin = if wrap_cols.is_none() { doc.reader_line_range(t.top_line).start } else { 0 };
                    Selection { anchor: origin, head: origin }
                });
                let head = wrapped.unwrap_or_else(|| moved(&doc, &t.visible_for(&doc), s.head, motion, spaces));
                let line = doc.line_of(head);
                // Keep the head on screen as far as the core knows the view: at or below the top line, and below the
                // sticky lines.
                t.top_line = t.top_line.min(line);
                t.place_selection(Some(Selection { head, ..s }));
                repaint
            }
            Command::ExtendSelection if self.disabled(CommandId::ExtendSelection).is_some() => Effect::default(),
            Command::ShrinkSelection => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                // Only while the expansion's last selection is still the tab's.
                let current = t.selection();
                let Some(e) = t.expansion.as_mut().filter(|e| Some(e.current()) == current) else { return Effect::default() };
                match e.shrink() {
                    Some(s) => {
                        t.place_selection(Some(s));
                        t.show_head(&doc);
                        repaint
                    }
                    None => Effect::default(),
                }
            }
            Command::ExtendSelection => {
                let reveal = !std::mem::take(&mut self.click_extend);
                let Some(snapshot) = self.state.current() else { return Effect::default() };
                let version = snapshot.key().version;
                let Some(t) = self.active_mut() else { return Effect::default() };
                let from = t.selection().unwrap_or(Selection { anchor: 0, head: 0 });
                if let Some(e) = t.expansion.as_mut().filter(|e| e.version == version && e.current() == from) {
                    return match e.extend() {
                        Some(next) => { t.place_selection(Some(next)); if reveal { t.show_head(&snapshot); } repaint }
                        None => Effect::default(),
                    };
                }
                let id = t.id;
                if self.expanding.is_some_and(|(tab, v, s, ..)| tab == id && v == version && s == from) { return Effect::default(); }
                let lang = snapshot.language().filter(|_| !snapshot.is_large());
                if lang.is_none() && let Some(steps) = crate::expand::snapshot_fallback_steps(&snapshot, from.range()) {
                    return self.start_expansion(id, version, from, steps, reveal);
                }
                let request = self.expand_latest.fetch_add(1, Ordering::Relaxed) + 1;
                self.expanding = Some((id, version, from, request, reveal));
                let loaded = self.state.sources.buffers[&snapshot.key().buffer].document.clone();
                let input = crate::analysis::Input::new(snapshot, loaded, self.project_generation.load(Ordering::Acquire), true);
                let (latest, range) = (self.expand_latest.clone(), from.range());
                self.analysis.request(input, crate::analysis::Consumer::Selection(id), request, Priority::Visible, move |doc, lease| {
                    let current = lease.cancellation();
                    let steps = lang.and_then(|lang| highlight::selection_steps_while(lang, doc.text().clone(), range.clone(), move || current() && latest.load(Ordering::Acquire) == request))
                        .unwrap_or_else(|| crate::expand::fallback_steps(&doc, range));
                    lease.send(Completion::SelectionSteps { request, steps: Some(steps) });
                });
                Effect::default()
            }
            Command::SelectAll => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                t.place_selection(Some(Selection { anchor: 0, head: doc.len_bytes() }));
                repaint
            }
            Command::CopyPath { line } => {
                let Some(t) = self.state.active().filter(|t| !t.untitled()) else { return Effect::default() };
                let path = match self.state.project.as_ref().and_then(|p| t.source.strip_prefix(p.root()).ok()) {
                    Some(relative) => relative.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                    None => t.source.to_string_lossy().into_owned(),
                };
                let at = self.state.view(t.id).map_or(0, |view| t.selection().map_or(0, |s| view.snapshot().line_of(s.head)) + 1);
                Effect { repaint: false, copy: Some(if line { format!("{path}:{at}") } else { path }), ..Effect::default() }
            }
            Command::CopyReference => {
                let Some(t) = self.state.active().filter(|t| !t.untitled()) else { return Effect::default() };
                let relative = self.state.project.as_ref().and_then(|p| t.source.strip_prefix(p.root()).ok())
                    .map(|relative| relative.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
                let reference = self.state.view(t.id).and_then(|view| {
                    let doc = view.snapshot();
                    let at = t.selection().map_or_else(|| doc.reader_line_range(t.top_line).start, |s| s.head);
                    match view.declarations() {
                        Some(declarations) => crate::reference::qualified_name(doc, declarations, at, relative.as_deref()),
                        // Right after an edit the declarations are still being extracted: this explicit action
                        // extracts them once itself rather than copy a path where a name was asked for.
                        None if !doc.is_large() => {
                            let text: Arc<str> = doc.copy_range(0..doc.len_bytes())?.into();
                            let declarations = lenz_content::highlight::declarations_while(doc.language()?, text, || true)?;
                            crate::reference::qualified_name(doc, &declarations, at, relative.as_deref())
                        }
                        None => None,
                    }
                });
                match reference {
                    Some(name) => Effect { repaint: false, copy: Some(name), ..Effect::default() },
                    None => self.command(Command::CopyPath { line: true }),
                }
            }
            Command::GoToTest => {
                let Some((root, rel, found)) = self.state.active().filter(|t| !t.untitled()).and_then(|t| {
                    let project = self.state.project.as_ref()?;
                    let rel = project.relative(&t.source)?;
                    let paths = project.paths();
                    Some((project.root().to_owned(), rel.clone(), crate::relevant::counterparts(&rel, paths.iter().map(|p| &**p))))
                }) else { return Effect::default() };
                match found {
                    Ok(found) => {
                        // Equally good candidates: the first by path opens, and the others are named.
                        let others = found.candidates.iter().take(found.best).skip(1).map(String::as_str).collect::<Vec<_>>().join(", ");
                        let Some(other) = found.candidates.first() else { return Effect::default() };
                        let effect = self.command(Command::Open(root.join(other)));
                        // After opening: showing another file clears the messages.
                        if !others.is_empty() {
                            self.state.messages.push(format!("Go to Test: also {others}"));
                            // The tied candidates, to choose another in the results panel.
                            let tied: Vec<String> = found.candidates.iter().take(found.best).cloned().collect();
                            self.show_counterparts(&rel, &tied);
                        }
                        effect
                    }
                    Err(why) => {
                        let name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
                        let create = if self.disabled(CommandId::CreateTest).is_none() { "; Create Test makes one" } else { "" };
                        self.state.messages.push(format!("Go to Test: {why}: {name}{create}"));
                        Effect { repaint: true, ..Effect::default() }
                    }
                }
            }
            Command::CreateTest => self.create_test(),
            Command::CreateTestAt { path } => self.create_test_at(&path),
            Command::RunTests(scope) => self.run_tests(scope),
            Command::Launch { name, debug } => self.launch_named(&name, debug),
            Command::LaunchFile { debug } => self.launch_file(debug),
            Command::DebugTests(scope) => self.debug_tests(scope),
            Command::Relaunch(on) => self.relaunch(&on),
            Command::SelectRunConfiguration(name) => self.select_run_configuration(name),
            Command::LaunchSelected { debug } => self.launch_selected(debug),
            Command::StopLaunch(on) => self.stop_launch(&on),
            Command::ToggleBreakpoint { line } => self.toggle_breakpoint(line),
            Command::ClearBreakpoints => self.clear_breakpoints(),
            Command::Debug(c) => self.debug_command(c),
            Command::SetStopOnExceptions(on) => self.set_stop_on_exceptions(on),
            Command::SetInlineValues(on) => {
                self.state.settings.inline_values = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetBreakpointsMuted(on) => self.set_breakpoints_muted(on),
            Command::ToggleToolWindow(tool) => self.toggle_tool_window(tool),
            Command::SetFocusOnBreakpoint(on) => {
                self.state.settings.focus_on_breakpoint = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SetBreakpointCondition(c) => self.edit_caret_breakpoint(|b| b.condition = c.filter(|c| !c.trim().is_empty())),
            Command::SetLogpoint(m) => self.edit_caret_breakpoint(|b| b.log_message = m.filter(|m| !m.trim().is_empty())),
            Command::SetBreakpointHitCount(h) => match h.map(|h| h.trim().to_owned()).filter(|h| !h.is_empty()) {
                Some(h) => match crate::breakpoints::hit_count_meaning(&h) {
                    Ok(_) => self.edit_caret_breakpoint(|b| b.hit_condition = Some(h)),
                    Err(why) => { self.state.messages.push(why.to_owned()); Effect { repaint: true, ..Effect::default() } }
                },
                None => self.edit_caret_breakpoint(|b| b.hit_condition = None),
            },
            Command::ToggleBreakpointEnabled => self.edit_caret_breakpoint(|b| b.enabled = !b.enabled),
            Command::OpenRunConfigurationFile => self.edit_run_configurations(),
            Command::ImportRunConfigurations => self.import_run_configurations(),
            Command::RunDialog(c) => self.run_dialog_command(c),
            Command::Tools(c) => self.tools(c),
            Command::Attach { socket } => self.attach_debugger(socket),
            Command::RerunTests { failed } => self.rerun_tests(failed),
            Command::StopTestRun => self.stop_tests(),
            Command::ShowTestResults => self.show_test_results(),
            Command::Tests(c) => self.test_view_command(c),
            Command::StepTestFailure { forward } => self.step_failure(forward),
            Command::RunChangedTests { branch } => self.run_changed_tests(branch),
            Command::SetOpenDiffOnMismatch(on) => {
                self.state.settings.open_test_difference = on;
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::CopyText(text) => Effect { repaint: false, copy: (!text.is_empty()).then_some(text), ..Effect::default() },
            Command::Notice(text) => {
                self.state.messages.push(text);
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::Cut => self.cut(),
            Command::Indent { outdent } => self.indent_selection(outdent),
            Command::ToggleComment => self.toggle_comment(),
            Command::MoveLines { down } => self.move_lines(down),
            Command::DuplicateLines { down } => self.duplicate_lines(down),
            Command::DeleteLines => self.delete_lines(),
            Command::InsertText { text, kind } => self.insert_text(text, kind),
            Command::AddCursorBelow => self.add_cursor(true),
            Command::AddCursorAbove => self.add_cursor(false),
            Command::SelectNextOccurrence => self.select_next_occurrence(),
            Command::CollapseSelections => self.collapse_selections(),
            Command::Paste(text) => self.paste(text),
            Command::Delete { backward, word } => self.delete(backward, word),
            Command::SetReadOnly(on) => self.set_read_only(on),
            Command::Copy => {
                if let Some(table) = self.state.active().and_then(|tab| tab.csv.as_ref()) {
                    return Effect { copy: table.input.as_ref().map(|input| input.value.clone()).or_else(|| (!table.pending && table.row_count() > 0).then(|| table.cell(table.row, table.column))), ..Effect::default() };
                }
                let Some(view) = self.state.active().and_then(|t| self.state.view(t.id)) else { return Effect::default() };
                let doc = view.snapshot();
                let selections: Vec<_> = view.tab().selections().collect();
                // Carets alone copy their whole lines (each once, with its ending), which paste back as lines.
                if !selections.is_empty() && selections.iter().all(|s| s.range().is_empty()) {
                    let mut lines: Vec<usize> = selections.iter().map(|s| doc.line_of(s.head)).collect();
                    lines.sort_unstable();
                    lines.dedup();
                    let text: String = lines.into_iter().filter_map(|l| doc.line_with_ending(l)).filter_map(|r| doc.copy_range(r)).collect();
                    self.line_clipboard = (!text.is_empty()).then(|| text.clone());
                    return Effect { repaint: false, copy: (!text.is_empty()).then_some(text), ..Effect::default() };
                }
                self.line_clipboard = None;
                // Several selections copy one per line, as Cut does; an empty one contributes nothing.
                if selections.len() > 1 {
                    let text = selections.iter().filter(|s| !s.range().is_empty()).filter_map(|s| doc.copy_range(s.range())).collect::<Vec<_>>().join("\n");
                    return Effect { repaint: false, copy: (!text.is_empty()).then_some(text), ..Effect::default() };
                }
                let Some(s) = selections.first().copied() else { return Effect::default() };
                Effect { repaint: false, copy: doc.copy_range(s.range()), ..Effect::default() }
            }
            Command::Scroll(top) => {
                let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
                let line = view.visible().shown(top.min(view.line_count().saturating_sub(1)));
                let row = if top == usize::MAX && let Some(cols) = self.state.wrap_cols(view.tab()) {
                    match view.layout_last(line, Some(cols)) {
                        crate::layout::Query::Ready(last) => last.map_or(0, |row| row.index),
                        crate::layout::Query::Pending(work) => return self.defer_layout(view.tab().id(), work, LayoutPurpose::Command(Command::Scroll(top))),
                    }
                } else { 0 };
                let Some(tab) = self.active_mut() else { return Effect::default() };
                let changed = (tab.top_line(), tab.top_row()) != (line, row) || tab.approximate;
                tab.set_top(line, row); tab.approximate = false;
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            Command::ScrollRows(rows) => {
                let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
                let (top, row) = match self.state.wrap_cols(view.tab()) {
                    Some(cols) => match view.layout_step((view.tab().top_line(), view.tab().top_row()), rows, cols) {
                        crate::layout::Query::Ready(top) => top,
                        crate::layout::Query::Pending(work) => return self.defer_layout(view.tab().id(), work, LayoutPurpose::Command(Command::ScrollRows(rows))),
                    },
                    None => (view.visible().step(view.tab().top_line(), rows), 0),
                };
                let Some(t) = self.active_mut() else { return Effect::default() };
                let changed = (t.top_line, t.top_row()) != (top, row) || t.approximate;
                t.set_top(top, row);
                t.approximate = false;
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            Command::Collapse | Command::Expand | Command::CollapseAll | Command::ExpandAll | Command::CollapseCommentsImports | Command::ToggleFold(_)
                if self.fold_unavailable().is_some() =>
            {
                Effect::default()
            }
            Command::Collapse => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                let Some(folds) = t.folds.clone() else { return Effect::default() };
                // The caret's row (a selection's head may be on a hidden line).
                let line = t.visible_for(&doc).shown(t.selection().map_or(t.top_line, |s| doc.line_of(s.head)));
                // The innermost open region holding the line: regions are sorted by first line, so the last that holds it.
                let open = folds.regions.iter().rev().find(|f| f.first as usize <= line && line <= f.last as usize && t.collapsed.get(f.first as usize) != Some(f.kind));
                let Some(f) = open.copied() else { return Effect::default() };
                t.collapsed.insert(f.first as usize, f.kind);
                t.leave_hidden(&doc);
                repaint
            }
            Command::Expand => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                let line = t.visible_for(&doc).shown(t.selection().map_or(t.top_line, |s| doc.line_of(s.head)));
                Effect { repaint: t.collapsed.remove(line), copy: None, ..Effect::default() }
            }
            Command::CollapseAll | Command::CollapseCommentsImports => {
                let only_runs = command == Command::CollapseCommentsImports;
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                let Some(folds) = t.folds.clone() else { return Effect::default() };
                for f in folds.regions.iter().filter(|f| !only_runs || f.kind != FoldKind::Block) {
                    t.collapsed.insert(f.first as usize, f.kind);
                }
                t.leave_hidden(&doc);
                repaint
            }
            Command::ExpandAll => {
                let Some(t) = self.active_mut() else { return Effect::default() };
                Effect { repaint: t.collapsed.clear(), copy: None, ..Effect::default() }
            }
            Command::ToggleFold(line) => {
                let Some(doc) = self.state.current() else { return Effect::default() };
                let Some(t) = self.active_mut() else { return Effect::default() };
                let Some((f, collapsed)) = t.fold_at(line) else { return Effect::default() };
                if collapsed {
                    t.collapsed.remove(line);
                } else {
                    t.collapsed.insert(line, f.kind);
                    t.leave_hidden(&doc);
                }
                repaint
            }
            Command::Theme(c) => {
                if matches!(c, ThemeCommand::Select(_)) { self.theme_preview = None; }
                let effect = self.themes.execute(c);
                self.theme_effect(effect)
            }
            Command::PreviewTheme(id) => {
                self.theme_preview = id;
                self.theme_effect(lenz_content::theme::ThemeEffect { repaint: true, notice: None })
            }
            Command::Definition { peek } => self.ask(if peek { Ask::Peek } else { Ask::Definition }),
            Command::HighlightAt => self.occurrences(),
            Command::Implementation => self.ask(Ask::Implementation),
            Command::GoToSuper => self.go_to_super(),
            Command::Documentation => {
                let (Some(t), Some(at)) = (self.state.active(), self.state.selection()) else { return Effect::default() };
                let id = t.id;
                if let Some(effect) = self.debug_documentation(id, at.head, DocTrigger::Caret) { return effect }
                if let Some(effect) = self.dbt_document(id, at.head, DocTrigger::Caret) { return effect }
                let name = self.current_name_at(id, at.head, true).unwrap_or(at.head..at.head);
                self.document(id, name, DocTrigger::Caret)
            }
            Command::DocumentationAt { tab, offset } => {
                if let Some(effect) = self.debug_documentation(tab, offset, DocTrigger::Pointer) { return effect }
                if let Some(effect) = self.dbt_document(tab, offset, DocTrigger::Pointer) { return effect }
                match self.current_name_at(tab, offset, false) {
                    Some(name) => self.document(tab, name, DocTrigger::Pointer),
                    None => Effect::default(),
                }
            }
            Command::CloseDocumentation => {
                self.cancel_documentation();
                self.state.semantics.cancel_lane(semantics::Lane::Hover);
                Effect { repaint: self.state.documentation.take().is_some(), copy: None, ..Effect::default() }
            }
            Command::Complete => self.complete_at_caret(CompletionTrigger::Manual),
            Command::ParameterInfo => self.signature_at_caret(true),
            Command::CloseSignature => self.close_signature(),
            Command::QuickFix => self.quick_fix_at_caret(),
            Command::MoveCodeAction(by) => self.move_code_action(by),
            Command::SelectCodeAction(row) => self.select_code_action(row),
            Command::ApplyCodeAction => self.apply_code_action(),
            Command::CloseCodeActions => self.close_code_actions(),
            Command::StepProblem(forward) => self.step_problem(forward),
            Command::ShowProblems => self.show_problems(),
            Command::ToggleActivityLog => { self.state.messages.shown = !self.state.messages.shown; Effect { repaint: true, ..Effect::default() } }
            Command::CopyActivityLog => self.command(Command::CopyText(self.state.messages.history_text())),
            Command::ClearActivityLog => { self.clear_activity_log(); Effect { repaint: true, ..Effect::default() } }
            Command::CheckProjectSyntax => self.check_project_syntax(),
            Command::CancelProjectSyntax => self.cancel_project_syntax("Cancelled"),
            Command::Format(kind) => match self.state.active { Some(tab) => self.format_document(tab, kind, false), None => Effect::default() },
            Command::RefreshRecentBranches => { self.refresh_recent_branches(); Effect::default() }
            Command::OpenProject(root) => self.open_project(root),
            Command::ChooseOpenProject { ticket, choice } => self.choose_open_project(ticket, choice),
            Command::StepStart { forward } => {
                let count = self.state.start_items().len();
                if count == 0 { return Effect::default(); }
                let at = self.state.start_selected().min(count - 1);
                self.state.start_selected = if forward { (at + 1) % count } else { (at + count - 1) % count };
                Effect { repaint: true, ..Effect::default() }
            }
            Command::SaveWithoutFormatting { tab } => self.save(tab),
            Command::MoveCompletion(by) => self.move_completion(by),
            Command::SelectCompletion(row) => self.select_completion(row),
            Command::AcceptCompletion => self.accept_completion(),
            Command::CloseCompletion => self.close_completion(),
            Command::SetAutoCompletion(on) => self.set_auto_completion(on),
            Command::SetDocumentationOnHover(on) => {
                self.state.settings.documentation_on_hover = on;
                self.save_settings();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::SetAnimations(on) => {
                self.state.settings.animations = on;
                self.save_settings();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::SetCanvasSheet(on) => {
                self.state.settings.canvas_sheet = on;
                // Sheet shows the code of every stop.
                #[cfg(feature = "ai")]
                for drawn in &mut self.state.drawn { drawn.view.want_code(); }
                self.save_settings();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::SetFileIcons(on) => {
                self.state.settings.file_icons = on;
                self.save_settings();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Command::CallHierarchy(direction) => self.ask(Ask::CallHierarchy(direction)),
            Command::TypeHierarchy(direction) => self.ask(Ask::TypeHierarchy(direction)),
            Command::HierarchyDirection(direction) => self.hierarchy_direction(direction),
            Command::ToggleCall(i) => match self.state.results.as_ref().and_then(|r| r.call_nodes.get(i)).copied() {
                Some(node) => self.unfold_call(node),
                None => Effect::default(),
            },
            Command::TypeDefinition => self.ask(Ask::TypeDefinition),
            Command::Usages => self.ask(Ask::Usages),
            Command::ToggleImageSource => match self.disabled(CommandId::ImageSource) {
                None => {
                    if let Some(t) = self.active_mut() {
                        t.image_source = !t.image_source;
                    }
                    repaint
                }
                Some(_) => Effect::default(),
            },
            Command::ToggleMarkdownSource => {
                if self.disabled(CommandId::MarkdownSource).is_some() {
                    return Effect::default();
                }
                let Some(t) = self.active_mut() else { return Effect::default() };
                t.markdown_source = !t.markdown_source;
                // The source needs no preview: it and its images go (and any still being made stops) until it is
                // shown again.
                t.preview = None;
                t.held = None;
                let (source, preview) = (t.source.clone(), !t.markdown_source);
                // Remembered for this file: it opens the same way again (Back, reopening) in this session.
                if preview {
                    self.previewed.insert(source);
                } else {
                    self.previewed.remove(&source);
                }
                self.renders.fetch_add(1, Ordering::Relaxed);
                if let Some(id) = self.state.active { self.render(id); }
                repaint
            }
            Command::PreviewBeside => self.preview_beside(),
            Command::PointPreview(point) => { self.state.preview_point = Some(point); Effect { repaint: true, ..Effect::default() } }
            Command::ShowInSource => self.show_in_source(),
            Command::FollowLink => self.follow_link(),
            Command::CopyCodeBlock => self.copy_code_block(),
            Command::ActivatePreview(point) => self.activate_preview(point),
            Command::FileSymbols => match self.state.active {
                Some(tab) => self.ask_at(tab, 0, Ask::FileSymbols),
                None => Effect::default(),
            },
            Command::Symbols(query) => self.symbols(query),
            Command::OpenServerRuntime => {
                if self.disabled(CommandId::ServerRuntime).is_some() { return Effect::default(); }
                self.runtime_request += 1;
                let request = self.runtime_request;
                let Some(kind) = self.runtime_kind() else { return Effect::default() };
                let configured = semantics::runtime::configured(kind, self.state.semantics.settings());
                self.state.server_runtime = Some(semantics::runtime::Runtime { kind, configured: configured.clone(), candidates: Vec::new(), message: format!("Finding installed {} runtimes…", kind.label()) });
                let tx = self.tx.clone();
                self.jobs.submit(Priority::Visible, move || { let paths = semantics::runtime::discover(kind, configured); let _ = tx.send_blocking(Completion::ServerRuntimes { request, paths }); });
                repaint
            }
            Command::CloseServerRuntime => { self.state.server_runtime = None; repaint }
            Command::SetAiFeatures(on) => self.set_ai_features(on),
            Command::StartClaudeCode => self.start_agent(CommandId::StartClaudeCode),
            Command::StartPi => self.start_agent(CommandId::StartPi),
            Command::AskClaude { entry } => self.ask_claude(entry),
            #[cfg(feature = "ai")]
            Command::Canvas(command) => self.canvas(command),
            #[cfg(feature = "ai")]
            Command::ShowCanvas(id) => self.show_canvas(id),
            #[cfg(feature = "ai")]
            Command::GoToCanvas { next } => self.go_to_canvas(next),
            #[cfg(feature = "ai")]
            Command::OpenCanvasCode => self.open_canvas_code(),
            #[cfg(feature = "ai")]
            Command::Walk(command) => self.walk(command),
            #[cfg(feature = "ai")]
            Command::ShowValue(at) => self.show_value(at),
            Command::SetServerRuntime(path) => {
                if self.disabled(CommandId::ServerRuntime).is_some() { return Effect::default(); }
                let Some(kind) = self.state.server_runtime.as_ref().map(|m| m.kind).filter(|k| Some(*k) == self.runtime_kind()) else { return Effect::default() };
                self.runtime_request += 1;
                let request = self.runtime_request;
                self.state.runtime_saving = Some(request);
                if let Some(model) = &mut self.state.server_runtime { model.message = format!("Validating and saving {} runtime…", kind.label()); }
                let (file, tx) = (self.state.semantics.settings_file().to_owned(), self.tx.clone());
                self.jobs.submit(Priority::Visible, move || { let result = semantics::runtime::save(kind, &file, path); let _ = tx.send_blocking(Completion::ServerRuntimeSaved { request, kind, result }); });
                repaint
            }
            Command::RestartServer => {
                if self.state.runtime_saving.is_some() || self.state.provider_saves > 0 { return Effect::default(); }
                let Some(doc) = self.state.current_source().cloned() else { return Effect::default() };
                self.cancel_semantic_analysis();
                self.state.asking = None;
                self.state.semantics.cancel();
                if !self.state.semantics.restart_source(doc.source_meta()) {
                    self.state.messages.push("Restart: no language server has started for this file yet".into());
                }
                self.synced = 0;
                repaint
            }
            Command::SetServerEnabled(enabled) => {
                if self.state.runtime_saving.is_some() || self.state.provider_saves > 0 { return Effect::default(); }
                let (Some(doc), Some(browse)) = (self.state.current_source(), self.state.project.as_ref().map(|p| p.root().to_owned())) else { return Effect::default() };
                let Some((provider, _)) = doc.language().and_then(semantics::provider::for_language) else { return Effect::default() };
                self.state.asking = None;
                self.cancel_semantic_analysis();
                let choice = self.state.semantics.set_enabled(provider, browse, enabled);
                self.save_provider_settings(choice);
                self.synced = 0;
                repaint
            }
            Command::SetProjectToolsTrusted(trusted) => {
                if self.state.runtime_saving.is_some() || self.state.provider_saves > 0 { return Effect::default(); }
                let Some(real) = self.project_real.clone() else { return Effect::default() };
                self.state.trust_prompt = None;
                self.set_folder_trust(real, trusted, false)
            }
            Command::TrustChoice(choice) => self.choose_trust(choice),
            Command::TrustFocus(to) => self.move_trust_focus(to),
            Command::OpenFolderTrust => {
                if self.disabled(CommandId::FolderTrust).is_some() { return Effect::default(); }
                if self.state.trust_prompt.is_none() { self.open_trust_prompt(None); }
                repaint
            }
            Command::CancelSemantic => {
                let asked = self.state.asking.take().is_some() | self.cancel_format_by_user();
                self.state.semantics.cancel();
                Effect { repaint: asked, copy: None, ..Effect::default() }
            }
            Command::SetWorkspaceRoot(root) => {
                if self.state.runtime_saving.is_some() || self.state.provider_saves > 0 { return Effect::default(); }
                let (Some(doc), Some(browse)) = (self.state.current_source(), self.state.project.as_ref().map(|p| p.root().to_owned())) else { return Effect::default() };
                let Some((provider, _)) = doc.language().and_then(semantics::provider::for_language) else { return Effect::default() };
                self.state.asking = None;
                let root = root.map(|r| normalized(&r));
                self.cancel_semantic_analysis();
                let choice = self.state.semantics.set_root(provider, browse, root);
                self.synced = 0;
                self.save_provider_settings(choice);
                repaint
            }
            Command::ExcludeRubyTooling => self.save_project_provider(Some(true)),
            Command::SetMavenProfiles(input) => self.save_maven_profiles(&input),
            Command::IncludeInBuild => match (self.maven_suggestion(), self.maven_project()) {
                (Some((profile, _)), Ok(project)) => {
                    let list = project.active.iter().cloned().chain(std::iter::once(profile)).collect::<Vec<_>>().join(", ");
                    self.save_maven_profiles(&list)
                }
                _ => Effect::default(),
            },
            Command::SetRubyToolingExclusions(on) => self.save_project_provider(Some(on)),
            Command::ResetProjectServerSettings => self.save_project_provider(None),
            Command::SetPersistentIndex(on) => {
                if self.state.settings.persistent_index != on {
                    self.state.settings.persistent_index = on;
                    self.save_settings();
                    self.reset_index(false);
                }
                repaint
            }
            Command::RebuildIndex => {
                if self.disabled(CommandId::RebuildIndex).is_none() { self.reset_index(true); }
                repaint
            }
            Command::SetProjectIndent(indent) => self.set_project_preferences(|p| p.indent = indent),
            Command::SetFormatOnSave(on) => self.set_project_preferences(|p| p.format_on_save = on),
            Command::SetDuckDbExecutable(path) => {
                self.state.settings.duckdb_executable = path;
                self.sql_work.native_checked = false;
                self.sql_generation += 1;
                self.sql_context_changed();
                self.save_settings();
                Effect { repaint: true, ..Effect::default() }
            }
            Command::InspectChange => self.inspect_change(None),
            Command::InspectChangeAt { tab, line } => self.inspect_change(Some((tab,line))),
            Command::ShowChangeDiff => self.show_change_diff(),
            Command::RevertChange => self.revert_change(),
            Command::CloseChange => { self.inspected_change = None; Effect {repaint:true,..Effect::default()} },
            Command::ConfigureSqlMetadata(source) => self.configure_sql_metadata(source),
            Command::ConnectSqlMetadata | Command::RefreshSqlMetadata => self.connect_sql_metadata(),
            Command::DisconnectSqlMetadata => self.disconnect_sql_metadata(),
            Command::SetSqlDialect(dialect) => self.set_sql_dialect(dialect),
            Command::SetProjectSqlDialect(dialect) => self.set_project_sql_dialect(dialect),
            Command::SetKeymapPreset(preset) => self.set_keymap_preset(preset),
            Command::SetKeybinding { command, chord } => self.set_keybinding(command, &chord),
            Command::ResetKeybinding(command) => self.reset_keybinding(command),
            Command::ResetKeymap => self.reset_keymap(),
        }
    }

    /// Idle servers stop; running ones have their process groups' memory sampled off the UI thread.
    fn tick(&mut self) -> Effect {
        let mut repaint = self.state.semantics.expire();
        // Folder trust changed in another window: only the settings file's time and size are checked here (never
        // while this window's own save is being written).
        repaint |= self.trust_changed_elsewhere();
        // No repository yet, but a `.git` appeared (git init, a clone): look again. A file check, no git process.
        if self.state.repo.is_none()
            && self.state.repo_checked()
            && let Some(marker) = self.state.repo_anchor.as_deref().and_then(repo_marker)
            && Some(&marker) != self.repo_git_seen.as_ref()
        {
            self.state.repo_anchor = None;
            self.sync_repo();
        }
        // A branch switched elsewhere (a terminal, another app): HEAD's file (or a reftable's table list) changed; it
        // is read again off the UI thread. Only a file's time is checked here.
        if let Some(r) = self.state.repo.as_mut()
            && let signal = lenz_content::branches::head_signal(&r.git_dir)
            && signal != r.signal
        {
            r.signal = signal;
            let (root, git_dir, tx) = (r.root.clone(), r.git_dir.clone(), self.tx.clone());
            self.jobs.submit(Priority::Background, move || {
                let head = lenz_content::branches::head(&root, &git_dir);
                let _ = tx.send_blocking(Completion::Head { root, head });
            });
        }
        // Staged, committed or reset elsewhere: the index or HEAD's log changed. Only file times are checked here.
        if let Some(r) = self.state.repo.as_ref()
            && git_status_signal(&r.git_dir) != self.git_status_signal
        {
            self.refresh_git_status();
        }
        // Symbols wait for every server asked, but not for one that never answers.
        let now = self.state.semantics.now();
        if let Some(a) = self.state.asking.as_ref().filter(|a| a.ask == Ask::Symbols && now.duration_since(a.since) >= SYMBOLS_WAIT) {
            let missing = a.remaining;
            self.state.asking = None;
            self.state.semantics.cancel();
            if let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Symbols) {
                r.done = true;
            }
            self.state.messages.push(format!("Symbols: {missing} language server(s) did not answer within {} s", SYMBOLS_WAIT.as_secs()));
            repaint = true;
        }
        let groups = self.state.semantics.groups();
        if !groups.is_empty() && !self.sampling {
            self.sampling = true; // one sample at a time, however busy the workers are
            let tx = self.tx.clone();
            self.jobs.submit(Priority::Background, move || {
                let samples = semantics::sample_memory(&groups);
                let _ = tx.send_blocking(Completion::Semantic(semantics::Event::Memory(samples)));
            });
        }
        Effect { repaint, copy: None, ..Effect::default() }
    }

    fn current_name_at(&self, tab: TabId, offset: usize, trailing: bool) -> Option<std::ops::Range<usize>> {
        let view = self.state.view(tab)?;
        let source = view.snapshot();
        let line = source.line_of(offset); let start = source.line_range(line)?.start;
        let column = offset.checked_sub(start)?;
        let name = view.linkable(line, column).or_else(|| trailing.then(|| column.checked_sub(1)
            .filter(|c| source.floor_char_boundary(start + c) == start + c).and_then(|c| view.linkable(line, c))).flatten())?;
        Some(start + name.start..start + name.end)
    }

    fn admitted_document(&mut self, tab: TabId, priority: Priority) -> Option<Arc<Document>> {
        let buffer = self.state.tabs.iter().find(|t| t.id == tab)?.buffer?;
        let entry = self.state.sources.buffers.get(&buffer)?;
        let snapshot = entry.snapshot.clone()?;
        let project = self.project_generation.load(Ordering::Acquire);
        if let Some(ready) = self.analysis.ready(&snapshot, project) { return Some(ready); }
        let input = crate::analysis::Input::new(snapshot.clone(), entry.document.clone(), project, self.is_shown(tab));
        if !self.analysis.ensure(input, priority) { return None; }
        self.analysis.ready(&snapshot, project)
    }

    fn cancel_documentation(&mut self) {
        self.doc_latest.store(0, Ordering::Release);
        if let Some(pending) = self.pending_doc.take() { self.analysis.cancel_consumer(pending.source.key.buffer, crate::analysis::Consumer::Documentation); }
    }

    /// Folder trust changed in another window: its servers stop and are chosen again, as after this window's own answer.
    /// Only the settings file's time and size are checked (never while this window's own save is being written).
    fn trust_changed_elsewhere(&mut self) -> bool {
        let asked = self.state.trust_prompt.as_ref().map(|p| (p.real.clone(), self.state.semantics.settings().trust(&p.real)));
        if self.state.runtime_saving.is_some() || self.state.provider_saves > 0 || !self.state.semantics.settings_changed() { return false; }
        // An open dialog the other window's answer settled closes: answering it here would overwrite that answer.
        if let Some((real, was)) = asked && self.state.semantics.settings().trust(&real) != was {
            self.state.trust_prompt = None;
        }
        self.state.asking = None;
        self.cancel_semantic_analysis();
        self.synced = 0;
        self.find_run_configurations();
        true
    }

    fn cancel_semantic_analysis(&mut self) {
        for tab in &mut self.state.tabs { tab.tokens = None; tab.held_tokens = None; }
        self.decor_generation[Decor::Tokens as usize] += 1;
        self.state.semantics.forget(Decor::Tokens);
        self.semantic_wait.clear();
        self.cancel_documentation();
        self.pending_highlight = None;
    }

    fn defer_semantic(&mut self, tab: TabId, request: u64, offset: usize, question: semantics::Question, foreground: Option<Ask>) {
        if self.state.tabs.iter().any(|t| t.id == tab && t.read_only_side().is_some()) { return; }
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()) else { return };
        self.state.semantics.cancel_lane(question.lane());
        self.semantic_wait.insert(question.lane(), SemanticWait { tab, key: snapshot.key(), metadata: Arc::downgrade(snapshot.source_meta()),
            project: self.project_generation.load(Ordering::Acquire), request, offset, question, foreground });
    }

    fn retry_semantic_analysis(&mut self) -> bool {
        let mut repaint = false;
        for lane in [semantics::Lane::Foreground, semantics::Lane::Hover, semantics::Lane::Highlight, semantics::Lane::Hierarchy, semantics::Lane::Completion, semantics::Lane::Signature, semantics::Lane::CodeAction, semantics::Lane::Format, semantics::Lane::AutoInsert] {
            let Some(wait) = self.semantic_wait.remove(&lane) else { continue };
            let current = self.state.view(wait.tab).is_some_and(|v| v.snapshot().key() == wait.key && wait.metadata.ptr_eq(&Arc::downgrade(v.snapshot().source_meta())))
                && self.project_generation.load(Ordering::Acquire) == wait.project;
            let requested = match lane {
                semantics::Lane::Foreground => self.state.asking.as_ref().is_some_and(|a| a.request == wait.request),
                semantics::Lane::Hover => self.pending_doc.as_ref().is_some_and(|p| p.request == wait.request),
                semantics::Lane::Highlight => self.pending_highlight.as_ref().is_some_and(|p| p.request == wait.request),
                semantics::Lane::Hierarchy => false,
                semantics::Lane::Completion => self.pending_completion.as_ref().is_some_and(|p| p.request() == wait.request),
                semantics::Lane::Signature => self.pending_signature.as_ref().is_some_and(|p| p.request() == wait.request),
                semantics::Lane::CodeAction => self.pending_code_action.as_ref().is_some_and(|p| p.request() == wait.request),
                semantics::Lane::Format => self.state.formatting.as_ref().is_some_and(|f| f.request() == wait.request),
                semantics::Lane::AutoInsert => self.pending_auto_insert.as_ref().is_some_and(|p| p.request() == wait.request),
                semantics::Lane::CompletionDetail | semantics::Lane::Rename | semantics::Lane::Debugger(_) => false,
            };
            if !current || !requested {
                if requested { match lane { semantics::Lane::Foreground => { self.state.asking = None; repaint = true; }, semantics::Lane::Hover => self.cancel_documentation(), semantics::Lane::Highlight => self.pending_highlight = None, semantics::Lane::Completion => self.cancel_completion(), semantics::Lane::Signature => self.cancel_signature(), semantics::Lane::CodeAction => self.cancel_code_action(), semantics::Lane::Format => {
                    let why = if self.state.formatting.as_ref().is_some_and(|f| f.tool()) { "the file changed before the project's formatter could run" } else { "the file changed before the language server could be asked" };
                    repaint |= self.format_unavailable(why.into()).repaint;
                } semantics::Lane::AutoInsert => self.cancel_auto_insert(), semantics::Lane::Hierarchy | semantics::Lane::CompletionDetail | semantics::Lane::Rename | semantics::Lane::Debugger(_) => {} } }
                continue;
            }
            let Some(doc) = self.admitted_document(wait.tab, Priority::Visible) else { self.semantic_wait.insert(lane, wait); continue };
            // Readiness changes independently of the view's source identity.
            self.synced = 0;
            self.sync_semantics();
            if lane == semantics::Lane::Completion && let Some(p) = &mut self.pending_completion { p.admitted(&doc); }
            if lane == semantics::Lane::Signature && let Some(p) = &mut self.pending_signature { p.admitted(&doc); }
            if lane == semantics::Lane::CodeAction && let Some(p) = &mut self.pending_code_action { p.admitted(&doc); }
            if lane == semantics::Lane::Format { repaint |= self.ask_format(doc).repaint; continue; }
            if lane == semantics::Lane::AutoInsert { repaint |= self.ask_auto_insert(doc).repaint; continue; }
            if let Some(ask) = wait.foreground { repaint |= self.ask_ready(doc, wait.offset, ask, wait.request).repaint; }
            else if let Err(why) = self.state.semantics.ask(&doc, wait.offset, wait.request, wait.question) {
                match lane {
                    semantics::Lane::Hover => { if self.pending_doc.as_ref().is_some_and(|p| p.trigger == DocTrigger::Caret) { self.state.messages.push(format!("Quick documentation: {why}")); repaint = true; } self.cancel_documentation(); }
                    semantics::Lane::Highlight => self.pending_highlight = None,
                    semantics::Lane::Completion => { let trigger = self.pending_completion.as_ref().map(|p| p.trigger()); if let Some(trigger) = trigger { repaint |= self.completion_unavailable(trigger, why).repaint; } }
                    semantics::Lane::Signature => { let manual = self.pending_signature.as_ref().map(|p| p.manual()); if let Some(manual) = manual { repaint |= self.signature_unavailable(manual, why).repaint; } }
                    semantics::Lane::CodeAction => { if self.pending_code_action.is_some() { repaint |= self.code_action_unavailable(why).repaint; } }
                    semantics::Lane::Format => repaint |= self.format_unavailable(why).repaint,
                    semantics::Lane::Foreground | semantics::Lane::Hierarchy | semantics::Lane::CompletionDetail | semantics::Lane::AutoInsert | semantics::Lane::Rename | semantics::Lane::Debugger(_) => {}
                }
            }
        }
        repaint
    }

    /// Ask the active document's language server `ask` about the caret.
    fn ask(&mut self, ask: Ask) -> Effect {
        let (Some(tab), Some(at)) = (self.state.active, self.state.selection()) else { return Effect::default() };
        // A selected name (as a jump leaves it) is asked about at its start; its end is past the name.
        self.ask_at(tab, at.range().start, ask)
    }

    /// Ask about `offset` of `doc` (a snapshot a tab holds).
    fn ask_at(&mut self, tab: TabId, offset: usize, ask: Ask) -> Effect {
        if self.state.tabs.iter().any(|t| t.id == tab && t.read_only_side().is_some()) { return Effect::default(); }
        if let Some(effect) = self.dbt_ask(tab, offset, ask) { return effect; }
        // `this` names the class around it: land on that class's name, as IntelliJ does (JDT LS answers nothing).
        // Before any wait for the server: a busy one may not hold this text yet.
        // A newer ask supersedes a `this` parse still running.
        self.this_latest.fetch_add(1, Ordering::Relaxed);
        if ask == Ask::Definition && self.state.active == Some(tab) && let Some((at, language)) = self.this_at(tab, offset) {
            if let Some(name) = self.state.view(tab).and_then(|v| v.declarations().and_then(|d| this_class(d, at))) { return self.select_in_active(name); }
            // No parse held (breadcrumbs and sticky scroll off): one of its own, off the UI thread.
            if let Some(view) = self.state.view(tab) {
                let snapshot = view.snapshot();
                let (version, text) = (snapshot.key().version, snapshot.copy_range(0..snapshot.len_bytes()).unwrap_or_default());
                // Its own count: caret moves ask the server too (occurrences), and must not make this one stale.
                let latest = self.this_latest.clone();
                let request = latest.fetch_add(1, Ordering::Relaxed) + 1;
                let tx = self.tx.clone();
                self.jobs.submit(Priority::Visible, move || {
                    let current = { let latest = latest.clone(); move || latest.load(Ordering::Relaxed) == request };
                    let class = lenz_content::highlight::declarations_while(language, text.into(), current).and_then(|d| this_class(&d, at));
                    let _ = tx.send_blocking(Completion::ThisClass { request, tab, version, class });
                });
                return Effect::default();
            }
        }
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.semantic_wait.remove(&semantics::Lane::Foreground);
        if let Some(current) = self.admitted_document(tab, Priority::Visible) { return self.ask_ready(current, offset, ask, request); }
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()) else { return Effect::default() };
        self.forget_semantic_messages();
        let project = self.state.project.as_ref().map_or(0, |p| p.generation());
        self.state.asking = Some(Asking { request, ask, at: Some((snapshot.source().to_owned(), offset, snapshot.key().version)), source: Some(SemanticSource::new(&snapshot)), project, remaining: 1,
            since: self.state.semantics.now(), retrieving: None, root: None, local: false });
        self.defer_semantic(tab, request, offset, ask.question(), Some(ask));
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn ask_ready(&mut self, doc: Arc<Document>, offset: usize, ask: Ask, request: u64) -> Effect {
        if let Ask::TypeHierarchy(direction) = ask
            && !self.state.semantics.view(&doc).is_some_and(|v| v.offers(semantics::Question::PrepareTypeHierarchy))
        {
            return self.type_hierarchy_by_syntax(doc, offset, direction);
        }
        self.synced = 0;
        self.sync_semantics(); // the server has this version before it is asked about it
        self.forget_semantic_messages();
        let project = self.state.project.as_ref().map_or(0, |p| p.generation());
        let source = self.state.sources.buffers.iter().filter(|(id, _)| !self.state.saved_buffer(**id)).filter_map(|(_, entry)| entry.snapshot.as_ref())
            .find(|snapshot| snapshot.key().version == doc.version() && Arc::ptr_eq(snapshot.source_meta(), doc.source_meta())).map(|snapshot| SemanticSource::new(snapshot));
        match self.state.semantics.ask(&doc, offset, request, ask.question()) {
            Ok(()) => self.state.asking = Some(Asking { request, ask, at: Some((doc.source().to_owned(), offset, doc.version())), source, project, remaining: 1, since: self.state.semantics.now(), retrieving: None, root: None, local: false }),
            Err(why) => {
                self.state.asking = None;
                self.state.messages.push(format!("{}: {why}", ask.label()));
            }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// For `this` at `offset` (in a language where it names the enclosing class), that class's name, from the parse the
    /// document's tab holds for this version (for breadcrumbs and sticky scroll, both on by default). `None`: not
    /// `this`, or no current parse (the server is asked as for any name). shortcut: an anonymous class's `this` lands
    /// on the named class around it; upgrade when declarations record anonymous classes.
    fn this_at(&self, tab: TabId, offset: usize) -> Option<(u32, highlight::Language)> {
        use highlight::Language as L;
        let snapshot = self.state.view(tab)?.snapshot();
        let language = snapshot.language()?;
        if !matches!(language, L::Java | L::Kotlin | L::JavaScript | L::TypeScript | L::Tsx | L::CSharp | L::Cpp) { return None; }
        let line = snapshot.line_range(snapshot.line_of(offset))?;
        let text = snapshot.copy_range(line.clone())?;
        let col = offset.checked_sub(line.start)?;
        let word = crate::document::identifier(&text, col).or_else(|| col.checked_sub(1).filter(|c| text.is_char_boundary(*c)).and_then(|c| crate::document::identifier(&text, c)))?;
        (text.get(word.clone()) == Some("this")).then_some(((line.start + word.start) as u32, language))
    }

    /// Select `range` of the active document and show it, as a jump Back returns from.
    fn select_in_active(&mut self, range: std::ops::Range<usize>) -> Effect {
        let from = self.here();
        let Some(doc) = self.state.current() else { return Effect::default() };
        let line = doc.line_of(range.start);
        let byte = range.start - doc.line_range(line).map_or(range.start, |r| r.start);
        let Some(t) = self.active_mut() else { return Effect::default() };
        t.place_selection(Some(Selection { anchor: range.start, head: range.end }));
        t.expansion = None;
        t.reveal(line);
        let id = t.id;
        self.bring_into_view(id, line, byte);
        if let Some(to) = self.here() { self.visit(from, to); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// A type hierarchy built from usages and syntax (the server offers none): the name at `offset` is the root.
    fn type_hierarchy_by_syntax(&mut self, doc: Arc<Document>, offset: usize, direction: Direction) -> Effect {
        if doc.is_template() {
            self.state.messages.push(format!("{}: not offered in templates (the Ruby provider offers no type hierarchy)", Ask::TypeHierarchy(direction).label()));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        self.synced = 0;
        self.sync_semantics();
        self.forget_semantic_messages();
        let label = Ask::TypeHierarchy(direction).label();
        let tab = self.state.tabs.iter().find(|t| t.read_only_side().is_none() && t.source == doc.source());
        let name = if let Some(tab) = tab.filter(|t| self.state.source(t.id).is_some_and(|s| s.key().version == doc.version() && Arc::ptr_eq(s.source_meta(), doc.source_meta()))) {
            self.current_name_at(tab.id, offset, true)
        } else {
            let line = doc.line_of(offset); let col = offset - doc.line_range(line).start;
            crate::document::identifier(doc.line(line), col).or_else(|| col.checked_sub(1).filter(|c| doc.line(line).is_char_boundary(*c)).and_then(|c| crate::document::identifier(doc.line(line), c))).map(|r| doc.line_range(line).start + r.start..doc.line_range(line).start + r.end)
        };
        let held = tab.and_then(|t| self.state.view(t.id)?.declarations_handle().cloned());
        let Some(name) = name else {
            self.state.messages.push(format!("{label}: Place the caret on a name first"));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        };
        let Some(session) = self.state.semantics.session_of(&doc) else {
            let server = self.state.semantics.view(&doc).map_or("The language server", |v| v.name);
            self.state.messages.push(format!("{label}: {server} is not ready yet"));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        };
        let encoding = self.state.semantics.encoding(session);
        let uri = semantics::lsp::file_uri(doc.source());
        let range = serde_json::json!({ "start": semantics::lsp::position(&doc, name.start, encoding), "end": semantics::lsp::position(&doc, name.end, encoding) });
        let text = doc.text()[name.clone()].to_owned();
        let decl = held.as_deref().and_then(|d| root_kind(d, name.start));
        let root = Call { source: Some(semantics::SourceVersion::new(&doc)), item: serde_json::json!({ "uri": uri, "selectionRange": range, "name": text }), name: text, kind: 0, decl, calls: 1, at: serde_json::json!({ "uri": uri, "range": range }) };
        let site = semantics::hit_at(doc.source(), &doc, name.start, name.end);
        self.search_seq += 1;
        let id = self.search_seq;
        self.search_latest.store(id, Ordering::Relaxed);
        let mut results = self.new_results(id, ResultsKind::Hierarchy, String::new(), Scope::Project, None, 0, false);
        results.provider = self.state.semantics.origin(session);
        results.asked = Some((doc.source().to_owned(), offset));
        results.hierarchy = Some(Hierarchy::new(root, site, direction, session, hierarchy::Source::Syntax));
        self.hierarchy_source = self.state.sources.buffers.iter().filter(|(id, _)| !self.state.saved_buffer(**id)).filter_map(|(_, entry)| entry.snapshot.as_ref()).find(|snapshot| snapshot.key().version == doc.version() && Arc::ptr_eq(snapshot.source_meta(), doc.source_meta())).map(|snapshot| (id, SemanticSource::new(snapshot)));
        results.done = true;
        results.rebuild_hierarchy();
        self.replace_results(results);
        if held.is_none()
            && let Some(lang) = doc.language()
        {
            let snapshot = self.state.sources.buffers.iter().filter(|(id, _)| !self.state.saved_buffer(**id)).filter_map(|(_, entry)| entry.snapshot.as_ref()).find(|snapshot| snapshot.key().version == doc.version() && Arc::ptr_eq(snapshot.source_meta(), doc.source_meta())).cloned();
            if let Some(snapshot) = snapshot {
                let input = crate::analysis::Input::new(snapshot, Arc::downgrade(&doc), self.project_generation.load(Ordering::Acquire), true);
                let (latest, at) = (self.search_latest.clone(), name.start);
                self.analysis.request(input, crate::analysis::Consumer::RootKind, id, Priority::Visible, move |doc, lease| {
                    let current = lease.cancellation();
                    let Some(found) = highlight::declarations_while(lang, doc.text().clone(), move || current() && latest.load(Ordering::Acquire) == id) else { return };
                    if let Some(kind) = root_kind(&found, at) { lease.send(Completion::HierarchyRootKind { id, kind }); }
                });
            }
        }
        self.select_result(0);
        self.unfold_call(0)
    }

    /// Ask for the occurrences of the name at the caret, in the background.
    fn occurrences(&mut self) -> Effect {
        let (Some(t), Some(at)) = (self.state.active(), self.state.selection()) else { return Effect::default() };
        let (Some(_), Some(name)) = (self.state.source(t.id), self.current_name_at(t.id, at.head, true)) else { return Effect::default() };
        let tab = t.id;
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()) else { return Effect::default() };
        if self.state.occurrences().is_some_and(|o| o.ranges.iter().any(|(r, _)| *r == name)) {
            return Effect::default(); // already marked
        }
        self.sync_semantics();
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.semantic_wait.remove(&semantics::Lane::Highlight);
        self.pending_highlight = Some(HighlightRequest { request, path: snapshot.source().to_owned(), source: SemanticSource::new(&snapshot), caret: at.head });
        match self.admitted_document(tab, Priority::Visible) {
            Some(doc) => { self.send_admitted(&doc); if self.state.semantics.ask(&doc, name.start, request, semantics::Question::Highlight).is_err() { self.pending_highlight = None; } }
            None => self.defer_semantic(tab, request, name.start, semantics::Question::Highlight, None),
        }
        Effect::default()
    }

    /// Ask about the documentation of `name` in `tab`, replacing any request before.
    fn document(&mut self, tab: TabId, name: std::ops::Range<usize>, trigger: DocTrigger) -> Effect {
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()) else { return Effect::default() };
        if self.state.documentation().is_some_and(|d| d.tab == tab && d.at == name) {
            return Effect::default(); // shown already
        }
        self.cancel_documentation();
        self.sync_semantics();
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.doc_latest.store(request, Ordering::Release);
        self.semantic_wait.remove(&semantics::Lane::Hover);
        let Some(doc) = self.admitted_document(tab, Priority::Visible) else {
            self.pending_doc = Some(DocumentationRequest { request, tab, source: SemanticSource::new(&snapshot), at: name.clone(), trigger, title: DOCUMENTATION });
            self.defer_semantic(tab, request, name.start, semantics::Question::Hover, None);
            return Effect::default();
        };
        self.send_admitted(&doc);
        match self.state.semantics.ask(&doc, name.start, request, semantics::Question::Hover) {
            Ok(()) => self.pending_doc = Some(DocumentationRequest { request, tab, source: SemanticSource::new(&snapshot), at: name, trigger, title: DOCUMENTATION }),
            Err(why) => {
                self.cancel_documentation();
                if trigger == DocTrigger::Caret {
                    self.state.messages.push(format!("Quick documentation: {why}"));
                    return Effect { repaint: true, copy: None, ..Effect::default() };
                }
            }
        }
        Effect::default()
    }

    /// Documentation arrived: made into a preview off the UI thread when it answers the latest request about the
    /// tab's document as it is.
    fn documentation_reply(&mut self, reply: semantics::Reply) -> Effect {
        let Some(pending) = self.pending_doc.as_ref().filter(|p| p.request == reply.request) else { return Effect::default() };
        let (request, tab, trigger) = (pending.request, pending.tab, pending.trigger);
        let snapshot = self.state.view(tab).map(|v| v.snapshot().clone()).filter(|s| pending.source.matches(s));
        let current = snapshot.is_some() && self.state.semantics.can_ask(reply.session);
        let text = reply.result.ok().filter(|_| current).and_then(|v| semantics::hover::markdown(&v));
        let Some(text) = text else {
            self.cancel_documentation();
            if trigger == DocTrigger::Caret && current {
                self.state.messages.push("Quick documentation: No documentation here".into());
                return Effect { repaint: true, copy: None, ..Effect::default() };
            }
            return Effect::default();
        };
        let Some(snapshot) = snapshot else { return Effect::default() };
        self.render_documentation(snapshot, Some(reply.session), request, text)
    }

    /// Makes the latest request's Markdown into its popup, off the UI thread.
    fn render_documentation(&mut self, snapshot: Arc<crate::text::TextSnapshot>, session: Option<u64>, request: u64, text: String) -> Effect {
        let loaded = self.state.sources.buffers.get(&snapshot.key().buffer).map(|e| e.document.clone()).unwrap_or_default();
        let input = crate::analysis::Input::new(snapshot, loaded, self.project_generation.load(Ordering::Acquire), true);
        let latest = self.doc_latest.clone();
        self.analysis.request(input, crate::analysis::Consumer::Documentation, request, Priority::Visible, move |_, lease| {
            let current = lease.cancellation();
            let preview = crate::markdown::render(text.into(), move || current() && latest.load(Ordering::Acquire) == request);
            lease.send(Completion::DocumentationReady { session, request, preview });
        });
        Effect::default()
    }

    /// Occurrences arrived: kept when they answer the latest request about the active document as it is, with the
    /// caret where it was.
    fn occurrences_reply(&mut self, reply: semantics::Reply) -> Effect {
        let Some(HighlightRequest { path, source, caret, .. }) = self.pending_highlight.take_if(|p| p.request == reply.request) else { return Effect::default() };
        let (Some(tab), Some(at)) = (self.state.active, self.state.selection()) else { return Effect::default() };
        if !self.state.semantics.can_ask(reply.session) || !self.state.view(tab).is_some_and(|v| source.matches(v.snapshot())) { return Effect::default(); }
        let version = source.key.version;
        let Some(doc) = self.admitted_document(tab, Priority::Visible) else { return Effect::default() };
        if doc.source() != path || doc.version() != version || at.head != caret {
            return Effect::default();
        }
        // A template's occurrences are about the view that server holds.
        let Some(doc) = self.state.semantics.served(&doc, reply.session) else { return Effect::default() };
        let Ok(serde_json::Value::Array(items)) = reply.result else { return Effect::default() };
        let ranges = items
            .iter()
            .filter_map(|i| {
                let start = semantics::lsp::offset(&doc, &i["range"]["start"], reply.encoding)?;
                let end = semantics::lsp::offset(&doc, &i["range"]["end"], reply.encoding)?;
                Some((start..end.max(start), i["kind"].as_u64() == Some(3)))
            })
            .collect();
        self.state.occurrences = Some(Occurrences { source, session: reply.session, path, version, ranges });
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Ask the folder's language servers for workspace symbols matching `query`; results list as they arrive.
    fn symbols(&mut self, query: String) -> Effect {
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.forget_semantic_messages();
        let project = self.state.project.as_ref().map(|p| (p.generation(), p.root().to_owned()));
        match self.state.semantics.symbols(&query, request, project.as_ref().map(|(_, r)| r.as_path())) {
            Ok(asked) => {
                self.state.asking = Some(Asking { request, ask: Ask::Symbols, at: None, source: None, project: project.as_ref().map_or(0, |(g, _)| *g), remaining: asked.len(), since: self.state.semantics.now(), retrieving: None, root: None, local: false });
                self.search_seq += 1;
                let id = self.search_seq;
                self.search_latest.store(id, Ordering::Relaxed);
                let mut results = self.new_results(id, ResultsKind::Symbols, query, Scope::Project, None, 0, false);
                results.provider = Some(if asked.len() == 1 { asked[0].to_string() } else { "language servers".to_string() });
                self.replace_results(results);
            }
            Err(why) => {
                self.state.asking = None;
                self.state.messages.push(format!("Symbols: {why}"));
            }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn forget_semantic_messages(&mut self) {
        let labels = [Ask::Definition, Ask::Implementation, Ask::TypeDefinition, Ask::CallHierarchy(Direction::Callers), Ask::TypeHierarchy(Direction::Subtypes), Ask::Usages, Ask::Symbols, Ask::FileSymbols].map(Ask::label);
        self.state.messages.retain(|m| !labels.iter().any(|l| m.strip_prefix(l).is_some_and(|r| r.starts_with(':'))));
    }

    /// Before asking about a version just admitted: send it when no server holds it yet (its conversion may have
    /// finished on a worker after the last sync, which then kept the previous version), so the server is never asked
    /// about a version it lacks.
    fn send_admitted(&mut self, doc: &Document) {
        if self.state.semantics.holds(doc) { return; }
        self.synced = 0;
        self.sync_semantics();
    }

    /// Bring language servers in line with the documents tabs hold, then ask for the shown ones' decorations.
    fn sync_semantics(&mut self) {
        self.sync_documents();
        self.sync_sql();
        self.sync_dbt();
        self.decorate_shown();
    }

    /// Decode a decoration reply off the UI thread, for the document version it was asked about (if a tab still
    /// holds it).
    fn decode(&mut self, d: semantics::Decoration) {
        if !self.state.semantics.can_ask(d.session) || self.state.semantics.latest(&d.path, d.kind) != Some(d.id) { return; }
        let Some(tab) = self.state.tabs.iter().find(|t| t.read_only_side().is_none() && t.source == d.path).map(|t| t.id) else { return };
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()).filter(|s| s.key().version == d.version) else { return };
        let loaded = self.state.sources.buffers.get(&snapshot.key().buffer).map(|e| e.document.clone()).unwrap_or_default();
        let input = crate::analysis::Input::new(snapshot, loaded, self.project_generation.load(Ordering::Acquire), self.is_shown(tab));
        let filter = crate::decor::HintFilter { types: self.state.settings.inlay_types, parameters: self.state.settings.inlay_parameters };
        let (generation, request) = (self.decor_generation[d.kind as usize], d.id);
        self.semantic_seq += 1; // RPC numbers may be reused by a restarted provider.
        self.analysis.request(input, crate::analysis::Consumer::Decode(d.kind), self.semantic_seq, Priority::Visible, move |doc, lease| {
            if !lease.wanted() { return; }
            let data = match d.kind {
                Decor::Hints => crate::decor::Decorated::Hints(Arc::new(crate::decor::decode_hints(&d.body, &doc, d.encoding, filter))),
                Decor::Tokens => crate::decor::Decorated::Tokens(Arc::new(crate::decor::decode_tokens(&d.body, &doc, d.encoding, &d.legend))),
            };
            lease.send(Completion::Decorated { session: d.session, version: doc.version(), generation, request, data });
        });
    }

    /// Ask for the decorations the settings want about the documents shown in the panes (text views only).
    fn decorate_shown(&mut self) {
        if !self.state.semantics.running() {
            return; // runs on every dispatch: nothing to do without a server
        }
        let s = &self.state.settings;
        let wanted: Vec<Decor> = [(s.inlay_types || s.inlay_parameters, Decor::Hints), (s.semantic_highlighting, Decor::Tokens)].into_iter().filter_map(|(on, k)| on.then_some(k)).collect();
        let tabs: Vec<TabId> = [self.state.active, self.state.other].into_iter().flatten().filter(|id| self.state.tabs.iter().find(|t| t.id == *id).is_some_and(|t| shows_text(&self.state, t))).collect();
        let docs: Vec<Arc<Document>> = tabs.into_iter().filter_map(|id| self.admitted_document(id, Priority::Background)).collect();
        if !docs.is_empty() {
            self.state.semantics.decorate(&docs, &wanted);
        }
    }

    /// Bring language servers in line with the documents tabs hold; roots resolve off the UI thread. Nothing
    /// happens when the tabs' documents are as they were at the last synchronization.
    fn save_provider_settings(&mut self, choice: semantics::provider::Edit) {
        self.state.provider_saves += 1;
        let (file, tx) = (self.state.semantics.settings_file().to_owned(), self.tx.clone());
        self.jobs.submit(Priority::Background, move || { let result = choice.save(&file); let _ = tx.send_blocking(Completion::ProviderSettingsSaved { result }); });
    }

/// The active file's Maven project for JDT LS: its root, the profiles its pom.xml declares, and those Lenz activates
    /// for the import (or why Maven Profiles… does not apply).
    pub fn maven_project(&self) -> Result<MavenProject, &'static str> {
        let doc = self.state.current_source().ok_or("No file is open")?;
        let (provider, root) = self.state.project_provider().ok_or("Open a Java file in a Maven project")?;
        if semantics::provider::PROVIDERS[provider].id != "jdtls" || doc.language() != Some(highlight::Language::Java) { return Err("Open a Java file in a Maven project"); }
        let pom = root.join("pom.xml");
        if !pom.is_file() { return Err("This Java project has no pom.xml"); }
        let xml = semantics::maven::settings_path(self.state.semantics.settings_file(), &root);
        let active = match semantics::provider::maven_settings_owner(self.state.semantics.settings(), &root, &xml) {
            Some(false) => return Err(semantics::provider::OWN_MAVEN_SETTINGS),
            Some(true) => self.maven_files.get(&xml, semantics::maven::active_in),
            None => Vec::new(),
        };
        Ok(MavenProject { available: self.maven_files.get(&pom, semantics::maven::pom_profiles), active, root, xml })
    }

    /// The active file is outside the build, and an inactive Maven profile of its project adds its folder: that profile
    /// and the folder as the pom.xml names it.
    pub fn maven_suggestion(&self) -> Option<(String, String)> {
        if self.state.outside_build().is_none_or(|o| o.no_project) { return None; }
        let project = self.maven_project().ok()?;
        let file = self.state.current_source()?.source();
        let sources = self.maven_sources.get(&project.root.join("pom.xml"), semantics::maven::pom_profile_sources);
        semantics::maven::profile_for(&sources, &project.root, file).filter(|(p, _)| !project.active.contains(p))
    }

    /// What Maven Profiles… asks for: the active profiles as a list, and the profiles the pom.xml declares.
    pub fn maven_profiles_prompt(&self) -> String {
        match self.maven_project() {
            Ok(p) => format!("pom.xml declares: {}. Comma-separated; empty uses the project's defaults. Saving restarts Eclipse JDT LS, which re-imports the project.", p.available.join(", ")),
            Err(why) => why.into(),
        }
    }

    fn save_maven_profiles(&mut self, input: &str) -> Effect {
        if self.disabled(CommandId::MavenProfiles).is_some() { return Effect::default(); }
        let Ok(project) = self.maven_project() else { return Effect::default() };
        let profiles = semantics::maven::parse_list(input);
        if let Some(unknown) = profiles.iter().find(|p| !project.available.contains(p)) {
            self.state.messages.push(format!("Maven profiles were not changed: {unknown} is not a profile of this pom.xml (it declares {})", project.available.join(", ")));
            return Effect { repaint: true, ..Effect::default() };
        }
        if profiles == project.active { return Effect::default(); }
        let (file, tx) = (self.state.semantics.settings_file().to_owned(), self.tx.clone());
        self.state.provider_saves += 1;
        self.jobs.submit(Priority::Visible, move || {
            let result = semantics::provider::set_maven_profiles(&file, &project.root, &project.xml, &profiles);
            let _ = tx.send_blocking(Completion::MavenProfilesSaved { root: project.root, profiles, result });
        });
        Effect { repaint: true, ..Effect::default() }
    }

    fn save_project_provider(&mut self, excluded: Option<bool>) -> Effect {
        let reset = excluded.is_none();
        let id = if reset { CommandId::ResetProjectServerSettings } else { CommandId::ExcludeRubyTooling };
        if self.disabled(id).is_some() { return Effect::default(); }
        let Some((provider, root)) = self.state.project_provider() else { return Effect::default() };
        let (file, tx) = (self.state.semantics.settings_file().to_owned(), self.tx.clone());
        self.state.provider_saves += 1;
        self.jobs.submit(Priority::Visible, move || {
            let result = if reset { semantics::provider::reset_project(&file, semantics::provider::PROVIDERS[provider].id, &root) }
                else { semantics::provider::set_ruby_tooling_excluded(&file, &root, excluded == Some(true)) };
            let _ = tx.send_blocking(Completion::ProjectProviderSaved { provider, root, reset, result });
        });
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn sync_documents(&mut self) {
        let fingerprint = self.state.tabs.iter().fold(self.analysis.revision.wrapping_add(1), |h, t| {
            let loaded = u64::from(t.loaded);
            let current = t.buffer.and_then(|id| self.state.sources.buffers.get(&id)).and_then(|e| e.snapshot.as_ref()).map_or(0, |s| Arc::as_ptr(s) as usize as u64);
            h.wrapping_mul(1_000_003).wrapping_add(loaded).wrapping_mul(1_000_003).wrapping_add(current)
        }) | 1;
        if fingerprint == self.synced { return; }
        self.synced = fingerprint;
        let tabs: Vec<TabId> = self.state.tabs.iter().filter(|t| t.is_file()).filter_map(|t| {
            let entry = self.state.sources.buffers.get(&t.buffer?)?;
            if !t.loaded && !entry.draft.as_ref().is_some_and(crate::draft::Draft::dirty) { return None; }
            let snapshot = entry.snapshot.as_ref()?;
            let large = snapshot.is_large();
            self.state.semantics.wants_source(snapshot.source_meta(), large, self.state.project.as_ref().map(|p| p.root())).then_some(t.id)
        }).collect();
        let previous = self.state.semantics.desired();
        let mut seen = std::collections::HashSet::new();
        let mut docs = Vec::new();
        for tab in tabs {
            let Some(path) = self.state.tabs.iter().find(|t| t.id == tab).map(|t| t.source.clone()) else { continue };
            if !seen.insert(path.clone()) { continue; }
            if let Some(doc) = self.admitted_document(tab, Priority::Background).or_else(|| previous.get(&path).cloned()) { docs.push(doc); }
        }
        let browse = self.state.project.as_ref().map(|p| p.root().to_owned());
        let (jobs, tx) = (&self.jobs, self.tx.clone());
        let root_epoch = self.state.semantics.root_epoch();
        let mut resolve = |provider: usize, dir: PathBuf, file: PathBuf, over: Option<PathBuf>, settings: semantics::provider::Settings| {
            let (tx, browse) = (tx.clone(), browse.clone());
            jobs.submit(Priority::Background, move || {
                // No lookup above the opened folder (else the trusted folder holding the file, else its own folder).
                let within = semantics::provider::lookup_bound(&file, browse.as_deref(), &settings);
                let root = over.or_else(|| (semantics::provider::PROVIDERS[provider].root)(&file, browse.as_deref(), within.as_deref()))
                    .filter(|r| semantics::provider::exists(provider, r, &settings, within.as_deref()));
                // Trust is decided on the root with its links resolved; the project's own programs are found no higher
                // than the trusted folder deciding it, nor than the opened folder.
                let real = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
                let trusted = root.as_deref().and_then(|r| semantics::provider::trusted_bound(r, browse.as_deref().filter(|b| r.starts_with(b)).unwrap_or(r), &settings));
                let serve = root.as_deref().map_or(provider, |r| semantics::provider::serving(provider, r, &settings, within.as_deref(), trusted.as_deref()));
                let _ = tx.send_blocking(Completion::Semantic(semantics::Event::Resolved { root_epoch, provider, dir, root, serve, real, trusted }));
            });
        };
        // Only servers that run can be kept warm.
        let held: Vec<(&Path, Option<lenz_content::highlight::Language>)> = match self.state.semantics.running() {
            false => Vec::new(),
            true => {
                let mut seen = std::collections::HashSet::new();
                // A template keeps the servers of each of its embedded languages warm.
                self.state.tabs.iter().filter(|t| t.is_file() && !is_virtual(&t.source) && seen.insert(&t.source)).flat_map(|t| match crate::template::languages(&t.source) {
                    [] => vec![(t.source.as_path(), t.language.unwrap_or_else(|| highlight::detect(&t.source, "")))],
                    languages => languages.iter().map(|l| (t.source.as_path(), Some(*l))).collect(),
                }).collect()
            }
        };
        let files: Vec<&Path> = self.state.tabs.iter().filter(|t| t.is_file() && !is_virtual(&t.source)).map(|t| t.source.as_path()).collect();
        self.state.semantics.sync(&docs, &held, &files, browse.as_deref(), &mut resolve, &self.tx);
    }

    fn asking_current(&self, asking: &Asking) -> bool {
        asking.project == self.state.project.as_ref().map_or(0, |p| p.generation())
            && asking.source.as_ref().is_none_or(|source| self.state.sources.buffers.get(&source.key.buffer).and_then(|entry| entry.snapshot.as_ref()).is_some_and(|snapshot| source.matches(snapshot)))
            && asking.at.as_ref().is_none_or(|(path, _, version)| self.state.tabs.iter().find(|t| t.source == *path).and_then(|t| self.state.view(t.id)).is_some_and(|v| v.snapshot().key().version == *version))
    }

    fn result_current(state: &State, fence: &crate::analysis::ResultFence, project: u64, open: u64, preview: u64) -> bool {
        use crate::analysis::{ResultSlot, ResultStage};
        match fence.slot {
            ResultSlot::SavedComparison => fence.project == project && state.comparison.as_ref().is_some_and(|comparison| comparison.request == fence.request && comparison.matches(state)),
            ResultSlot::Markers(buffer) => fence.project == project && state.marker_sets.get(&buffer).is_some_and(|markers| markers.request == fence.request
                && fence.source.as_ref().is_some_and(|source| state.sources.buffers.get(&buffer).and_then(|entry| entry.snapshot.as_ref()).is_some_and(|snapshot| source.matches(snapshot)))),
            ResultSlot::Search => fence.project == project && state.results.as_ref().is_some_and(|r| Some(r.id) == fence.result_set && r.id == fence.request
                && matches!((fence.stage, r.kind), (ResultStage::Search, ResultsKind::Text) | (ResultStage::Outline, ResultsKind::Outline) | (ResultStage::Declarations, ResultsKind::Declarations) | (ResultStage::ProjectSyntax, ResultsKind::ProjectSyntax))),
            ResultSlot::Navigation => fence.project == project && state.navigation.as_ref().is_some_and(|navigation| navigation.request == fence.request
                && match fence.stage {
                    ResultStage::NavigationRank => true,
                    ResultStage::NavigationValidate => fence.result_set == Some(navigation.revision) && fence.node.is_some_and(|index| index < navigation.rows.len()),
                    _ => false,
                }),
            ResultSlot::Preview => fence.project == project && fence.request == preview && fence.stage == ResultStage::Preview
                && state.results.as_ref().is_some_and(|r| Some(r.id) == fence.result_set && r.selected == fence.node),
            ResultSlot::Validate => fence.project == project && fence.request == open && fence.stage == ResultStage::Validate
                && state.results.as_ref().is_some_and(|r| Some(r.id) == fence.result_set && fence.node.is_some_and(|i| i < r.hits.len())),
            ResultSlot::Index => fence.project == state.project.as_ref().map_or(0, |p| p.generation())
                && state.asking.as_ref().is_some_and(|a| a.request == fence.request && a.indexed() && a.project == fence.project),
            ResultSlot::Semantic { server, lane } => {
                if fence.project != state.project.as_ref().map_or(0, |p| p.generation()) || !state.semantics.can_ask(server) { return false; }
                if fence.source.as_ref().is_some_and(|source| !state.sources.buffers.get(&source.key.buffer).and_then(|entry| entry.snapshot.as_ref()).is_some_and(|snapshot| source.matches(snapshot))) { return false; }
                match lane {
                    semantics::Lane::Foreground => state.asking.as_ref().is_some_and(|asking| asking.request == fence.request && asking.project == fence.project && asking.source == fence.source),
                    semantics::Lane::Hierarchy => state.results.as_ref().is_some_and(|r| Some(r.id) == fence.result_set && r.hierarchy.as_ref().is_some_and(|h| h.session == server && h.loading(fence.request) == fence.node
                        && fence.node.and_then(|node| h.nodes.get(node)).is_some_and(|node| Self::hierarchy_item_current(state, &node.call)))),
                    semantics::Lane::Hover | semantics::Lane::Highlight | semantics::Lane::Completion | semantics::Lane::CompletionDetail | semantics::Lane::Signature | semantics::Lane::CodeAction | semantics::Lane::Format | semantics::Lane::AutoInsert | semantics::Lane::Rename | semantics::Lane::Debugger(_) => false,
                }
            }
        }
    }

    fn changed_result_source(state: &State, path: &Path, doc: &Document, buffer: Option<crate::text::BufferId>) -> bool {
        state.sources.buffers.iter().filter(|(id, _)| !state.saved_buffer(**id)).filter_map(|(id, entry)| Some((*id, entry.snapshot.as_ref()?))).any(|(id, source)| {
            let captured = buffer == Some(id);
            let target = captured || source.source() == path || state.sources.aliases.get(path) == Some(&id)
                || state.tabs.iter().any(|tab| tab.buffer == Some(id) && (tab.source == path || tab.canonical.as_deref() == Some(path)));
            target && (!source.matches_document(doc) || captured && source.source() != doc.source())
        })
    }

    fn target_source<'a>(state: &'a State, path: &Path) -> Option<&'a Arc<crate::text::TextSnapshot>> {
        state.sources.buffers.iter().filter(|(buffer, _)| !state.saved_buffer(**buffer)).find_map(|(buffer, entry)| {
            let source = entry.snapshot.as_ref()?;
            if !entry.pinned() && !state.tabs.iter().any(|tab| tab.buffer == Some(*buffer) && tab.loaded) { return None; }
            (source.source() == path || state.sources.aliases.get(path) == Some(buffer)
                || state.tabs.iter().any(|tab| tab.buffer == Some(*buffer) && (tab.source == path || tab.canonical.as_deref() == Some(path)))).then_some(source)
        })
    }

    fn semantic_target_current(&self, target: &semantics::Target) -> bool {
        match (target.stamp, Self::target_source(&self.state, &target.path)) {
            (None, Some(source)) => semantics::SourceVersion::new(&target.doc).matches_snapshot(source),
            (Some(_), None) => true,
            _ => false,
        }
    }

    fn result_target_compatible(&self, target: &semantics::Target) -> bool {
        let Some(results) = &self.state.results else { return true };
        if let Some(source) = results.captured.get(&target.path) {
            return source.identity.key.version == target.doc.version()
                && source.identity.metadata.ptr_eq(&Arc::downgrade(target.doc.source_meta()));
        }
        results.disk_sources.get(&target.hit.path).is_none_or(|source| Some(source.stamp) == target.stamp && Some(source.digest) == target.decoded_digest)
    }

    fn hierarchy_item_current(state: &State, call: &Call) -> bool {
        let Some(path) = call.item["uri"].as_str().and_then(semantics::lsp::uri_path) else { return call.source.is_none() };
        match (&call.source, Self::target_source(state, &path)) {
            (Some(source), Some(current)) => source.matches_snapshot(current),
            (None, None) => true,
            _ => false,
        }
    }

    fn captured_result_current(state: &State, source: &crate::text::TextSnapshot, path: &Path) -> bool {
        let buffer = source.key().buffer;
        state.sources.buffers.get(&buffer).and_then(|entry| entry.snapshot.as_ref())
            .is_some_and(|current| SemanticSource::new(source).matches(current))
            && (source.source() == path || state.sources.aliases.get(path) == Some(&buffer)
                || state.tabs.iter().any(|tab| tab.buffer == Some(buffer) && (tab.source == path || tab.canonical.as_deref() == Some(path))))
    }

    fn invalidate_result_analysis(&mut self) {
        let state = &self.state;
        let (project, open, preview) = (self.project_generation.load(Ordering::Acquire), self.open_seq, self.preview_latest.load(Ordering::Acquire));
        self.analysis.invalidate_results(|fence| Self::result_current(state, fence, project, open, preview));
    }

    fn result_failed(&mut self, fence: &crate::analysis::ResultFence, why: String) -> Effect {
        use crate::analysis::ResultSlot;
        match fence.slot {
            ResultSlot::SavedComparison => {
                if let Some(comparison) = self.state.comparison.as_mut().filter(|c| c.request == fence.request) { comparison.pending = false; comparison.failure = Some(why); }
            }
            // Newer text replaced the comparison: the next rest compares it again. Nothing is drawn from it meanwhile,
            // and the last published markers stay drawn, named as pending.
            ResultSlot::Markers(buffer) => {
                if let Some(markers) = self.state.marker_sets.get_mut(&buffer).filter(|markers| markers.request == fence.request) {
                    markers.request = 0;
                    markers.state = crate::markers::MarkerState::Pending;
                }
            }
            ResultSlot::Search => {
                if let Some(r) = self.state.results.as_mut().filter(|r| Some(r.id) == fence.result_set && r.id == fence.request) {
                    self.project_query = None;
                    r.done = true; r.error = Some(why); r.rebuild_rows(); return Effect { repaint: true, copy: None, ..Effect::default() };
                }
            }
            ResultSlot::Navigation => {
                if self.state.navigation.as_ref().is_some_and(|n| n.request == fence.request) {
                    self.navigation_query = None;
                    return self.navigation_refused(format!("{why}; search again"));
                }
            }
            ResultSlot::Preview => {
                if fence.request == self.preview_latest.load(Ordering::Acquire) && let Some(r) = self.state.results.as_mut().filter(|r| Some(r.id) == fence.result_set && r.selected == fence.node) {
                    r.preview = None; self.state.messages.push(format!("Cannot preview: {why}")); return Effect { repaint: true, copy: None, ..Effect::default() };
                }
            }
            ResultSlot::Validate => {
                if fence.request == self.open_seq && let (Some(id), Some(index)) = (fence.result_set, fence.node) {
                    return self.complete_source(Completion::Validated { id, open: fence.request, index, result: Err(why) }, None);
                }
            }
            ResultSlot::Index => {
                if let Some(asking) = self.state.asking.as_ref().filter(|a| a.request == fence.request) {
                    self.state.messages.push(format!("{}: {why}; try again", asking.ask.label()));
                    return self.answered(fence.request);
                }
            }
            ResultSlot::Semantic { server, lane } => match lane {
                semantics::Lane::Foreground => {
                    if let Some(asking) = self.state.asking.as_ref().filter(|a| a.request == fence.request && a.project == fence.project) {
                        let message = format!("{}: {why}; try again", asking.ask.label());
                        self.state.messages.push(message.clone());
                        if let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Symbols) { r.error = Some(message); }
                        return self.answered(fence.request);
                    }
                }
                semantics::Lane::Hierarchy => {
                    if let Some(r) = self.state.results.as_mut().filter(|r| Some(r.id) == fence.result_set)
                        && let Some(h) = r.hierarchy.as_mut().filter(|h| h.session == server)
                        && let Some(node) = h.loading(fence.request).filter(|node| Some(*node) == fence.node)
                    { h.failed(node, fence.request, why); r.rebuild_hierarchy(); return Effect { repaint: true, copy: None, ..Effect::default() }; }
                }
                semantics::Lane::Hover | semantics::Lane::Highlight | semantics::Lane::Completion | semantics::Lane::CompletionDetail | semantics::Lane::Signature | semantics::Lane::CodeAction | semantics::Lane::Format | semantics::Lane::AutoInsert | semantics::Lane::Rename | semantics::Lane::Debugger(_) => {}
            },
        }
        Effect::default()
    }

    fn local_result_fence(&self, slot: crate::analysis::ResultSlot, stage: crate::analysis::ResultStage, request: u64, result_set: u64, index: Option<usize>, snapshot: Option<&crate::text::TextSnapshot>) -> crate::analysis::ResultFence {
        crate::analysis::ResultFence { slot, project: self.project_generation.load(Ordering::Acquire), request, stage, result_set: Some(result_set), node: index, source: snapshot.map(SemanticSource::new) }
    }

    /// A reply: check it answers the current request about the snapshot asked, in this project and server
    /// session, then locate its targets off the UI thread (reading files that are not open).
    fn semantic_reply(&mut self, reply: semantics::Reply) -> Effect {
        if self.pending_command.as_ref().is_some_and(|w| w.answers(&reply)) { return self.command_reply(reply); }
        match reply.lane {
            semantics::Lane::Foreground => {}
            semantics::Lane::Hierarchy => return self.hierarchy_reply(reply),
            semantics::Lane::Highlight => return self.occurrences_reply(reply),
            semantics::Lane::Hover => return self.documentation_reply(reply),
            semantics::Lane::Completion => return self.completion_reply(reply),
            semantics::Lane::CompletionDetail => return self.completion_described(reply),
            semantics::Lane::Signature => return self.signature_reply(reply),
            semantics::Lane::CodeAction => return self.code_action_reply(reply),
            semantics::Lane::Format => return self.format_reply(reply),
            semantics::Lane::Rename => return self.rename_reply(reply),
            semantics::Lane::AutoInsert => return self.auto_insert_reply(reply),
            semantics::Lane::Debugger(id) => return self.debugger_opened(id, reply.result),
        }
        let project = self.state.project.as_ref().map_or(0, |p| p.generation());
        let Some(asking) = self.state.asking.as_ref().filter(|a| a.request == reply.request && a.project == project && self.state.semantics.has_session(reply.session)) else {
            return Effect::default(); // another request, project or server session
        };
        let ask = asking.ask;
        let current = self.asking_current(asking);
        if !current {
            self.state.asking = None;
            self.state.messages.push(format!("{}: the file changed while the language server answered; ask again", ask.label()));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        let mut value = match reply.result {
            Ok(v) => v,
            Err(e) => {
                self.state.messages.push(format!("{}: {e}", ask.label()));
                return self.answered(reply.request);
            }
        };
        let request = asking.request;
        // A hierarchy's root: its place is located as a definition's is.
        if let Ask::CallHierarchy(_) | Ask::TypeHierarchy(_) = ask {
            let Some(mut root) = hierarchy::prepare(&value) else {
                self.state.asking = None;
                let none = if matches!(ask, Ask::TypeHierarchy(_)) { "Not a type" } else { "No call hierarchy here" };
                self.state.messages.push(format!("{}: {none}", ask.label()));
                return Effect { repaint: true, copy: None, ..Effect::default() };
            };
            root.source = root.item["uri"].as_str().and_then(semantics::lsp::uri_path).and_then(|path| reply.sources.get(&path)).cloned();
            value = serde_json::json!([root.at.clone()]);
            if let Some(a) = self.state.asking.as_mut() {
                a.root = Some(root);
            }
        }
        let Some(asking) = self.state.asking.as_ref() else { return Effect::default() };
        if let Some(target) = asking.retrieving.clone() {
            // The text of a virtual source: decoded off the UI thread, opened as read-only retrieved source.
            let serde_json::Value::String(text) = value else {
                self.state.asking = None;
                self.state.messages.push(format!("{}: {} returned no source for {}", ask.label(), reply.provider, target.source.uri));
                return Effect { repaint: true, copy: None, ..Effect::default() };
            };
            let versions = self.versions.clone();
            let fence = crate::analysis::ResultFence { slot: crate::analysis::ResultSlot::Semantic { server: reply.session, lane: reply.lane }, project, request, stage: crate::analysis::ResultStage::Retrieved, result_set: None, node: None, source: asking.source.clone() };
            if self.analysis.request_result(fence.clone(), Priority::Visible, || move |lease| {
                if !lease.wanted() { return; }
                let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                let name = target.source.name();
                let doc = Arc::new(Document::retrieved(PathBuf::from(&*target.source.uri), Path::new(&name), version, &text));
                lease.send(Completion::Retrieved { request, target, doc });
            }).is_err() { return self.result_failed(&fence, "semantic analysis capacity is full".into()); }
            return Effect::default();
        }
        let versions = self.versions.clone();
        let (encoding, provider, session, indexing) = (reply.encoding, reply.provider, reply.session, reply.indexing);
        let origin = self.state.semantics.origin(session).unwrap_or_else(|| provider.to_string());
        let limit = if ask.question() == semantics::Question::Definition { semantics::TARGET_LIMIT } else { semantics::USAGE_LIMIT };
        let asked_path = asking.at.as_ref().filter(|_| ask == Ask::FileSymbols).map(|(path, _, _)| path.clone());
        let by_name = matches!(ask, Ask::Definition | Ask::Peek).then(|| self.ruby_by_name(session, asking.at.as_ref())).flatten();
        let fence = crate::analysis::ResultFence { slot: crate::analysis::ResultSlot::Semantic { server: session, lane: reply.lane }, project, request, stage: crate::analysis::ResultStage::Targets, result_set: None, node: None, source: asking.source.clone() };
        let semantics = &self.state.semantics;
        if self.analysis.request_result(fence.clone(), Priority::Visible, || {
            // Capture a sent-map generation only after a bounded owner slot has been reserved.
            let (open, blocked) = semantics::target_sources(semantics.sent(session), &reply.sources);
            let asked_doc = asked_path.as_ref().and_then(|path| open.get(path).cloned());
            move |lease| {
                let read = |path: &Path| {
                    if !lease.wanted() { return Err("request was cancelled".into()); }
                    if blocked.contains(path) { return Err("target source changed since the request; ask again".into()); }
                    match read(path) {
                        Ok((stamp, bytes)) => {
                            if !lease.wanted() { return Err("request was cancelled".into()); }
                            let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                            Ok((stamp, Arc::new(decode_read(path.to_owned(), version, &bytes))))
                        }
                        Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                        Err(ReadError::Failed(e)) => Err(e),
                    }
                };
                let mut targets = match (ask, asked_doc) {
                    (Ask::FileSymbols, Some(doc)) => semantics::file_symbols_while(&value, &doc, encoding, limit, &|| lease.wanted()),
                    (Ask::FileSymbols, None) => semantics::Targets { failed: vec!["the file is no longer open in the language server; ask again".into()], ..Default::default() },
                    _ => semantics::targets_while(&value, limit, encoding, provider, session, &open, &read, &|| lease.wanted()),
                };
                if let Some(by_name) = &by_name { by_name.add(&mut targets, limit, &read, &|| lease.wanted()); }
                semantics::capture_target_digests(targets.found.iter_mut());
                lease.send(Completion::Targets { request, session, provider, origin, indexing, targets });
            }
        }).is_err() { return self.result_failed(&fence, "semantic analysis capacity is full".into()); }
        Effect::default()
    }

    /// For a Ruby definition: the method name at the asked place, the project's Ruby files and the gem folders of the
    /// bundle `session` serves (once it has listed them), for declarations its index misses (see [`ByName`]).
    fn ruby_by_name(&self, session: u64, at: Option<&(PathBuf, usize, u64)>) -> Option<ByName> {
        let (gems, index) = self.state.semantics.gem_roots(session)?;
        let (path, offset, _) = at?;
        let doc = self.state.current_source().filter(|d| d.source() == path.as_path() && d.language() == Some(lenz_content::highlight::Language::Ruby))?;
        let line = doc.reader_line_range(doc.line_of(*offset));
        let word = doc.word_at(*offset);
        let text = doc.copy_range(line.start..line.end.min(line.start + 4096))?;
        let name = crate::ruby_declarations::method_name(&text, word.start.checked_sub(line.start)?..word.end.checked_sub(line.start)?)?;
        let project = self.state.project.as_ref().filter(|p| path.starts_with(p.root()));
        let files = project.map(|p| p.paths().iter().filter(|r| r.ends_with(".rb")).map(|r| p.root().join(&**r)).collect()).unwrap_or_default();
        Some(ByName { name, gems, index, files, root: project.map(|p| p.root().to_owned()) })
    }

    /// One server's answer to the current request arrived (or failed): the request ends with the last one.
    fn answered(&mut self, request: u64) -> Effect {
        let Some(a) = self.state.asking.as_mut().filter(|a| a.request == request) else { return Effect::default() };
        a.remaining = a.remaining.saturating_sub(1);
        if a.remaining == 0 {
            let ask = a.ask;
            self.state.asking = None;
            if ask == Ask::Symbols
                && let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Symbols)
            {
                r.done = true;
            }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn resume_layout(&mut self, intent: LayoutIntent) -> Effect {
        match intent.purpose {
            LayoutPurpose::Command(command) => {
                let reveal = matches!(&command, Command::MoveCaret(_) | Command::Extend(_));
                let effect = self.command(command);
                if reveal && effect.repaint { self.keep_selection_visible(); }
                effect
            }
            LayoutPurpose::Selection => { self.keep_selection_visible(); Effect::default() }
            LayoutPurpose::Reveal { line, byte } => { self.bring_into_view(intent.request.tab, line, byte); Effect::default() }
            LayoutPurpose::Band { line, row } => { self.clear_of_band(intent.request.tab, line, row); Effect::default() }
        }
    }

    fn complete(&mut self, completion: Completion) -> Effect { self.complete_source(completion, None) }

    fn complete_source(&mut self, completion: Completion, buffer: Option<crate::text::BufferId>) -> Effect {
        match completion {
            Completion::WorkspacePrepared { request, apply, result } => self.workspace_prepared(request, apply, result),
            #[cfg(all(feature = "ai", unix))]
            Completion::Companion { door, event, disk } => self.companion_event(door, event, disk),
            #[cfg(all(feature = "ai", unix))]
            Completion::Shown { project, by, drawn, said, reply } => self.claude_shows(project, by, *drawn, said, reply),
            #[cfg(all(feature = "ai", unix))]
            Completion::AgentsMissing(missing) => self.agents_missing(missing),
            #[cfg(feature = "ai")]
            Completion::Canvas { of, painted } => self.canvas_painted(&of, painted),
            #[cfg(feature = "ai")]
            Completion::CanvasSaved { path, without, outcome } => self.canvas_saved(&path, without, outcome),
            #[cfg(feature = "ai")]
            Completion::CanvasRead { id, project, read } => self.canvas_read(id, project, read),
            Completion::ArchiveListed(listed) => self.archive_listed(listed),
            Completion::ArchiveLoaded(loaded) => self.archive_loaded(*loaded),
            Completion::ArchiveSaved(saved) => self.archive_saved(*saved),
            Completion::ArchiveRechecked(reply) => self.archive_rechecked(*reply),
            Completion::ArchiveRecovered { ticket, result } => self.restore_archive_loaded(ticket, result),
            Completion::TerminalStarted { id, generation, result } => {
                let mut effect = self.terminal_started(id, generation, result);
                // A run whose program could not start ends here.
                effect.repaint |= self.test_run_wake(id).repaint;
                effect.repaint |= self.launch_wake(id).repaint;
                effect
            }
            Completion::Debug { id, message } => self.debug_message(id, message),
            Completion::DebugConnected { id, result } => self.debug_connected(id, result),
            Completion::ChangedFiles { request, root, branch, result } => self.changed_files_found(request, &root, branch, result),
            Completion::TestsRead { run, file, tests } => self.tests_read(run, file, tests),
            Completion::TerminalWake { id, generation } => {
                let mut effect = self.terminal_wake(id, generation);
                self.own_exit(id);
                effect.repaint |= self.test_run_wake(id).repaint;
                effect.repaint |= self.launch_wake(id).repaint;
                effect
            }
            Completion::ExplorerCopied { request, copied, result } => self.explorer_copied(request, copied, result),
            Completion::FileClipboard { request, result } => self.file_clipboard_finished(request, result),
            Completion::ClipboardTextReady { ticket, text } => self.clipboard_text_ready(ticket, text),
            Completion::CsvPrepared(reply) => self.csv_prepared(reply),
            Completion::SavedCompared { request, changes, line_endings_differ } => {
                if let Some(comparison) = self.state.comparison.as_mut().filter(|c| c.request == request) { comparison.changes = changes; comparison.line_endings_differ = line_endings_differ; comparison.pending = false; }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ChangeChecked {request,unchanged} => self.change_checked(request,unchanged),
            Completion::MarkersDue => Effect::default(),
            Completion::Marked { request, buffer, result } => self.marked(request, buffer, result),
            Completion::AnalysisWake => Effect::default(),
            Completion::Analyzed { ticket, result } => {
                if let Some(tag) = ticket.result() {
                    if !self.analysis.accepts(&ticket) { return Effect::default(); }
                    let current = Self::result_current(&self.state, &tag.fence, self.project_generation.load(Ordering::Acquire), self.open_seq, self.preview_latest.load(Ordering::Acquire));
                    let target_buffer = match tag.fence.slot {
                        crate::analysis::ResultSlot::Validate => tag.fence.source.as_ref().map(|source| source.key.buffer),
                        crate::analysis::ResultSlot::Markers(buffer) => Some(buffer),
                        _ => None,
                    };
                    if !self.analysis.acknowledge_result(tag) { return Effect::default(); }
                    return if current { self.complete_source(*result, target_buffer) } else { self.result_failed(&tag.fence, "source or semantic request context changed".into()) };
                }
                let current = ticket.buffer().and_then(|buffer| self.state.sources.buffers.get(&buffer)).and_then(|entry| entry.snapshot.as_ref())
                    .is_some_and(|snapshot| ticket.matches(snapshot, self.project_generation.load(Ordering::Relaxed)));
                if current && self.analysis.accepts(&ticket) { self.complete_source(*result, ticket.buffer()) } else { Effect::default() }
            }
            Completion::LaidOut(done) => {
                let pane = done.pane as usize;
                let result = self.layouts.finish(*done, |r| layout_current(&self.state, r));
                let failed = result.as_ref().is_some_and(|(_, delta)| delta.is_none());
                if failed {
                    self.layout_intents[pane] = None;
                    self.state.messages.push("Source layout failed; try the navigation again".into());
                }
                let applied = result.and_then(|(request, delta)| delta.map(|delta| (request, delta))).is_some_and(|(request, delta)| {
                    self.state.layout_view(&request).is_some_and(|view| view.tab.layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply(delta))
                });
                let mut effect = Effect { repaint: applied || failed, copy: None, ..Effect::default() };
                if applied && let Some(intent) = self.layout_intents.get_mut(pane).and_then(Option::take).filter(|intent| layout_intent_current(&self.state, intent)) {
                    let resumed = self.resume_layout(intent);
                    effect.repaint |= resumed.repaint; effect.copy = resumed.copy;
                }
                effect
            }
            Completion::Projected(done) => {
                Effect { repaint: self.projections.finish(done, |r| projection_current(&self.state, r)), copy: None, ..Effect::default() }
            }
            Completion::ProviderSettingsSaved { result } => {
                self.state.provider_saves = self.state.provider_saves.saturating_sub(1);
                self.state.semantics.written();
                if let Err(why) = result { self.state.messages.push(format!("Language server settings were not saved: {why}")); }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ThisClass { request, tab, version, class } => {
                // Only the latest ask, about the text still shown.
                if request != self.this_latest.load(Ordering::Relaxed) || self.state.active != Some(tab) || self.state.view(tab).is_none_or(|v| v.snapshot().key().version != version) { return Effect::default(); }
                match class {
                    Some(name) => self.select_in_active(name),
                    None => { self.state.messages.push(format!("{}: no class around `this`", Ask::Definition.label())); Effect { repaint: true, ..Effect::default() } }
                }
            }
            Completion::MavenProfilesSaved { root, profiles, result } => {
                self.state.provider_saves = self.state.provider_saves.saturating_sub(1);
                match result {
                    Ok(()) => {
                        if let Some((provider, _)) = semantics::provider::for_language(highlight::Language::Java) {
                            self.cancel_semantic_analysis();
                            self.state.semantics.reload_project(provider, &root);
                            self.synced = 0;
                        }
                        let which = if profiles.is_empty() { "its default profiles only".to_owned() } else { profiles.join(", ") };
                        // The folder's name: a status message never carries a full path.
                        let project = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
                        self.state.messages.push(format!("Maven profiles for {project}: {which}. Eclipse JDT LS restarts and imports the project with them."));
                    }
                    Err(why) => self.state.messages.push(format!("Maven profiles were not changed: {why}")),
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ProjectProviderSaved { provider, root, reset, result } => {
                self.state.provider_saves = self.state.provider_saves.saturating_sub(1);
                match result {
                    Ok(()) => {
                        if self.state.project_provider() == Some((provider, root.clone())) || self.state.asking.as_ref().is_some_and(|a| a.ask == Ask::Symbols) {
                            if self.state.asking.as_ref().is_some_and(|a| a.ask == Ask::Symbols)
                                && let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Symbols)
                            {
                                r.done = true;
                                r.error = Some("Language server settings changed; find symbols again".into());
                            }
                            self.state.asking = None;
                            self.state.semantics.cancel();
                        }
                        self.cancel_semantic_analysis();
                        self.state.semantics.reload_project(provider, &root);
                        self.synced = 0;
                        self.state.messages.push(format!("{} for {}. Its enabled language server will restart.", if reset { "Project language server settings reset to inherited defaults" } else if self.state.semantics.settings().ruby_tooling_excluded(&root) { "Ruby tooling gem exclusions enabled; navigation into those gems is unavailable" } else { "Ruby tooling gem exclusions disabled" }, root.display()));
                    }
                    Err(why) => self.state.messages.push(format!("Project language server settings were not changed: {why}")),
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ToolRows { ask, rows } => self.tool_rows(ask, rows),
            Completion::ToolOutput { job, text } => self.tool_output(job, &text),
            Completion::ToolBytes { job, bytes } => self.tool_bytes(job, bytes),
            Completion::ToolDone { job, result } => self.tool_done(job, result),
            Completion::ToolsSeen { request, seen } => self.tools_seen(request, seen),
            Completion::ServerRuntimes { request, paths } => {
                if request != self.runtime_request { return Effect::default(); }
                if let Some(model) = &mut self.state.server_runtime { model.message = if paths.is_empty() { format!("No installed {} runtime was found. Type the path to its executable or install folder above.", model.kind.label()) } else { String::new() }; model.candidates = paths; }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ProjectFormatted { request, result } => self.project_formatted(request, result),
            Completion::RecentBranches(found) => {
                for (root, branch) in found {
                    match branch { Some(b) => { self.state.recent_branches.insert(root, b); } None => { self.state.recent_branches.remove(&root); } }
                }
                // Only the roots still recent are kept.
                let recent = &self.state.recent;
                self.state.recent_branches.retain(|root, _| recent.contains(root));
                Effect { repaint: true, ..Effect::default() }
            }
            Completion::Sql(reply) => self.sql_reply(*reply),
            Completion::SqlMetadata { request, result } => self.sql_metadata_reply(request, result),
            Completion::ServerRuntimeSaved { request, kind, result } => {
                if self.state.runtime_saving != Some(request) { return Effect::default(); }
                self.state.runtime_saving = None;
                let message = match result {
                    Ok(path) => {
                        if self.runtime_kind() == Some(kind) { self.state.asking = None; self.state.semantics.cancel(); }
                        self.cancel_semantic_analysis();
                        self.state.semantics.reload_runtime(kind.provider());
                        self.synced = 0;
                        if let Some(model) = &mut self.state.server_runtime { model.configured = path; }
                        self.tool_runtime_chosen(kind.provider());
                        format!("{} runtime saved. Enabled {} language servers are restarting.", kind.label(), kind.provider())
                    }
                    Err(why) => format!("{} runtime was not changed: {why}", kind.label()),
                };
                if let Some(model) = &mut self.state.server_runtime { model.message = message.clone(); }
                self.state.messages.push(message);
                Effect { repaint: true, copy: None, ..Effect::default() }
            }

            Completion::Checked { request, tab, path, stamp } => {
                if request != self.request {
                    return Effect::default();
                }
                match self.cache.take(&path, stamp) {
                    Some(doc) => {
                        self.state.loading = None;
                        self.pending = None;
                        self.show_snapshot(tab, doc, stamp, false);
                    }
                    None => self.load(tab, false),
                }
                self.load_other();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::LibraryRead { generation, read } => {
                if generation != self.project_generation.load(Ordering::Relaxed) { return Effect::default(); }
                self.state.explorer_search = Default::default();
                let (requests, message, revealed) = self.state.libraries.apply(read, self.state.settings.folders_first);
                self.read_libraries(requests);
                if let Some(message) = message { self.state.messages.push(message); }
                if revealed.as_ref().is_some_and(|p| self.state.active().is_some_and(|t| t.source == *p)) { self.state.tree_revision += 1; }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Loaded { request, tab, path, result } => {
                if request != self.request {
                    return Effect::default(); // superseded by a later open, activation or reload
                }
                self.state.loading = None;
                let reload = self.pending.take().is_some_and(|(_, r)| r);
                let authorized = self.reload_source.take();
                if reload && !authorized.as_ref().is_some_and(|source| self.state.source(tab).is_some_and(|now| source.matches(now))) {
                    self.state.messages.push("Reload cancelled: the source changed while it was being read. The draft is retained.".into());
                    self.load_other();
                    return Effect { repaint: true, copy: None, ..Effect::default() };
                }
                match result {
                    Ok((stamp, doc, canonical)) => {
                        // Two spellings of one file (a symlink, `..`) are one document: keep the tab already showing it.
                        let pane = self.state.tabs.iter().find(|t| t.id == tab).map(|t| t.pane);
                        let duplicate = canonical.as_ref().and_then(|c| self.state.tabs.iter().find(|t| t.read_only_side().is_none() && t.id != tab && Some(t.pane) == pane && t.canonical.as_ref() == Some(c)).map(|t| t.id));
                        match duplicate {
                            Some(other) if !reload => {
                                let (active, shown_other) = (self.state.active == Some(tab), self.state.other == Some(tab));
                                self.remove_tab(tab, false);
                                if active {
                                    self.activate(other);
                                } else if shown_other {
                                    self.state.other = Some(other);
                                    self.show_other();
                                }
                            }
                            _ => {
                                if reload && let Some(buffer) = self.state.source(tab).map(|source| source.key().buffer)
                                    && let Some(entry) = self.state.sources.buffers.get_mut(&buffer) {
                                    entry.draft = None;
                                    entry.save = Default::default();
                                    self.forget_recovery(buffer);
                                }
                                if let Some(t) = self.tab_mut(tab) {
                                    t.canonical = canonical;
                                }
                                self.show(tab, doc, stamp, reload);
                            }
                        }
                    }
                    Err(e) if reload => {
                        // Keep the last loaded content; never recreate the file.
                        if let Some(t) = self.tab_mut(tab) {
                            t.unavailable = Some(e);
                            t.stamp = None;
                        }
                    }
                    Err(e) => match self.tab_mut(tab) {
                        // It showed this source before its content was released: it stays, saying why it is empty.
                        Some(t) if t.restore.is_some() && t.restore.as_ref().is_some_and(|r| r.version > 0) => t.unavailable = Some(e),
                        _ => {
                            self.state.messages.push(format!("Cannot open {}: {e}", path.display()));
                            if self.pending_goto.as_ref().is_some_and(|(p, _)| *p == normalized(&path)) {
                                self.pending_goto = None;
                            }
                            // The tab never showed anything: it goes, and the reader returns to a neighbour.
                            self.remove_tab(tab, true);
                        }
                    },
                }
                self.load_other();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            // For each shown tab of that version (both panes may show one snapshot).
            Completion::CheckedOut { request, root, label, made, result } => {
                if self.state.checkout_running != Some(request) {
                    return Effect::default();
                }
                self.state.checkout_running = None;
                let retry = self.pending_checkout.take();
                if result.is_err() || made { self.checkout_sources.clear(); }
                // The folder changed meanwhile: what happened there is still said, naming it; nothing here reloads.
                let here = self.state.repo.as_ref().is_some_and(|r| r.root == root);
                let place = if here { String::new() } else { format!(" in {}", root.display()) };
                if here {
                    self.state.branches = None;
                    if let Some(r) = self.state.repo.as_mut()
                        && let Some(head) = lenz_content::branches::head(&r.root, &r.git_dir)
                    {
                        r.head = head;
                        r.signal = lenz_content::branches::head_signal(&r.git_dir);
                    }
                }
                let now = self.state.repo.as_ref().filter(|_| here).map_or(label.clone(), |r| r.head.label());
                match result {
                    Ok(_) if made => self.state.messages.push(format!("Created branch {label}{place}")),
                    Ok(outcome) => {
                        self.finish_checkout_sources(here);
                        self.state.messages.push(format!("Checked out {now}{place}"));
                        if let Some(w) = outcome.warning {
                            self.state.messages.push(format!("Checkout{place}: {w}"));
                        }
                        let stash = lenz_content::branches::SMART_STASH;
                        match outcome.stash_kept {
                            Some(files) if !files.is_empty() => {
                                self.state.messages.push(format!("Smart Checkout{place}: your changes conflict with {now} in {}; they are kept in the stash \"{stash}\" (Git → Resolve Conflicts in Lenz Diff)", files.join(", ")));
                                if here {
                                    self.state.stash_conflicts = Some(files);
                                }
                            }
                            Some(_) => self.state.messages.push(format!("Smart Checkout{place}: your changes could not be put back; they are kept in the stash \"{stash}\"")),
                            None => {}
                        }
                        if here {
                            self.checked_out();
                        }
                    }
                    Err(lenz_content::branches::CheckoutError::Blocked { tracked, untracked }) if here => {
                        let retry = retry.unwrap_or(crate::branches::Retry::Checkout(lenz_content::branches::Target::Branch(label)));
                        self.state.checkout_problem = Some(crate::branches::CheckoutProblem { retry, tracked, untracked, discards: None });
                    }
                    Err(lenz_content::branches::CheckoutError::Blocked { .. }) => self.state.messages.push(format!("Checking out {label}{place} was refused: local changes would be overwritten")),
                    Err(lenz_content::branches::CheckoutError::Git(e)) => self.state.messages.push(format!("{e}{}", if here { String::new() } else { format!(" ({})", root.display()) })),
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Head { root, head } => {
                match self.state.repo.as_mut().filter(|r| r.root == root && Some(&r.head) != head.as_ref()) {
                    Some(r) => {
                        if let Some(head) = head {
                            r.head = head;
                        }
                        self.refresh_git_status();
                        // A read HEAD is a new baseline for every tracked draft.
                        self.markers_moved();
                        Effect { repaint: true, copy: None, ..Effect::default() }
                    }
                    None => Effect::default(),
                }
            }
            Completion::Repo { request, anchor, git_seen, result } => {
                if request != self.repo_requests || self.state.repo_anchor.as_ref() != Some(&anchor) {
                    return Effect::default();
                }
                // Not a repository although a `.git` is there (unreadable, not trusted): not retried every tick.
                self.repo_git_seen = result.is_err().then(||git_seen.clone()).flatten();
                // Git init may finish after an absence was read but before its completion is delivered.
                if result.is_err() && repo_marker(&anchor) != git_seen {
                    self.state.repo_anchor = None; self.sync_repo();
                    return Effect {repaint:true,..Effect::default()};
                }
                self.state.repo_answered = Some(anchor);
                self.state.repo = result.ok();
                self.refresh_git_status();
                self.markers_moved();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::GitStatus { request, root, anchor, result } => {
                if request != self.git_status_requests.load(Ordering::Relaxed) || self.state.repo.as_ref().is_none_or(|r| r.root != root) {
                    return Effect::default();
                }
                self.git_status_running = false;
                self.state.git_status = result.ok().map(|read| crate::branches::Statuses::new(root, anchor, read));
                // New statuses: a file may have become new, untracked, or committed since the last read.
                self.markers_moved();
                if std::mem::take(&mut self.git_status_again) {
                    self.refresh_git_status();
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ReconcileRead { ticket, result } => self.reconcile_read(ticket, result),
            Completion::ReconcileChecked { ticket, choice, result } => self.reconcile_checked(ticket, choice, result),
            Completion::BranchTracking { request, root, result } => {
                let current = request == self.branches_requests.load(Ordering::Relaxed) && self.state.repo.as_ref().is_some_and(|r| r.root == root);
                let (Some(v), Ok(track)) = (self.state.branches.as_mut().filter(|_| current), result) else { return Effect::default() };
                if let Some((cached, refs, _)) = self.branches_cache.as_mut().filter(|(cached, ..)| *cached == root) { let _ = cached; refs.track = track.clone(); }
                v.refs.track = track;
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Branches { request, root, result } => match self.state.branches.as_mut().filter(|_| request == self.branches_requests.load(Ordering::Relaxed) && self.state.repo.as_ref().is_some_and(|r| r.root == root)) {
                Some(v) => {
                    v.loading = false;
                    match result {
                        Ok((mut refs, worktrees)) => {
                            // The last counts stay until the fresh ones are read, for the branches still there.
                            refs.track = std::mem::take(&mut v.refs.track).into_iter().filter(|(b, _)| refs.upstream.contains_key(b)).collect();
                            if !v.worktrees_only && !v.revisions_only {
                                self.branches_cache = Some((root, refs.clone(), worktrees.clone()));
                            }
                            (v.refs, v.worktrees) = (refs, worktrees);
                            v.has_snapshot = true;
                        }
                        Err(e) => v.error = Some(e),
                    }
                    let none = v.worktrees_only && v.error.is_none() && self.state.branch_rows("").is_empty();
                    if let Some(v) = self.state.branches.as_mut().filter(|_| none) {
                        v.error = Some("No other worktree".into());
                    }
                    Effect { repaint: true, copy: None, ..Effect::default() }
                }
                None => Effect::default(),
            },
            Completion::CommitLoaded { request, result } => match self.state.commit.as_mut().filter(|c| c.request == request) {
                Some(c) => {
                    c.details = Some(result);
                    Effect { repaint: true, copy: None, ..Effect::default() }
                }
                None => Effect::default(),
            },
            Completion::Blamed { tab, request, root, hunks, done } => {
                let Some(snapshot) = self.state.source(tab).cloned() else { return Effect::default() };
                let Some(b) = self.tab_mut(tab).and_then(|t| t.blame.as_mut()).filter(|b| b.request == request && b.matches(&snapshot) && b.error.is_none()) else { return Effect::default() };
                b.apply(root, hunks);
                match done {
                    Some(Ok(())) => b.done = true,
                    Some(Err(e)) => {
                        b.fail(e.clone());
                        self.state.messages.push(format!("Annotate with Git Blame: {e}"));
                    }
                    None => {}
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::SelectionSteps { request, steps } => {
                let Some((id, version, from, _, reveal)) = self.expanding.take_if(|e| e.3 == request) else { return Effect::default() };
                // Still that tab, version and selection; else the answer is stale.
                let current = self.state.active().is_some_and(|t| t.id == id && t.selection().unwrap_or(Selection { anchor: 0, head: 0 }) == from)
                    && self.state.source(id).is_some_and(|s| s.key().version == version);
                if !current { return Effect::default(); }
                let Some(steps) = steps else { self.state.messages.push("Selection expansion unavailable; try again".into()); return Effect { repaint: true, copy: None, ..Effect::default() }; };
                self.start_expansion(id, version, from, steps, reveal)
            }
            Completion::Matched { tab, request, version, result } => {
                let snapshot = self.state.source(tab).cloned();
                let Some(t) = self.tab_mut(tab) else { return Effect::default() };
                // A find closed while this search ran: show its match, then let it go.
                if t.find.is_none() && let Some(closing) = t.closing_find.take() {
                    let Ok((matches, _)) = result else { return Effect::default() };
                    if closing.request != request || closing.version != version { return Effect::default() }
                    let at = t.selection().zip(snapshot.as_ref()).map_or((t.top_line, 0), |(s, d)| {
                        let at = s.anchor.min(s.head);
                        let line = d.line_of(at);
                        (line, at - d.reader_line_range(line).start)
                    });
                    let mut f = closing;
                    (f.matches, f.pending) = (matches.into(), false);
                    f.current = f.at_or_after(at.0, at.1);
                    t.find = Some(f);
                    let effect = self.show_match(tab);
                    if let Some(t) = self.tab_mut(tab) { t.find = None; }
                    return Effect { repaint: true, ..effect };
                }
                let Some(f) = t.find.as_mut().filter(|f| f.request == request && f.version == version) else { return Effect::default() };
                f.pending = false;
                match result {
                    Err(e) => {
                        (f.error, f.matches, f.current, f.capped) = (Some(e), Vec::new().into(), None, false);
                        Effect { repaint: true, ..Effect::default() }
                    }
                    Ok((matches, capped)) => {
                        (f.error, f.matches, f.capped) = (None, matches.into(), capped);
                        let at = t.selection().zip(snapshot.as_ref()).map_or((t.top_line, 0), |(s, d)| {
                            let at = s.anchor.min(s.head);
                            let line = d.line_of(at);
                            (line, at - d.reader_line_range(line).start)
                        });
                        let f = t.find.as_mut().expect("checked above");
                        f.current = f.at_or_after(at.0, at.1);
                        let mut effect = if f.reveal { self.show_match(tab) } else { Effect::default() };
                        // Completion changes the counter even when there is no match to reveal.
                        effect.repaint = true;
                        effect
                    }
                }
            }
            Completion::Highlighted { version, parsed, folds, declarations, tests, problems } => {
                let (parsed, folds, declarations, tests) = (parsed.map(Arc::new), folds.map(Arc::new), declarations.map(Arc::new), tests.map(Arc::new));
                let source = self.state.tabs.iter().filter_map(|t| self.state.view(t.id)).find(|v| v.snapshot().key().version == version
                    && buffer.is_none_or(|buffer| v.snapshot().key().buffer == buffer)).map(|v| SemanticSource::new(v.snapshot()));
                let snapshot = self.state.tabs.iter().filter_map(|t| self.state.source(t.id)).find(|s| s.key().version == version && buffer.is_none_or(|b| b == s.key().buffer)).cloned();
                if let (Some(snapshot), Some(problems)) = (&snapshot, problems) {
                    if !problems.items.iter().any(|d| d.severity == crate::semantics::diagnostics::Severity::Error) { self.state.syntax_locations.remove(snapshot.source()); }
                    else if self.state.syntax_locations.len() < 1024 || self.state.syntax_locations.contains_key(snapshot.source()) {
                        self.state.syntax_locations.insert(snapshot.source().to_owned(), problems.items.iter().filter(|d| d.severity == crate::semantics::diagnostics::Severity::Error).map(|d| crate::semantics::diagnostics::PublishedDiagnostic {
                            line: snapshot.line_of(d.range.start), message: d.message.chars().take(512).collect(), severity: d.severity,
                        }).collect());
                    }
                    self.state.syntax_problems.retain(|id, _| self.state.tabs.iter().any(|t| t.buffer == Some(*id)));
                    self.state.merged_problems.get_mut().unwrap_or_else(|e| e.into_inner()).retain(|(id, _), _| self.state.tabs.iter().any(|t| t.buffer == Some(*id)));
                    self.state.syntax_problems.insert(snapshot.key().buffer, problems);
                }
                let mut repaint = false;
                for t in self.shown_mut(version, buffer).filter(|t| t.highlights.is_none()) {
                    t.highlights = parsed.clone();
                    if parsed.is_some() { t.held_highlights = None; }
                    t.parsed_source = source.clone();
                    t.folds = folds.clone();
                    t.declarations = declarations.clone();
                    // A draft that does not parse keeps the list its edits moved here.
                    t.tests = tests.clone().map(|items| crate::test_items::TabTests::parsed(t.tests.as_ref(), items, version));
                    // Kept where a region of the same kind still starts on that line; the caret and top line stay shown.
                    if let Some(f) = &folds {
                        t.collapsed.retain(|first, kind| f.starting(first).is_some_and(|r| r.kind == kind));
                    }
                    if let Some(snapshot) = &snapshot { t.reveal_view(snapshot); }
                    repaint |= parsed.is_some();
                }
                Effect { repaint, copy: None, ..Effect::default() }
            }
            Completion::Decorated { session, version, generation, request, data } => {
                if !self.state.semantics.can_ask(session) { return Effect::default(); }
                // Made under an older setting, or answering a request superseded since (a refresh, a server that
                // finished loading): dropped; the current one is asked for.
                let kind = data.kind();
                let source = self.state.tabs.iter().filter(|t| buffer.is_none_or(|buffer| t.buffer == Some(buffer))).filter_map(|t| self.state.view(t.id))
                    .find(|v| v.snapshot().key().version == version).map(|v| v.snapshot().source().to_owned());
                if generation != self.decor_generation[kind as usize] || source.is_none_or(|p| self.state.semantics.latest(&p, kind) != Some(request)) {
                    return Effect::default();
                }
                let mut repaint = false;
                let sources = &self.state.sources.buffers;
                for t in self.state.tabs.iter_mut().filter(|t| buffer.is_none_or(|buffer| t.buffer == Some(buffer))
                    && t.buffer.and_then(|id| sources.get(&id)).and_then(|e| e.snapshot.as_ref()).is_some_and(|s| s.key().version == version)) {
                    t.decor_source = t.buffer.and_then(|id| sources.get(&id)).and_then(|e| e.snapshot.as_ref()).map(|s| SemanticSource::new(s));
                    match &data {
                        crate::decor::Decorated::Hints(h) => {
                            t.hints = Some((version, h.clone()));
                            t.set_top(t.top_line, 0); // wrapped rows change
                        }
                        crate::decor::Decorated::Tokens(k) => { t.tokens = Some((version, k.clone())); t.held_tokens = None; }
                    }
                    repaint = true;
                }
                Effect { repaint, copy: None, ..Effect::default() }
            }
            Completion::Rendered { version, preview } => {
                // Superseded: another version, tab or presentation.
                let preview = Some(preview.map(|mut preview| { preview.version = version; Arc::new(preview) }));
                let source = self.state.tabs.iter().filter_map(|t| self.state.source(t.id)).find(|s| s.key().version == version && buffer.is_none_or(|b| b == s.key().buffer)).map(|s| SemanticSource::new(s));
                let mut repaint = false;
                for t in self.shown_mut(version, buffer).filter(|t| t.preview.is_none() && !t.markdown_source) {
                    t.preview = preview.clone();
                    t.preview_source = source.clone();
                    t.held = None;
                    repaint = true;
                }
                Effect { repaint, copy: None, ..Effect::default() }
            }
            Completion::PreviewImages { version, doc, images } => {
                let mut repaint = false;
                for t in self.shown_mut(version, buffer) {
                    // Only for the preview they were decoded for, once.
                    let Some(Ok(p)) = t.preview.as_ref().filter(|p| p.as_ref().is_ok_and(|p| Arc::ptr_eq(&p.doc, &doc) && p.images.is_none())) else { continue };
                    let p = crate::markdown::Preview { version: p.version, doc: doc.clone(), syntax: p.syntax.clone(), images: Some(images.clone()) };
                    t.preview = Some(Ok(Arc::new(p)));
                    repaint = true;
                }
                Effect { repaint, copy: None, ..Effect::default() }
            }
            Completion::LinkHeadings { request, headings } => self.link_headings(request, headings),
            Completion::Dbt { request, reply } => self.dbt_reply(request, reply),
            Completion::PlacesChecked { generation, missing } => {
                if self.project_generation.load(Ordering::Relaxed) != generation {
                    return Effect::default(); // a replaced root's
                }
                self.state.missing = missing;
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::BreakpointsRead { generation, file, result } => {
                if self.project_generation.load(Ordering::Relaxed) != generation { return Effect::default(); }
                self.breakpoints_read(file, result)
            }
            Completion::RunConfigurationsRead { generation, asked, found, runs } => {
                if self.project_generation.load(Ordering::Relaxed) != generation { return Effect::default(); }
                self.run_configurations_read(asked, found, runs)
            }
            Completion::PlacesRead { generation, file, from, result } => {
                if self.project_generation.load(Ordering::Relaxed) != generation {
                    return Effect::default();
                }
                match result {
                    Ok(saved) => {
                        // A tab opened meanwhile (a New File, say) is the user's latest choice, as an opened file is.
                        let workspace = (self.restore_workspace && self.state.tabs.is_empty()).then(|| saved.workspace.clone()).flatten();
                        self.apply_places(file, &from, saved);
                        if let Some(workspace) = workspace { self.apply_workspace(*workspace); }
                    }
                    Err(crate::places::ReadError::OtherVersion) => self.state.messages.push("Places file is from another version; not saved".into()),
                    Err(crate::places::ReadError::Broken(e)) => {
                        // Kept beside it rather than saved over; when it cannot be moved, nothing is saved.
                        let kept = std::fs::rename(&from, from.with_extension("json.unreadable")).is_ok();
                        if kept {
                            self.apply_places(file.clone(), &file, Default::default());
                        }
                        let kept = if kept { "; the file is kept as .json.unreadable" } else { "; nothing will be saved this session" };
                        self.state.messages.push(format!("Bookmarks and recent places could not be read: {e}{kept}"));
                    }
                }
                self.restore_workspace = false;
                // Open files' marks follow their current text.
                for (source, doc) in self.state.tabs.iter().filter_map(|t| self.state.source(t.id).map(|s| (t.source.clone(), s.clone()))).collect::<Vec<_>>() {
                    if self.state.places.has_marks(&source) {
                        Arc::make_mut(&mut self.state.places).relocate(&source, &doc);
                    }
                }
                self.places_changed();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::PlacesMerged { generation, seq, places } => {
                // Taken only for this project's latest save: a change made since sends a save that merges again.
                let current = self.project_generation.load(Ordering::Relaxed) == generation && self.places_seq == seq;
                let Some(file) = self.places_file.clone().filter(|_| current) else { return Effect::default() };
                self.state.places = Arc::new(places);
                self.places_saver.base(file, self.state.places.clone());
                let mut moved = false;
                for (source, doc) in self.state.tabs.iter().filter_map(|t| self.state.source(t.id).map(|s| (t.source.clone(), s.clone()))).collect::<Vec<_>>() {
                    if self.state.places.has_marks(&source) {
                        moved |= Arc::make_mut(&mut self.state.places).relocate(&source, &doc);
                    }
                }
                // Only a real move saves again; otherwise a merge would answer every save.
                if moved {
                    self.places_changed();
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Scanned { generation, batch } => {
                let Some(p) = self.state.project.as_mut().filter(|p| p.walk == generation) else {
                    return Effect::default(); // a replaced root's (or superseded rescan's) walk
                };
                let done = batch.done;
                let paths: Vec<Arc<str>> = batch.paths.iter().map(|p| Arc::from(p.as_str())).collect();
                let rescan = p.refreshing();
                if !rescan || done { self.state.explorer_search = Default::default(); }
                let before = if rescan && done { p.paths() } else { Vec::new() };
                p.add(batch);
                if !rescan {
                    self.state.index.enqueue(paths, false);
                } else if done {
                    // A rescan's inventory replaced the old one: drop records of files that went, queue new ones.
                    let now: std::collections::HashSet<Arc<str>> = p.paths().into_iter().collect();
                    self.state.index.retain(&now);
                    let before: std::collections::HashSet<_> = before.into_iter().collect();
                    let coarse = self.rescan_changes.overflow || !self.rescan_changes.paths.is_empty();
                    let changes: Vec<_> = before.difference(&now).map(|rel| (rel.clone(), false))
                        .chain(now.iter().filter(|rel| coarse || !before.contains(*rel)).filter_map(|rel| {
                            let path = p.root().join(rel.as_ref());
                            (!before.contains(rel) || self.rescan_changes.touches(&path)).then_some((rel.clone(), true))
                        })).collect();
                    self.notify_project_changes(changes);
                    if !self.rescan_again { self.rescan_changes = Change::default(); }
                }
                self.pump_index();
                if done {
                    self.rewatch(); // folders the walk found
                    self.find_run_configurations();
                    self.ask_tools();
                    self.rescanning = false;
                    if std::mem::take(&mut self.rescan_again) {
                        self.rescan();
                    }
                }
                let Some(p) = self.state.project.as_mut() else { return Effect::default() };
                if p.ranking.is_none() && p.finder.as_ref().is_some_and(|f| !f.ready) {
                    self.rank();
                }
                if let Some(n) = &mut self.state.navigation
                    && (matches!(n.scope, crate::navigation::Scope::All | crate::navigation::Scope::Files)
                        || rescan && done && n.scope == crate::navigation::Scope::Symbols)
                { n.dirty = true; if !n.pending { self.rank_navigation(); } }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Navigation {request, files, indexed, found} => {
                let Some(n) = self.state.navigation.as_mut().filter(|n| n.request == request) else { return Effect::default() };
                n.pending = false;
                let dirty = n.dirty;
                if let Some((rows, matched)) = found { n.rows = rows; n.matched = matched; n.revision = request; }
                self.navigation_ready(request);
                if dirty || self.state.project.as_ref().map_or(0, |p| p.files()) != files || self.state.index.coverage().indexed != indexed { self.rank_navigation(); }
                Effect {repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Ranked { generation, seq, searched, hits } => {
                let Some(p) = self.state.project.as_mut().filter(|p| p.generation() == generation) else { return Effect::default() };
                if p.ranking == Some(seq) {
                    p.ranking = None;
                }
                let (Some((hits, matched)), true) = (hits, seq == p.query_seq) else { return Effect::default() };
                let files = p.files();
                if let Some(f) = &mut p.finder {
                    f.hits = hits;
                    f.matched = matched;
                    f.searched = searched;
                    f.ready = searched == files;
                }
                if searched < files {
                    self.rank(); // files arrived while it ran
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Theme(update) => {
                let effect = self.themes.apply(*update);
                self.theme_effect(effect)
            }
            Completion::NavigationOverlay { request, step, best, found, cache } => self.navigation_overlay(request, step, best, found, cache),
            Completion::NavigationValidated { request, revision, index, result } => self.navigation_validated(request, revision, index, result),
            Completion::ProjectSyntax(reply) => self.project_syntax_checked(reply),
            Completion::ProjectListed { id, paths } => self.project_listed(id, paths),
            Completion::ProjectFound { id, step, found } => self.project_found(id, step, found),
            Completion::ProjectRanked { id, step, best, found, cache } => self.project_ranked(id, step, best, found, cache),
            Completion::Found { id, found } => {
                let generation = self.state.project.as_ref().map(|p| p.generation());
                let Some(r) = self.state.results.as_mut().filter(|r| r.id == id && !r.stopped && r.root.as_ref().is_none_or(|(_, g)| Some(*g) == generation)) else {
                    return Effect::default(); // another search, one stopped, or results of a replaced root
                };
                r.disk_sources.extend(found.sources);
                r.hits.extend(found.hits);
                // Rows follow a streaming search at an interval and always after its last batch.
                if found.done || r.rows_built.is_none_or(|at| at.elapsed() >= search::ROWS_INTERVAL) {
                    r.rebuild_rows();
                }
                if let Some(files) = found.files {
                    r.files = files;
                }
                r.searched = found.searched;
                r.failed = found.failed;
                r.error = found.error.or_else(|| r.error.take());
                r.syntax_errors = found.syntax_errors;
                r.done = found.done;
                r.limited = found.limited;
                if r.selected.is_none() && !r.hits.is_empty() {
                    // The first result is selected for preview as soon as it arrives.
                    return self.select_result(0);
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::ResultSpans { id, spans } => match self.state.results.as_mut().filter(|r| r.id == id) {
                Some(r) => {
                    r.spans.extend(spans.into_iter().filter(|(i, _)| r.spans_asked.contains(i)));
                    Effect { repaint: true, copy: None, ..Effect::default() }
                }
                None => Effect::default(),
            },
            Completion::PreviewHighlighted { request, version, parsed } => {
                if self.preview_parsing.is_some_and(|(_, r)| r == request) {
                    self.preview_parsing = None;
                }
                match self.state.results.as_mut().and_then(|r| r.preview.as_mut()).filter(|p| p.doc.version() == version && p.highlights.is_none()) {
                    Some(p) => {
                        p.highlights = parsed.map(Arc::new);
                        Effect { repaint: p.highlights.is_some(), copy: None, ..Effect::default() }
                    }
                    None => Effect::default(),
                }
            }
            Completion::CurrentPreview { id, index, doc } => {
                let Some(r) = self.state.results.as_mut().filter(|r| r.id == id && r.selected == Some(index)) else { return Effect::default() };
                r.preview = Some(search::Preview { index, doc, highlights: None });
                self.highlight_preview();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Previewed { id, index, doc } => {
                let Some(r) = self.state.results.as_mut().filter(|r| r.id == id && r.selected == Some(index)) else { return Effect::default() };
                match doc {
                    Ok((stamp, doc)) => {
                        r.preview = Some(search::Preview { index, doc: doc.clone(), highlights: None });
                        // Nearby results in the same file preview from this snapshot, within the cache's budget.
                        self.cache_document(stamp, doc);
                        self.highlight_preview();
                    }
                    Err(e) => {
                        r.preview = None;
                        if let Some(hit) = r.hits.get(index) { r.stale.insert(hit.path.clone()); }
                        self.state.messages.push(format!("Cannot preview: {e}"));
                        self.highlight_preview();
                    }
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Validated { id, open, index, result } => {
                if open != self.open_seq {
                    return Effect::default(); // the reader moved elsewhere meanwhile
                }
                let Some(r) = self.state.results.as_ref().filter(|r| r.id == id) else { return Effect::default() };
                let (Some(hit), Some(path)) = (r.hits.get(index).cloned(), r.target(index)) else { return Effect::default() };
                let captured = r.captured.get(&path).and_then(|source| source.snapshot.clone());
                let captured_changed = captured.as_ref().is_some_and(|source| !Self::captured_result_current(&self.state, source, &path));
                let result = result.and_then(|(stamp, doc)| {
                    if captured_changed { return Err("the captured draft changed".into()); }
                    let changed = Self::changed_result_source(&self.state, &path, &doc, buffer);
                    if changed { Err("the current source changed".into()) } else { Ok((stamp, doc)) }
                });
                match result {
                    // Opening is committed: the main area moved, the results stay for the next one.
                    Ok((stamp, doc)) => self.open_at(path, &hit, stamp, doc),
                    Err(e) => {
                        if let Some(r) = self.state.results.as_mut().filter(|r| r.id == id) { r.stale.insert(hit.path.clone()); }
                        self.state.messages.retain(|m| !m.starts_with("This result"));
                        self.state.messages.push(format!("This result no longer matches ({e}); rerun the search to update it"));
                        Effect { repaint: true, copy: None, ..Effect::default() }
                    }
                }
            }
            Completion::Indexed { generation, revision, files } => {
                if self.index_revision.load(Ordering::Relaxed) != revision || self.state.project.as_ref().is_none_or(|p| p.generation() != generation) {
                    return Effect::default(); // a replaced root's index
                }
                let mut files = files;
                if let Some(batch) = self.index_batch.take_if(|batch| batch.generation == generation && batch.revision == revision)
                    && let Some(items) = batch.take()
                {
                    let root = batch.root.clone();
                    for item in items {
                        let path = root.join(item.path.as_ref());
                        let current = self.state.tabs.iter().find(|tab| tab.read_only_side().is_none() && (tab.source == path || tab.canonical.as_ref() == Some(&path)))
                            .and_then(|tab| tab.buffer).and_then(|buffer| self.state.sources.buffers.get(&buffer)).and_then(|entry| entry.snapshot.as_ref());
                        let valid = match (item.ticket, current) {
                            (Some(ticket), Some(snapshot)) => ticket.matches(snapshot, generation),
                            (None, None) => true,
                            _ => false,
                        };
                        match item.result.filter(|_| valid) {
                            Some(result) => files.push((item.path, result)),
                            None => self.state.index.invalidate(&item.path, true),
                        }
                    }
                }
                let mut checked = Vec::new();
                let mut added = Vec::new();
                for (path, result) in files {
                    if self.overflow_fingerprints.contains_key(&path) { checked.push((path.clone(), true)); }
                    added.push(path.clone());
                    self.state.index.add(path, result);
                }
                self.state.index.running = false;
                let coverage = self.state.index.coverage();
                // A file's own markers as soon as it is read; everyone's once indexing settles (relations elsewhere).
                if coverage.pending == 0 { self.refresh_hierarchy(None); } else { self.refresh_hierarchy_of(&added); }
                if !self.rescan_changes.overflow {
                    if coverage.limited || coverage.pending == 0 {
                        // A byte-budget stop must not leave semantic recovery waiting for unqueued reads.
                        checked = self.overflow_fingerprints.keys().map(|p| (p.clone(), true)).collect();
                    }
                    self.notify_project_changes(checked);
                }
                let mut rerun = None;
                if let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Declarations) {
                    // Once indexing settles, a query ranked over fewer files runs again to include the rest.
                    if coverage.pending == 0 && r.files < coverage.indexed {
                        rerun = Some(r.query.clone());
                    }
                    r.coverage = Some(coverage);
                }
                if let Some(query) = rerun {
                    self.find_declarations(query);
                }
                if let Some(n) = &mut self.state.navigation
                    && matches!(n.scope, crate::navigation::Scope::All | crate::navigation::Scope::Symbols)
                { n.dirty = true; if !n.pending { self.rank_navigation(); } }
                self.pump_index();
                Effect { repaint: self.state.results.as_ref().is_some_and(|r| r.kind == ResultsKind::Declarations), copy: None, ..Effect::default() }
            }
            Completion::IndexReset { generation, revision, result } => {
                if self.project_generation.load(Ordering::Relaxed) != generation || self.index_revision.load(Ordering::Relaxed) != revision { return Effect::default(); }
                self.index_rebuilding = false;
                match result {
                    Ok(()) => self.state.messages.push("Saved declarations cleared; rebuilding the project index and restarting its language servers…".into()),
                    Err(why) => {
                        self.index_cache = None;
                        self.state.messages.push(format!("Could not clear the saved index: {why}. Rebuilding without cache reuse this session."));
                    }
                }
                if let Some(p) = &self.state.project {
                    self.state.index.enqueue(p.paths(), false);
                    self.state.semantics.restart_project(p.root());
                }
                self.cancel_for_index_rebuild(); self.synced = 0;
                self.changed(Change { overflow: true, ..Change::default() }); self.pump_index();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Changed(mut change) => {
                self.tests_changed(&change.paths, change.overflow);
                // Changed files' declaration records go and are rebuilt.
                let mut coarse = Change { overflow: change.overflow, ..Change::default() };
                let mut files = Vec::new();
                if let Some(p) = &self.state.project {
                    if change.overflow {
                        // Overlapping recovery has no single validated baseline: retain full notifications.
                        self.overflow_fingerprints = if self.overflow_fingerprints.is_empty() && !self.rescan_changes.overflow
                            && self.state.semantics.can_filter_changes() {
                            self.state.index.fingerprints()
                        } else { Default::default() };
                    }
                    if !change.registered.is_empty() {
                        let checks = self.state.index.registration_checks(p.root(), &change.registered);
                        let (tx, generation, current) = (self.tx.clone(), p.generation(), self.project_generation.clone());
                        self.jobs.submit(Priority::Background, move || {
                            let paths = checks.into_iter().filter_map(|(path, stamp)| (Stamp::of(&path) != Some(stamp)).then_some(path)).collect::<std::collections::BTreeSet<_>>();
                            if !paths.is_empty() && current.load(Ordering::Relaxed) == generation {
                                let _ = tx.send_blocking(Completion::Changed(Change { paths, structure: true, ..Change::default() }));
                            }
                        });
                    }
                    for path in &change.paths {
                        if let Some(rel) = p.relative(path) {
                            if rel.is_empty() || p.has_dir(&rel) || path.is_dir() {
                                coarse.paths.insert(path.clone());
                                continue;
                            }
                            // Exact reports are sent now, including precise paths accompanying an overflow.
                            self.overflow_fingerprints.remove(&rel);
                            self.state.index.invalidate(&rel, path.exists());
                        }
                        if !path.is_dir() { files.push((path.clone(), path.exists())); }
                    }
                    if coarse.overflow || !coarse.paths.is_empty() {
                        if !coarse.overflow && !self.overflow_fingerprints.is_empty() {
                            self.overflow_fingerprints.retain(|rel, _| !coarse.touches(&p.root().join(rel.as_ref())));
                        }
                        self.state.index.invalidate_changed(p.root(), &coarse);
                        self.rescan_changes.overflow |= coarse.overflow;
                        self.rescan_changes.paths.extend(coarse.paths.iter().cloned());
                        change.structure = true;
                    }
                    self.pump_index();
                } else {
                    files.extend(change.paths.iter().filter(|p| !p.is_dir()).map(|p| (p.clone(), p.exists())));
                }
                if let Some(query) = self.state.results.as_ref().filter(|r| r.kind == ResultsKind::Declarations).map(|r| r.query.clone()) {
                    self.find_declarations(query);
                }
                // Deletions may leave no indexing job to refresh an open symbol search. Its shown rows stay until the
                // refresh replaces them; a registration-only burst changed nothing to refresh.
                if (change.overflow || !change.paths.is_empty())
                    && let Some(n) = &mut self.state.navigation
                    && matches!(n.scope, crate::navigation::Scope::All | crate::navigation::Scope::Symbols)
                { self.rank_navigation(); }
                // Servers that rely on the client hear of changed files they do not hold open (a rename's ends are
                // among the paths).
                for (path, exists) in &files { if !exists { self.state.syntax_locations.remove(path); } }
                self.state.semantics.files_changed(&files);
                // A workspace manifest changed: language-server roots are resolved again.
                if change.overflow || change.paths.iter().any(|p| p.file_name().is_some_and(|n| n == "Cargo.toml" || n == "rust-project.json")) {
                    self.state.semantics.manifests_changed();
                    self.synced = 0;
                }
                // Results in files that changed (including ones still to arrive) are marked stale; they are checked
                // again before opening. Only the changed paths are visited.
                if let Some(r) = &mut self.state.results {
                    for path in &change.paths {
                        let key: Option<Arc<str>> = match &r.root {
                            Some((root, _)) => path.strip_prefix(root).ok().map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/").into()),
                            None => Some(path.to_string_lossy().into()),
                        };
                        r.stale.extend(key);
                    }
                    if change.overflow {
                        r.stale.extend(r.hits.iter().map(|h| h.path.clone()));
                    } else if !coarse.paths.is_empty() {
                        r.stale.extend(r.hits.iter().filter(|h| r.root.as_ref().is_some_and(|(root, _)| coarse.touches(&root.join(h.path.as_ref())))).map(|h| h.path.clone()));
                    }
                }
                self.changed(change)
            }
            Completion::Refreshed { tab, token, baseline, result } => self.refreshed(tab, token, baseline, result),
            Completion::Watch { key, folders } => {
                if self.watching.as_ref() == Some(&key) {
                    self.inventory_folders = Some((key.0.clone(), folders.clone()));
                    let mut wanted = (*folders).clone();
                    wanted.extend(key.1.iter().cloned());
                    self.watch(key, wanted);
                }
                Effect::default()
            }
            Completion::Semantic(event) => {
                self.sampling &= !matches!(event, semantics::Event::Memory(_));
                let mut outcome = self.state.semantics.event(event, &self.tx);
                for d in std::mem::take(&mut outcome.decorations) {
                    self.decode(d);
                }
                // Held back in the open folder, on its own answer: the dialog asks once.
                for (real, runs) in self.state.semantics.take_trust_wanted() { self.want_trust(&real, runs); }
                let mut effect = Effect { repaint: outcome.repaint || !self.state.semantics.notices.is_empty(), copy: None, ..Effect::default() };
                self.state.messages.append(&mut self.state.semantics.notices);
                for row in std::mem::take(&mut self.state.semantics.logged) { self.state.messages.record(&row); }
                if outcome.ready {
                    // Documents open in the server before a waiting request is sent about them.
                    self.synced = 0;
                    self.sync_semantics();
                    let waited = self.state.semantics.waiting().is_some();
                    let label = self.state.asking.as_ref().map_or("Definition", |a| a.ask.label());
                    match self.state.active.and_then(|tab| self.admitted_document(tab, Priority::Visible)).and_then(|doc| Some((self.state.semantics.take_waiting(&doc)?, doc))) {
                        Some(((request, offset, question), doc)) => {
                            if let Err(why) = self.state.semantics.ask(&doc, offset, request, question) {
                                self.state.asking = None;
                                self.state.messages.push(format!("{label}: {why}"));
                            }
                        }
                        // Asked about another file or version: the question no longer applies.
                        None if waited && self.state.asking.is_some() => {
                            self.state.asking = None;
                            self.state.messages.push(format!("{label}: the file changed while the language server started; ask again"));
                        }
                        None => {}
                    }
                }
                if self.state.asking.is_some() && !outcome.replies.iter().any(|r| r.lane == semantics::Lane::Foreground) {
                    // A request whose server failed to start (or whose file has no workspace): say why instead of
                    // waiting forever. Go to Super reads the symbol index and waits on no server.
                    if let Some(why) = self.state.provider().and_then(|v| match v.status {
                        semantics::Status::Missing(w) | semantics::Status::Failed(w) => Some(w),
                        semantics::Status::Restricted(_) => Some(semantics::provider::RESTRICTED.to_owned()),
                        _ => None,
                    }) && self.state.asking.as_ref().is_some_and(|a| a.ask != Ask::Symbols && !a.indexed())
                    {
                        let label = self.state.asking.as_ref().map_or("Definition", |a| a.ask.label());
                        self.state.asking = None;
                        self.state.semantics.cancel();
                        self.state.messages.push(format!("{label}: {why}"));
                        effect.repaint = true;
                    }
                }
                for reply in outcome.replies {
                    effect.repaint |= self.semantic_reply(reply).repaint;
                }
                effect
            }
            Completion::CompletionDocumentationReady { list, at, preview } => self.completion_documentation_ready(list, at, preview),
            Completion::DocumentationReady { session, request, preview } => {
                let Some(DocumentationRequest { tab, source, at, trigger, title, .. }) = self.pending_doc.take_if(|p| p.request == request) else { return Effect::default() };
                self.doc_latest.store(0, Ordering::Release);
                if session.is_some_and(|s| !self.state.semantics.can_ask(s)) || !self.state.view(tab).is_some_and(|v| source.matches(v.snapshot())) { return Effect::default(); }
                let version = source.key.version;
                match preview {
                    Ok(preview) => self.state.documentation = Some(Documentation { source, session, title, tab, version, at, trigger, preview: Arc::new(preview), debug: false }),
                    Err(why) if trigger == DocTrigger::Caret => self.state.messages.push(format!("{title}: cannot be shown: {why}")),
                    Err(_) => {}
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::HierarchyLevel { request, level, limited, indexing, error } => {
                let stale = level.iter().any(|(call, target)| !Self::hierarchy_item_current(&self.state, call)
                    || !self.semantic_target_current(target) || !self.result_target_compatible(target));
                let Some(h) = self.state.results.as_mut().and_then(|r| r.hierarchy.as_mut()) else { return Effect::default() };
                let Some(node) = h.loading(request) else { return Effect::default() };
                if let Some(error) = error.or_else(|| stale.then(|| "Hierarchy target source changed; ask for its hierarchy again".into())) {
                    h.failed(node, request, error);
                    if let Some(results) = &mut self.state.results { results.rebuild_hierarchy(); }
                    return Effect { repaint: true, copy: None, ..Effect::default() };
                }
                if limited {
                    self.state.messages.push(format!("Type hierarchy: only the first {} usages of {} were read; this level may be incomplete", semantics::TYPE_LEVEL_LIMIT, h.nodes[node].call.name));
                }
                // A level built from usages read at most 200 of them; a server's own answer is shown as it came.
                let limit = if h.source == hierarchy::Source::Syntax { semantics::TYPE_LEVEL_LIMIT } else { semantics::USAGE_LIMIT };
                let (sites, found): (Vec<_>, Vec<_>) = level.into_iter().map(|(call, t)| ((call, t.hit.clone()), t)).unzip();
                h.loaded(node, request, sites, limit);
                if let Some(r) = self.state.results.as_mut() {
                    r.provider_indexing |= indexing;
                    r.rebuild_hierarchy();
                }
                self.keep_previews(found);
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::HierarchyRootKind { id, kind } => {
                let Some(r) = self.state.results.as_mut().filter(|r| r.id == id) else { return Effect::default() };
                let Some(h) = r.hierarchy.as_mut() else { return Effect::default() };
                h.nodes[0].call.decl = Some(kind);
                // The root's row shows its kind once rebuilt.
                r.rebuild_hierarchy();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Completion::Targets { request, session, provider, origin, indexing, targets } => {
                let index = self.state.asking.as_ref().is_some_and(|a| a.request == request && a.indexed());
                if !index && !self.state.semantics.can_ask(session) {
                    return self.answered(request); // its server was stopped or replaced meanwhile: one answer fewer
                }
                self.targets_found(request, session, provider, origin, indexing, targets)
            }
            Completion::Retrieved { request, target, doc } => {
                if self.state.asking.as_ref().is_some_and(|a| a.request == request && !self.asking_current(a)) { self.state.asking = None; return Effect { repaint: true, copy: None, ..Effect::default() }; }
                let Some(asked) = self.state.asking.take_if(|a| a.request == request) else { return Effect::default() };
                if !self.state.semantics.has_session(target.source.session) {
                    self.state.messages.push(format!("{}: the {} session that named it has ended; ask again", asked.ask.label(), target.source.provider));
                    return Effect { repaint: true, copy: None, ..Effect::default() };
                }
                if asked.ask == Ask::Peek {
                    self.state.messages.push("Peek: retrieved source opens in a tab; use Go to Definition".into());
                }
                // At the named range, as for any definition: a committed navigation, recorded.
                let encoding = self.state.semantics.encoding(target.source.session);
                let start = semantics::lsp::offset(&doc, &target.range["start"], encoding).unwrap_or(0);
                let end = semantics::lsp::offset(&doc, &target.range["end"], encoding).unwrap_or(start).max(start);
                let line = doc.line_of(start);
                let bounds = doc.line_range(line);
                let at = Location {
                    source: PathBuf::from(&*target.source.uri),
                    version: doc.version(),
                    range: start..end.min(bounds.end),
                    selected: true,
                    top_line: line.saturating_sub(3),
                    anchor: doc.line(line).chars().take(crate::tabs::ANCHOR_CHARS).collect::<String>().into(),
                    line,
                    offset: start - bounds.start,
                };
                self.state.libraries.add_virtual(target.source.clone(), self.state.settings.folders_first);
                self.state.tree_revision += 1;
                // A kept tab: its content cannot be read again once replaced. A debugged program goes through many.
                let effect = self.navigate_to(PathBuf::from(&*target.source.uri), asked.ask != Ask::Frame, Some(at), true, Some((RetrievedContent::Loaded(doc), target.source)));
                Effect { repaint: true, ..effect }
            }
            Completion::Moved { tab, token, to, stamp, canonical } => {
                if !self.state.tabs.iter().any(|t| t.id == tab && t.refresh == token) { return Effect::default(); }
                self.follow_move(tab, to, stamp, canonical);
                self.rewatch();
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
        }
    }

    /// A tab's file is now at `to`, the same file: its buffer, aliases, cached text, recovery record and places
    /// follow it. Its confirmed save target is left as it was; the caller decides whether it is still that file.
    fn follow_move(&mut self, tab: TabId, to: PathBuf, stamp: Option<Stamp>, canonical: Option<PathBuf>) {
        let Some(t) = self.tab_mut(tab) else { return };
        t.moving = false;
        t.vanished = None;
        let from = std::mem::replace(&mut t.source, to.clone());
        t.display = to.clone();
        t.canonical = canonical.clone();
        if t.loaded { t.stamp = stamp; }
        t.unavailable = None;
        let buffer = t.buffer;
        let identity = t.canonical.clone().unwrap_or_else(|| t.source.clone());
        let recovered_as = buffer.and_then(|buffer| self.recovery_key(buffer));
        self.cache.rename(&from, &to);
        if let Some(id) = buffer {
            self.state.sources.aliases.retain(|_, buffer| *buffer != id);
            self.state.sources.aliases.insert(identity, id);
            if let Some(entry) = self.state.sources.buffers.get_mut(&id) {
                if let Some(snapshot) = &entry.snapshot {
                    let was_saved = entry.saved.as_ref().is_some_and(|saved| saved.matches(snapshot));
                    let metadata = Arc::new(snapshot.source_meta().renamed(to.clone()).with_canonical(canonical.clone()));
                    entry.snapshot = Some(Arc::new(snapshot.with_source_meta(metadata)));
                    if was_saved { entry.saved = entry.snapshot.as_ref().map(|s| SemanticSource::new(s)); }
                }
                entry.document = Default::default();
                entry.stamp = stamp;
            }
            if let Some(snapshot) = self.state.sources.buffers[&id].snapshot.clone()
                && self.cache.contains(&to) && let Some(stamp) = self.cache.stamp(&to) { self.cache.put(stamp, snapshot); }
        }
        for t in self.state.tabs.iter_mut().filter(|t| t.buffer == buffer && t.loaded) { t.new_content(); }
        if self.is_shown(tab) { self.decorate(tab); }
        self.release_current();
        // A draft kept for the old path follows the file to its new one.
        if let Some(key) = recovered_as { self.recovery.discard(key); }
        if let Some(buffer) = buffer { self.recovery_changed(buffer); }
        // Its bookmarks and recent places follow it.
        if Arc::make_mut(&mut self.state.places).rename(&from, &to) {
            self.places_changed();
        }
    }

    /// Located targets. A definition: one opens in the main area (a committed navigation, from the snapshot just
    /// read); several, or a peek, list in the results panel with the first previewed. Usages list the same way;
    /// symbols add to the list each server's answer.
    fn targets_found(&mut self, request: u64, session: u64, provider: &'static str, origin: String, indexing: bool, mut targets: semantics::Targets) -> Effect {
        let Some(asked) = self.state.asking.as_ref().filter(|a| a.request == request) else {
            return Effect::default(); // cancelled, or replaced by a later request
        };
        if !self.asking_current(asked) {
            let label = asked.ask.label();
            self.state.asking = None;
            self.state.messages.push(format!("{label}: the file changed while its targets were resolved; ask again"));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        targets.found.retain(|target| {
            let current = self.semantic_target_current(target) && (asked.ask != Ask::Symbols || self.result_target_compatible(target));
            if !current { targets.failed.push(format!("{}: target source changed; ask again", target.path.display())); }
            current
        });
        let (ask, at) = (asked.ask, asked.at.clone());
        let label = ask.label();
        // Virtual definition targets only: the first one's text, through the provider's documented method.
        if matches!(ask, Ask::Definition | Ask::Peek) && targets.found.is_empty() && targets.unavailable.first().is_some_and(|v| v.source.retrievable()) {
            if targets.unavailable.len() > 1 {
                self.state.messages.push(format!("{label}: {} targets, all in sources only {provider} can show; showing the first", targets.unavailable.len()));
            }
            let target = targets.unavailable[0].clone();
            match self.state.semantics.retrieve(&target.source, request) {
                Ok(()) => {
                    if let Some(a) = self.state.asking.as_mut() {
                        a.retrieving = Some(target);
                    }
                }
                Err(why) => {
                    self.state.asking = None;
                    self.state.messages.push(format!("{label}: source unavailable: {why}"));
                }
            }
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        let retrievable = targets.unavailable.iter().filter(|v| v.source.retrievable()).count();
        if retrievable > 0 {
            self.state.messages.push(format!("{label}: {retrievable} more target(s) are in sources only {provider} can show; not listed"));
        }
        for v in targets.unavailable.iter().filter(|v| !v.source.retrievable()) {
            self.state.messages.push(format!("{label}: source unavailable: {}", v.source.unavailable()));
        }
        if !targets.failed.is_empty() {
            let shown: Vec<&String> = targets.failed.iter().take(3).collect();
            self.state.messages.push(format!("{label}: {} target(s) could not be read: {}", targets.failed.len(), shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("; ")));
        }
        // Usages a provider cannot see in this project (Kotlin callers of Java through JDT LS), said with them.
        if ask == Ask::Usages
            && let Some(p) = semantics::provider::PROVIDERS.iter().find(|p| p.name == provider)
            && let Some((_, note)) = p.blind_to.iter().find(|(ext, _)| self.state.project.as_ref().is_some_and(|pr| pr.has_extension(ext)))
        {
            self.state.messages.push(format!("{label}: {note}"));
        }
        let mut found = targets.found;
        if ask == Ask::Symbols {
            // Each server's answer joins the list; the request ends with the last.
            let first = self.state.results.as_ref().is_some_and(|r| r.kind == ResultsKind::Symbols && r.hits.is_empty());
            if let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Symbols) {
                let room = semantics::USAGE_LIMIT.saturating_sub(r.hits.len());
                r.limited |= targets.limited || found.len() > room;
                // Each keeps the server it came from; servers of overlapping workspaces may name the same place.
                let origin: Arc<str> = origin.into();
                let new: Vec<search::Hit> = found
                    .iter()
                    .filter(|t| !r.hits.iter().any(|h| h.path == t.hit.path && h.line == t.hit.line && h.range == t.hit.range))
                    .take(room)
                    .map(|t| search::Hit { origin: Some(origin.clone()), ..t.hit.clone() })
                    .collect();
                r.hits.extend(new);
                r.rebuild_rows();
                r.files = r.hits.len();
                r.provider_indexing |= indexing;
            }
            self.keep_previews(found);
            let effect = self.answered(request);
            return if first && self.state.results.as_ref().is_some_and(|r| !r.hits.is_empty()) { self.select_result(0) } else { effect };
        }
        let source = asked.source.clone();
        let root = self.state.asking.take().and_then(|a| a.root);
        if let (Ask::CallHierarchy(direction) | Ask::TypeHierarchy(direction), Some(root), Some(t)) = (ask, root, found.first()) {
            let site = t.hit.clone();
            self.search_seq += 1;
            let id = self.search_seq;
            self.search_latest.store(id, Ordering::Relaxed);
            let mut results = self.new_results(id, ResultsKind::Hierarchy, String::new(), Scope::Project, None, 0, false);
            results.provider = Some(origin);
            results.provider_indexing = indexing;
            results.asked = at.map(|(path, offset, _)| (path, offset));
            results.hierarchy = Some(Hierarchy::new(root, site, direction, session, hierarchy::Source::Server));
            self.hierarchy_source = source.map(|source| (id, source));
            results.done = true;
            results.rebuild_hierarchy();
            self.replace_results(results);
            self.keep_previews(found);
            self.select_result(0);
            return self.unfold_call(0);
        }
        if found.is_empty() {
            if targets.unavailable.is_empty() && targets.failed.is_empty() {
                let note = if indexing { " (it may still be loading or indexing its workspace; try again shortly)" } else { "" };
                let what = match ask {
                    Ask::Usages => "no usages",
                    Ask::FileSymbols => "no symbols in this file",
                    Ask::Implementation => "no implementations",
                    Ask::Super => "no super",
                    Ask::Subclasses => "no subclass",
                    Ask::Overrides => "no overriding method",
                    Ask::TypeDefinition => "no type definition here",
                    _ => "no definition here",
                };
                // Its known limits are in Server Details (F2), not repeated in every such notice. A file outside the build
                // is the reason itself: the server checks only its syntax.
                let note = match self.maven_suggestion() {
                    Some((profile, _)) => format!(" (this file is outside the build; the Maven profile {profile} adds it: F2)"),
                    None if self.state.outside_build().is_some() => " (this file is outside the build: only its syntax is checked)".into(),
                    None => note.to_owned(),
                };
                self.state.messages.push(format!("{label}: {provider} found {what}{note}"));
            }
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        if found.len() == 1 && matches!(ask, Ask::Definition | Ask::Implementation | Ask::TypeDefinition | Ask::Super | Ask::Subclasses | Ask::Overrides) {
            let Some(t) = found.pop() else { return Effect::default() };
            let effect = self.open_at(t.path, &t.hit, t.stamp, t.doc);
            if indexing {
                // An early answer can stop short (at an import) while the server is still loading its project.
                self.state.messages.push(format!("{label}: {provider} may still be loading its workspace; if this is not the declaration, ask again shortly"));
            }
            return effect;
        }
        self.search_seq += 1;
        let id = self.search_seq;
        self.search_latest.store(id, Ordering::Relaxed);
        let scope = match (&at, ask) {
            (Some((path, _, _)), Ask::FileSymbols) => Scope::File(path.clone()),
            _ => Scope::Project,
        };
        // Places of one symbol list by file, then by place in it; the panel names the symbol the server matched.
        let mut name = String::new();
        if matches!(ask, Ask::Usages | Ask::Definition | Ask::Peek | Ask::Implementation | Ask::TypeDefinition | Ask::Super | Ask::Subclasses | Ask::Overrides) {
            let folders_first = self.state.folders_first();
            // Supers keep the index's order: the superclass, then mixins, as written.
            if ask != Ask::Super { found.sort_by(|a, b| search::tree_order(&a.hit.path, &b.hit.path, folders_first).then((a.hit.line, a.hit.range.start).cmp(&(b.hit.line, b.hit.range.start)))); }
            // The word asked about, else (its tab since closed) the name a usage matched.
            name = at.as_ref()
                .and_then(|(path, offset, _)| self.state.tabs.iter().find(|t| &t.source == path).and_then(|t| self.state.source(t.id)).and_then(|snapshot| snapshot.copy_range(snapshot.word_at(*offset))))
                .filter(|word| word.chars().any(|c| c.is_alphanumeric() || c == '_'))
                .or_else(|| (ask == Ask::Usages).then(|| found.first().and_then(|t| t.hit.text.get(t.hit.range.clone())).map(str::to_owned)).flatten())
                .unwrap_or_default();
        }
        let mut results = self.new_results(id, ask.results(), name, scope, None, found.len(), false);
        results.provider = Some(origin);
        results.provider_indexing = indexing;
        results.asked = at.map(|(path, offset, _)| (path, offset));
        results.hits = found.iter().map(|t| t.hit.clone()).collect();
        results.rebuild_rows();
        results.done = true;
        results.limited = targets.limited;
        self.replace_results(results);
        self.keep_previews(found);
        self.select_result(0)
    }

    /// Unfold call-hierarchy node `node`, asking for its level the first time (or again after a failure); fold it
    /// when it is unfolded. One level loads at a time: one still loading is given up (unfolding it asks again).
    fn unfold_call(&mut self, node: usize) -> Effect {
        let item_current = self.state.results.as_ref().and_then(|r| r.hierarchy.as_ref()).and_then(|h| Some((h, h.nodes.get(node)?)))
            // A lineage is read from the files as they are when it is asked for.
            .is_some_and(|(h, n)| h.source == hierarchy::Source::Project || Self::hierarchy_item_current(&self.state, &n.call));
        let Some(r) = self.state.results.as_mut() else { return Effect::default() };
        let Some(h) = r.hierarchy.as_mut() else { return Effect::default() };
        let Some(n) = h.nodes.get_mut(node).filter(|n| !n.recursive) else { return Effect::default() };
        let gone = h.source != hierarchy::Source::Project && !self.state.semantics.can_ask(h.session);
        match n.state {
            hierarchy::Children::Loading(_) if !gone => return Effect::default(),
            hierarchy::Children::Loaded { .. } => {
                n.open = !n.open;
                r.rebuild_hierarchy();
                return Effect { repaint: true, copy: None, ..Effect::default() };
            }
            _ => {}
        }
        if !item_current {
            n.state = hierarchy::Children::Failed("Hierarchy target source changed; ask for its hierarchy again".into());
            r.rebuild_hierarchy();
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        for other in &mut h.nodes {
            if matches!(other.state, hierarchy::Children::Loading(_)) {
                other.state = hierarchy::Children::NotAsked;
                other.open = false;
            }
        }
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.hierarchy_latest.store(request, Ordering::Relaxed);
        // Ruby providers answer no subtypes (Ruby LSP's are always empty): that level comes from the symbol index.
        if h.direction == Direction::Subtypes && h.source == hierarchy::Source::Server
            && h.nodes[node].call.item["uri"].as_str().and_then(semantics::lsp::uri_path).is_some_and(|p| highlight::detect(&p, "") == Some(highlight::Language::Ruby))
        {
            h.nodes[node].state = hierarchy::Children::Loading(request);
            r.rebuild_hierarchy();
            return self.subtypes_from_index(node, request);
        }
        if h.source == hierarchy::Source::Project {
            let (item, direction) = (h.nodes[node].call.item.clone(), h.direction);
            h.nodes[node].state = hierarchy::Children::Loading(request);
            r.rebuild_hierarchy();
            self.dbt_level(item, direction, request);
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        let question = match (h.direction, h.source) {
            (Direction::Callers, _) => semantics::Question::IncomingCalls,
            (Direction::Callees, _) => semantics::Question::OutgoingCalls,
            (_, hierarchy::Source::Syntax) => semantics::Question::TypeUsages,
            (Direction::Supertypes, hierarchy::Source::Server) => semantics::Question::Supertypes,
            (Direction::Subtypes, hierarchy::Source::Server) => semantics::Question::Subtypes,
            // Read from files, above.
            (Direction::Upstream | Direction::Downstream, _) | (_, hierarchy::Source::Project) => return Effect::default(),
        };
        let item = h.nodes[node].call.item.clone();
        let asked = match h.source {
            // A syntax node is asked about where its name is: a file the server need not have open.
            hierarchy::Source::Syntax => self.state.semantics.ask_at(h.session, item["uri"].as_str().unwrap_or_default(), item["selectionRange"]["start"].clone(), request, question),
            hierarchy::Source::Server | hierarchy::Source::Project => self.state.semantics.ask_item(h.session, item, request, question),
        };
        h.nodes[node].state = match asked {
            Ok(()) => hierarchy::Children::Loading(request),
            Err(why) => hierarchy::Children::Failed(why),
        };
        r.rebuild_hierarchy();
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Go to Super at the caret: on a method, the methods it overrides (in the nearest supertypes defining it); on a type,
    /// its supertypes. From the symbol index: one target opens, several list. A type whose supertypes the index does
    /// not hold (a gem's superclass) asks the server's type hierarchy for them, where it has one.
    fn go_to_super(&mut self) -> Effect {
        let (Some(tab), Some(at)) = (self.state.active, self.state.selection()) else { return Effect::default() };
        self.related_at(tab, at.range().start, Ask::Super)
    }

    /// [`Ask::Super`] of the type or method around `offset` in `tab`; any other ask lists what is below it: its
    /// [`Ask::Subclasses`] or, on a method, its [`Ask::Overrides`].
    fn related_at(&mut self, tab: TabId, offset: usize, ask: Ask) -> Effect {
        let label = ask.label();
        let say = |s: &mut Self, why: String| { s.state.messages.push(format!("{label}: {why}")); Effect { repaint: true, copy: None, ..Effect::default() } };
        let Some(snapshot) = self.state.view(tab).map(|v| v.snapshot().clone()) else { return Effect::default() };
        let root = self.state.project.as_ref().map(|p| p.root().to_owned());
        let rel = root.as_ref().and_then(|root| Some(Arc::<str>::from(snapshot.source().strip_prefix(root).ok()?.to_str()?)));
        let (Some(root), Some(rel)) = (root, rel) else { return say(self, "only the open folder's files are in its symbol index".into()) };
        let Some(item) = self.state.index.enclosing(&rel, snapshot.line_of(offset) as u32) else {
            let pending = self.state.index.coverage().pending;
            return say(self, if pending > 0 { format!("the symbol index has not read this file yet ({pending} files to go); try again shortly") } else { "place the caret in a type or method".into() });
        };
        // An impl is named by its type, not by its text; anything else is where the index read it, or the file changed.
        let name = item.decl.name_range.start as usize..item.decl.name_range.end as usize;
        if item.decl.kind != highlight::DeclKind::Impl && snapshot.copy_range(name.clone()).as_deref() != Some(&*item.decl.name) {
            return say(self, "the symbol index holds another version of this file; save it or wait for indexing".into());
        }
        let method = matches!(item.decl.kind, highlight::DeclKind::Method | highlight::DeclKind::Function);
        let ask = match (ask, method) { (Ask::Super, _) => Ask::Super, (_, true) => Ask::Overrides, (_, false) => Ask::Subclasses };
        let label = ask.label();
        let say = |s: &mut Self, why: String| { s.state.messages.push(format!("{label}: {why}")); Effect { repaint: true, copy: None, ..Effect::default() } };
        let found = match (ask, method) {
            (Ask::Super, true) => self.state.index.super_methods(&rel, &item),
            (Ask::Super, false) => self.state.index.supertypes(&rel, &item),
            (_, true) => self.state.index.overriding_methods(&rel, &item),
            (_, false) if item.decl.kind == highlight::DeclKind::Impl => Vec::new(),
            (_, false) => self.state.index.descendants(&rel, &item),
        };
        if found.is_empty() && ask != Ask::Super {
            return say(self, if method { format!("`{}` is not overridden in this folder", item.decl.name) } else { format!("`{}` has no subtypes in this folder", item.decl.name) });
        }
        if found.is_empty() {
            let named = item.decl.supers().iter().map(|s| &*s.name).collect::<Vec<_>>().join(", ");
            let server = self.state.active == Some(tab) && self.state.provider().is_some_and(|v| v.offers(semantics::Question::PrepareTypeHierarchy));
            if !method && !named.is_empty() && server { return self.ask_at(tab, name.start, Ask::TypeHierarchy(Direction::Supertypes)); }
            return say(self, match (method, named.is_empty()) {
                (true, _) => format!("`{}` overrides no method in this folder (code outside it, such as a gem, is not indexed)", item.decl.name),
                (false, true) => format!("`{}` has no supertype", item.decl.name),
                (false, false) => format!("`{}`'s supertypes ({named}) are not in the symbol index", item.decl.name),
            });
        }
        self.forget_semantic_messages();
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        let project = self.state.project.as_ref().map_or(0, |p| p.generation());
        // Asked at the declaration's name: the list is named after it, and Rerun asks there again.
        self.state.asking = Some(Asking { request, ask, at: Some((snapshot.source().to_owned(), name.start, snapshot.key().version)), source: Some(SemanticSource::new(&snapshot)),
            project, remaining: 1, since: self.state.semantics.now(), retrieving: None, root: None, local: false });
        let locations: Vec<serde_json::Value> = found.iter().map(|(path, i)| {
            let column = i.decl.name_range.start - i.line_start;
            let width = if i.decl.kind == highlight::DeclKind::Impl { 0 } else { i.decl.name_range.len() as u32 };
            serde_json::json!({ "uri": semantics::lsp::file_uri(&root.join(path.as_ref())), "range": { "start": { "line": i.line, "character": column }, "end": { "line": i.line, "character": column + width } } })
        }).collect();
        // The name each target must still have where the index read it (an impl is named by its type, not its text).
        let names: std::collections::HashMap<(PathBuf, usize), Box<str>> = found.iter().filter(|(_, i)| i.decl.kind != highlight::DeclKind::Impl)
            .map(|(path, i)| ((root.join(path.as_ref()), i.line as usize), i.decl.name.clone())).collect();
        let fence = crate::analysis::ResultFence { slot: crate::analysis::ResultSlot::Index, project, request, stage: crate::analysis::ResultStage::Targets, result_set: None, node: None, source: None };
        let versions = self.versions.clone();
        // A target file open in a tab is read as the tab holds it (the text its target is checked against), else from disk.
        let shown: Vec<Arc<crate::text::TextSnapshot>> = found.iter().filter_map(|(path, _)| Self::target_source(&self.state, &root.join(path.as_ref())).cloned()).collect();
        if self.analysis.request_result(fence.clone(), Priority::Visible, || move |lease| {
            let open: std::collections::HashMap<PathBuf, Arc<Document>> = shown.iter()
                .filter_map(|snapshot| Some((snapshot.source().to_owned(), Arc::new(snapshot.materialize_while(|| lease.wanted())?)))).collect();
            let read = |path: &Path| {
                if !lease.wanted() { return Err("request was cancelled".into()); }
                match read(path) {
                    Ok((stamp, bytes)) => Ok((stamp, Arc::new(decode_read(path.to_owned(), versions.fetch_add(1, Ordering::Relaxed) + 1, &bytes)))),
                    Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                    Err(ReadError::Failed(e)) => Err(e),
                }
            };
            // Index columns are bytes.
            let mut targets = semantics::targets_while(&serde_json::Value::Array(locations), semantics::USAGE_LIMIT, semantics::lsp::Encoding::Utf8, "the symbol index", 0, &open, &read, &|| lease.wanted());
            // Unsaved edits above a target move it from where the index read it on disk: refused, not shown at the wrong text.
            let failed = &mut targets.failed;
            targets.found.retain(|t| match names.get(&(t.path.clone(), t.hit.line)) {
                Some(name) if t.doc.text().get(t.at..t.at + name.len()) != Some(&**name) => {
                    failed.push(format!("{}: the symbol index has not read its unsaved changes; save it or ask again", t.path.display()));
                    false
                }
                _ => true,
            });
            semantics::capture_target_digests(targets.found.iter_mut());
            lease.send(Completion::Targets { request, session: 0, provider: "the symbol index", origin: "symbol index".into(), indexing: false, targets });
        }).is_err() { return self.result_failed(&fence, "analysis capacity is full".into()); }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Hierarchy node `node`'s subtypes from the symbol index, as level `request`: each subclass or includer at its name,
    /// read off the UI thread like a server's level.
    fn subtypes_from_index(&mut self, node: usize, request: u64) -> Effect {
        let Some(r) = self.state.results.as_mut() else { return Effect::default() };
        let result_set = r.id;
        let Some(h) = r.hierarchy.as_mut() else { return Effect::default() };
        let session = h.session;
        let item = &h.nodes[node].call.item;
        let root = self.state.project.as_ref().map(|p| p.root().to_owned());
        let rel = item["uri"].as_str().and_then(semantics::lsp::uri_path)
            .and_then(|path| Some(Arc::<str>::from(path.strip_prefix(root.as_ref()?).ok()?.to_str()?)));
        let line = item["selectionRange"]["start"]["line"].as_u64().and_then(|l| u32::try_from(l).ok());
        let target = rel.zip(line).and_then(|(rel, line)| Some((self.state.index.type_at(&rel, line, item["name"].as_str()?)?, rel)));
        let (Some(root), Some((target, rel))) = (root, target) else {
            let pending = self.state.index.coverage().pending;
            h.failed(node, request, if pending > 0 { format!("the symbol index has not read it yet ({pending} files to go); unfold it again shortly") } else { "it is not in the symbol index".into() });
            r.rebuild_hierarchy();
            return Effect { repaint: true, copy: None, ..Effect::default() };
        };
        let level: Vec<(Call, serde_json::Value)> = self.state.index.subtypes(&rel, &target).into_iter().map(|(path, i)| {
            let uri = semantics::lsp::file_uri(&root.join(path.as_ref()));
            let column = i.decl.name_range.start - i.line_start;
            let range = serde_json::json!({ "start": { "line": i.line, "character": column }, "end": { "line": i.line, "character": column + i.decl.name_range.len() as u32 } });
            let kind = match i.decl.kind { highlight::DeclKind::Module => 2, highlight::DeclKind::Interface => 11, _ => 5 };
            let at = serde_json::json!({ "uri": uri, "range": range });
            let item = serde_json::json!({ "uri": uri, "name": i.decl.name, "kind": kind, "range": range, "selectionRange": range });
            (Call { source: None, item, name: i.decl.name.to_string(), kind, decl: Some(i.decl.kind), calls: 1, at: at.clone() }, at)
        }).collect();
        let fence = crate::analysis::ResultFence { slot: crate::analysis::ResultSlot::Semantic { server: session, lane: semantics::Lane::Hierarchy },
            project: self.state.project.as_ref().map_or(0, |p| p.generation()), request, stage: crate::analysis::ResultStage::Hierarchy, result_set: Some(result_set), node: Some(node), source: None };
        let versions = self.versions.clone();
        let semantics = &self.state.semantics;
        if self.analysis.request_result(fence.clone(), Priority::Visible, || {
            let written = semantics.sent(session);
            let captured = written.iter().map(|(path, doc)| (path.clone(), semantics::SourceVersion::new(doc))).collect();
            let (open, _) = semantics::target_sources(written, &captured);
            move |lease| {
                let read = |path: &Path| {
                    if !lease.wanted() { return Err("request was cancelled".into()); }
                    match read(path) {
                        Ok((stamp, bytes)) => Ok((stamp, Arc::new(decode_read(path.to_owned(), versions.fetch_add(1, Ordering::Relaxed) + 1, &bytes)))),
                        Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                        Err(ReadError::Failed(e)) => Err(e),
                    }
                };
                // Each file is read once for the whole level (many subclasses can share one).
                let files = std::cell::RefCell::new(std::collections::HashMap::new());
                let read = |path: &Path| files.borrow_mut().entry(path.to_owned()).or_insert_with(|| read(path)).clone();
                let mut error = None;
                // Index columns are bytes.
                let level = level.into_iter().take_while(|_| lease.wanted()).filter_map(|(mut call, at)| {
                    let mut targets = semantics::targets_while(&serde_json::json!([at]), 1, semantics::lsp::Encoding::Utf8, "the symbol index", session, &open, &read, &|| lease.wanted());
                    if error.is_none() { error = targets.failed.into_iter().next(); }
                    let target = targets.found.pop()?;
                    call.source = target.stamp.is_none().then(|| semantics::SourceVersion::new(&target.doc));
                    Some((call, target))
                }).collect();
                let mut level = hierarchy::merge_targets(level);
                semantics::capture_target_digests(level.iter_mut().map(|(_, target)| target));
                lease.send(Completion::HierarchyLevel { request, level, limited: false, indexing: false, error });
            }
        }).is_err() { return self.result_failed(&fence, "semantic analysis capacity is full".into()); }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Show the hierarchy the other way from its root; without one of that kind (calls or types), ask at the caret.
    fn hierarchy_direction(&mut self, direction: Direction) -> Effect {
        let ask = if direction.is_type() { Ask::TypeHierarchy(direction) } else { Ask::CallHierarchy(direction) };
        let Some(h) = self.state.results.as_mut().and_then(|r| r.hierarchy.as_mut()).filter(|h| h.direction == direction || h.direction.other() == direction) else {
            return if direction.is_dbt() { self.dbt_command(DbtCommand::Here(DbtAct::Lineage(direction))) } else { self.ask(ask) };
        };
        let root = &h.nodes[0];
        *h = Hierarchy::new(root.call.clone(), root.site.clone(), direction, h.session, h.source);
        if let Some(r) = self.state.results.as_mut() {
            r.selected = Some(0);
            r.rebuild_hierarchy();
        }
        self.unfold_call(0)
    }

    /// A call-hierarchy level's answer: each function is located at its call site off the UI thread.
    fn hierarchy_reply(&mut self, reply: semantics::Reply) -> Effect {
        let Some(h) = self.state.results.as_mut().and_then(|r| r.hierarchy.as_mut()).filter(|h| h.session == reply.session) else { return Effect::default() };
        let Some(node) = h.loading(reply.request) else { return Effect::default() };
        let value = match reply.result {
            Ok(v) => v,
            Err(e) => {
                h.failed(node, reply.request, e);
                if let Some(r) = self.state.results.as_mut() {
                    r.rebuild_hierarchy();
                }
                return Effect { repaint: true, copy: None, ..Effect::default() };
            }
        };
        let parent = h.nodes[node].call.item["uri"].as_str().unwrap_or_default().to_owned();
        let (syntax, direction) = (h.source == hierarchy::Source::Syntax, h.direction);
        let result_set = self.state.results.as_ref().map(|r| r.id);
        let source = self.hierarchy_source.as_ref().filter(|(id, _)| Some(*id) == result_set).map(|(_, source)| source.clone());
        let fence = crate::analysis::ResultFence { slot: crate::analysis::ResultSlot::Semantic { server: reply.session, lane: reply.lane }, project: self.project_generation.load(Ordering::Acquire), request: reply.request, stage: if syntax { crate::analysis::ResultStage::SyntaxHierarchy } else { crate::analysis::ResultStage::Hierarchy }, result_set, node: Some(node), source };
        if !Self::result_current(&self.state, &fence, self.project_generation.load(Ordering::Acquire), self.open_seq, self.preview_latest.load(Ordering::Acquire)) { return self.result_failed(&fence, "source or semantic request context changed".into()); }
        let (versions, request, encoding, provider, session, indexing) = (self.versions.clone(), reply.request, reply.encoding, reply.provider, reply.session, reply.indexing);
        let latest = self.hierarchy_latest.clone();
        let semantics = &self.state.semantics;
        if self.analysis.request_result(fence.clone(), Priority::Visible, || {
            let sources = reply.sources;
            let (open, blocked) = semantics::target_sources(semantics.sent(session), &sources);
            move |lease| {
                let read = |path: &Path| {
                    if !lease.wanted() { return Err("request was cancelled".into()); }
                    if blocked.contains(path) { return Err("target source changed since the request; ask again".into()); }
                    match read(path) {
                        Ok((stamp, bytes)) => {
                            if !lease.wanted() { return Err("request was cancelled".into()); }
                            let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                            Ok((stamp, Arc::new(decode_read(path.to_owned(), version, &bytes))))
                        }
                        Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                        Err(ReadError::Failed(e)) => Err(e),
                    }
                };
                if syntax {
                    let usages = semantics::targets_while(&value, semantics::TYPE_LEVEL_LIMIT, encoding, provider, session, &open, &read, &|| lease.wanted());
                    if !lease.wanted() { return; }
                    let limited = usages.limited;
                    let error = usages.failed.first().cloned();
                    let current = lease.cancellation();
                    let mut level = hierarchy::merge_targets(syntax_level_while(usages.found, direction, encoding, move || current() && latest.load(Ordering::Acquire) == request));
                    semantics::capture_target_digests(level.iter_mut().map(|(_, target)| target));
                    lease.send(Completion::HierarchyLevel { request, level, limited, indexing, error });
                } else {
                    let types = direction.is_type();
                    let calls = if types { hierarchy::types(&value) } else { hierarchy::calls(&value, direction, &parent) };
                    // Each file is read once for all calls in this admitted result.
                    let files = std::cell::RefCell::new(std::collections::HashMap::new());
                    let read = |path: &Path| files.borrow_mut().entry(path.to_owned()).or_insert_with(|| read(path)).clone();
                    let mut error = None;
                    let level = calls.into_iter().take_while(|_| lease.wanted()).filter_map(|mut call| {
                        call.source = call.item["uri"].as_str().and_then(semantics::lsp::uri_path).and_then(|path| sources.get(&path)).cloned();
                        let mut targets = semantics::targets_while(&serde_json::json!([call.at.clone()]), 1, encoding, provider, session, &open, &read, &|| lease.wanted());
                        if error.is_none() { error = targets.failed.into_iter().next(); }
                        Some((call, targets.found.pop()?))
                    }).collect();
                    let mut level = if types { hierarchy::merge_targets(level) } else { level };
                    semantics::capture_target_digests(level.iter_mut().map(|(_, target)| target));
                    lease.send(Completion::HierarchyLevel { request, level, limited: false, indexing, error });
                }
            }
        }).is_err() { return self.result_failed(&fence, "semantic analysis capacity is full".into()); }
        Effect::default()
    }

    /// The snapshots just read serve the previews (within the cache's budget).
    fn keep_previews(&mut self, found: Vec<semantics::Target>) {
        for t in found {
            let source = Self::target_source(&self.state, &t.path).cloned();
            if let Some(results) = &mut self.state.results {
                if let Some(source) = source.filter(|_| t.stamp.is_none()) {
                    results.captured.entry(t.path.clone()).or_insert_with(|| search::CapturedSource::new(source));
                } else if let Some((stamp, digest)) = t.stamp.zip(t.decoded_digest) {
                    results.disk_sources.entry(t.hit.path.clone()).or_insert(search::DiskSource { stamp, digest });
                }
            }
            if let Some(stamp) = t.stamp {
                self.cache_document(stamp, t.doc);
            }
        }
    }

    /// Open `path` in the preview tab at `hit`, from `doc` (the snapshot it was checked against, read as `stamp`
    /// when it came from disk): a committed navigation.
    fn open_at(&mut self, path: PathBuf, hit: &search::Hit, stamp: Option<Stamp>, doc: Arc<Document>) -> Effect {
        let authoritative = self.state.sources.buffers.iter().filter(|(id, _)| !self.state.saved_buffer(**id)).find_map(|(buffer, entry)| {
            let snapshot = entry.snapshot.as_ref()?;
            let matches = snapshot.source() == path || self.state.sources.aliases.get(&path) == Some(buffer)
                || self.state.tabs.iter().any(|tab| tab.buffer == Some(*buffer) && (tab.source == path || tab.canonical.as_ref() == Some(&path)));
            matches.then(|| (snapshot.clone(), entry.stamp))
        });
        if Self::changed_result_source(&self.state, &path, &doc, None) {
            self.state.messages.push("This result's current source changed; rerun the search".into());
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        let dependency = semantics::provider::origin(&path, doc.language()) != semantics::provider::OUTSIDE;
        let outside = self.state.project.as_ref().map_or_else(|| self.state.provider().and_then(|p| p.root).is_some_and(|root| !path.starts_with(root)), |p| !path.starts_with(p.root()));
        if dependency || outside || self.state.libraries.contains(&path) {
            let requests = self.state.libraries.reveal(&path, self.state.settings.folders_first);
            self.read_libraries(requests);
            if self.state.libraries.contains(&path) { self.state.tree_revision += 1; }
        }
        let start = doc.line_range(hit.line).start;
        let mut at = Location {
            source: path.clone(),
            version: doc.version(),
            range: start + hit.range.start..start + hit.range.end,
            selected: true,
            top_line: hit.line.saturating_sub(3),
            anchor: doc.line(hit.line).chars().take(crate::tabs::ANCHOR_CHARS).collect::<String>().into(),
            line: hit.line,
            offset: hit.range.start,
        };
        if let Some((snapshot, _)) = &authoritative { at.version = snapshot.key().version; }
        let effect = self.navigate(path.clone(), false, Some(at), true);
        if let Some(id) = self.state.active().filter(|tab| (tab.source == path || tab.canonical.as_ref() == Some(&path)) && !tab.loaded).map(|tab| tab.id) {
            if self.pending.as_ref().is_some_and(|(tab, _)| *tab == id) {
                self.next_request();
                self.pending = None;
                self.state.loading = None;
            }
            // Activation already checked this payload. Cache refusal must not cause another read.
            match authoritative {
                Some((snapshot, stamp)) if self.state.sources.buffers.contains_key(&snapshot.key().buffer) => self.show_snapshot(id, snapshot, stamp, false),
                Some(_) | None => self.show(id, doc, stamp, false),
            }
        }
        Effect { repaint: true, ..effect }
    }

    /// Keep tree activation out of the dispatcher used by scrolling and startup.
    #[cold]
    fn activate_tree(&mut self, path: Arc<str>, retain: bool) -> Effect {
        if let Some(effect) = self.activate_archive_tree(&path, retain) { return effect; }
        let Some(row) = self.state.tree_rows().find(|r| r.path == path).cloned() else { return Effect::default() };
        if row.dir.is_some() {
            return if retain { Effect::default() } else { self.command(Command::ToggleDir(path.to_string())) };
        }
        if let Some(source) = self.state.libraries.virtual_source(&path).cloned() {
            if let Some((buffer, source)) = self.state.tabs.iter().find(|t| t.source == Path::new(path.as_ref()) && t.loaded)
                .and_then(|t| Some((t.buffer?, t.retrieved.clone()?))) {
                return self.navigate_to(PathBuf::from(path.as_ref()), true, None, true, Some((RetrievedContent::Buffer(buffer), source)));
            }
            self.state.semantics.cancel();
            self.semantic_seq += 1;
            let request = self.semantic_seq;
            let target = semantics::VirtualTarget { source, range: serde_json::Value::Null };
            match self.state.semantics.retrieve(&target.source, request) {
                Ok(()) => self.state.asking = Some(Asking { request, ask: Ask::Definition, at: None, source: None, project: self.project_generation.load(Ordering::Relaxed), remaining: 1, since: std::time::Instant::now(), retrieving: Some(target), root: None, local: false }),
                Err(why) => { self.state.asking = None; self.state.messages.push(format!("Library source unavailable: {why}")); }
            }
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        let file = if Path::new(path.as_ref()).is_absolute() || is_virtual(Path::new(path.as_ref())) {
            PathBuf::from(path.as_ref())
        } else if let Some(p) = &self.state.project { p.root().join(path.as_ref()) } else { return Effect::default() };
        self.open_file(file, retain)
    }

    /// Opens a file the user picked: a canvas's shows the canvas, and every other one, or a place in one, its text.
    fn open_file(&mut self, path: PathBuf, retain: bool) -> Effect {
        #[cfg(feature = "ai")]
        if let Some(effect) = self.open_canvas_file(&path) { return effect; }
        self.navigate(path, retain, None, true)
    }

    fn read_libraries(&self, requests: Vec<crate::libraries::Request>) {
        for request in requests {
            let (tx, latest) = (self.tx.clone(), self.project_generation.clone());
            let generation = latest.load(Ordering::Relaxed);
            self.jobs.submit(Priority::Background, move || {
                let current = || latest.load(Ordering::Relaxed) == generation;
                if !current() { return; }
                let read = request.read(current);
                if current() && read.current() { let _ = tx.send_blocking(Completion::LibraryRead { generation, read }); }
            });
        }
    }

    /// Start a search, replacing (and stopping) any earlier one.
    fn search(&mut self, text: String, scope: Scope, pattern: String) -> Effect {
        self.search_seq += 1;
        let id = self.search_seq;
        self.search_latest.store(id, Ordering::Relaxed);
        let latest = self.search_latest.clone();
        let options = self.find_options;
        let query = lenz_content::find::Query { text, options };
        let base = |s: &Self, scope, root, files, partial| Results { options, ..s.new_results(id, ResultsKind::Text, query.text.clone(), scope, root, files, partial) };
        match scope {
            Scope::Project => {
                let Some(p) = &self.state.project else { return Effect::default() };
                let paths = p.paths();
                let partial = !matches!(p.coverage(), project::Coverage::Complete(_));
                let root = p.root().to_owned();
                let generation = p.generation();
                let mut results = base(self, Scope::Project, Some((root, generation)), paths.len(), partial);
                results.pattern = pattern;
                self.start_project_search(results, paths);

            }
            Scope::File(source) => {
                // The document as the reader holds it (a tab's snapshot, even if its file is gone), else as on disk.
                let held = self.state.tabs.iter().find(|t| t.source == source).and_then(|t| self.state.source(t.id).cloned()).or_else(|| self.cache.peek(&source));
                let path: Arc<str> = source.to_string_lossy().into();
                let results = base(self, Scope::File(source.clone()), None, 1, false);
                self.replace_results(results);
                let fence = self.local_result_fence(crate::analysis::ResultSlot::Search, crate::analysis::ResultStage::Search, id, id, None, held.as_deref());
                if let Some(snapshot) = held {
                    if let Some(results) = self.state.results.as_mut() { results.captured.insert(source.clone(), search::CapturedSource::new(snapshot.clone())); }
                    let loaded = self.state.sources.buffers.get(&snapshot.key().buffer).map(|e| e.document.clone()).unwrap_or_default();
                    let project = fence.project;
                    if self.analysis.request_result_document(fence.clone(), Priority::Visible, || {
                        (crate::analysis::Input::new(snapshot, loaded, project, false), move |doc: Arc<Document>, lease: crate::analysis::Lease| {
                            if latest.load(Ordering::Relaxed) == id { lease.send(Completion::Found { id, found: search::search_text(&query, &path, doc.text()) }); }
                        })
                    }).is_err() { return self.result_failed(&fence, "Search analysis capacity is full".into()); }
                    return Effect { repaint: true, copy: None, ..Effect::default() };
                }
                if self.analysis.request_result(fence.clone(), Priority::Visible, || move |lease: crate::analysis::Lease| {
                    if latest.load(Ordering::Relaxed) != id {
                        return;
                    }
                    let found = match read(&source) {
                            Ok((_, bytes)) => search::search_text(&query, &path, &lenz_content::encoding::decode(&bytes, None).text),
                            Err(ReadError::Unstable) => search::Found { done: true, error: Some("the file is changing on disk".into()), ..Default::default() },
                            Err(ReadError::Failed(e)) => search::Found { done: true, error: Some(e), ..Default::default() },
                    };
                    lease.send(Completion::Found { id, found });
                }).is_err() { return self.result_failed(&fence, "Search analysis capacity is full".into()); }
            }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// The active document's declarations, as results: extracted off the UI thread from the shown snapshot.
    fn outline(&mut self) -> Effect {
        if self.disabled(CommandId::Outline).is_some() {
            return Effect::default();
        }
        let Some(doc) = self.state.current_source().cloned() else { return Effect::default() };
        let Some(lang) = doc.language() else { return Effect::default() };
        self.search_seq += 1;
        let id = self.search_seq;
        self.search_latest.store(id, Ordering::Relaxed);
        let results = self.new_results(id, ResultsKind::Outline, String::new(), Scope::File(doc.source().to_owned()), None, 1, false);
        self.replace_results(results);
        if let Some(results) = self.state.results.as_mut() { results.captured.insert(doc.source().to_path_buf(), search::CapturedSource::new(doc.clone())); }
        let latest = self.search_latest.clone();
        let loaded = self.state.sources.buffers[&doc.key().buffer].document.clone();
        let fence = self.local_result_fence(crate::analysis::ResultSlot::Search, crate::analysis::ResultStage::Outline, id, id, None, Some(&doc));
        let project = fence.project;
        if self.analysis.request_result_document(fence.clone(), Priority::Visible, || (crate::analysis::Input::new(doc, loaded, project, false), move |doc: Arc<Document>, lease: crate::analysis::Lease| {
            let cancelled = latest.clone();
            let found = match lenz_content::highlight::declarations_while(lang, doc.text().clone(), move || cancelled.load(Ordering::Relaxed) == id) {
                Some(found) => {
                    let path: Arc<str> = doc.source().to_string_lossy().into();
                    let hits = found
                        .items
                        .into_iter()
                        .map(|d| {
                            let line = doc.line_of(d.name_range.start as usize);
                            search::Hit::declaration(path.clone(), line, doc.line_range(line).start, &d)
                        })
                        .collect();
                    search::Found { hits, searched: 1, done: true, syntax_errors: found.syntax_errors, ..Default::default() }
                }
                None if latest.load(Ordering::Relaxed) != id => return,
                None => search::Found { done: true, error: Some("the outline could not be built".into()), ..Default::default() },
            };
            lease.send(Completion::Found { id, found });
        })).is_err() { return self.result_failed(&fence, "Outline analysis capacity is full".into()); }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Declarations across the project matching `query`, ranked off the UI thread over the index as it is now.
    fn find_declarations(&mut self, query: String) -> Effect {
        let Some(p) = &self.state.project else { return Effect::default() };
        let (root, generation) = (p.root().to_owned(), p.generation());
        self.search_seq += 1;
        let id = self.search_seq;
        self.search_latest.store(id, Ordering::Relaxed);
        let coverage = self.state.index.coverage();
        let scanning = !matches!(p.coverage(), project::Coverage::Complete(_));
        let mut results = self.new_results(id, ResultsKind::Declarations, query.clone(), Scope::Project, Some((root, generation)), coverage.indexed, scanning);
        results.coverage = Some(coverage);
        let paths = p.paths();
        self.start_project_search(results, paths);
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    #[allow(clippy::too_many_arguments)]
    fn new_results(&self, id: u64, kind: ResultsKind, query: String, scope: Scope, root: Option<(PathBuf, u64)>, files: usize, partial: bool) -> Results {
        Results {
            id,
            kind,
            provider: None,
            asked: None,
            provider_indexing: false,
            coverage: None,
            query,
            options: Default::default(),
            scope,
            root,
            shown_root: self.state.project.as_ref().map(|p| format!("{}/", p.root().to_string_lossy().trim_end_matches('/'))),
            hits: Vec::new(),
            searched: 0,
            failed: 0,
            error: None,
            syntax_errors: false,
            files,
            partial_inventory: partial,
            done: false,
            limited: false,
            selected: None,
            preview: None,
            stale: Default::default(),
            pattern: String::new(),
            collapsed: Default::default(),
            rows: Vec::new(),
            depths: Vec::new(),
            hidden: false,
            rows_built: None,
            stopped: false,
            row_dirs: Default::default(),
            hierarchy: None,
            call_nodes: Vec::new(),
            debug_rows: Vec::new(),
            debug_details: Vec::new(),
            spans: Default::default(),
            spans_asked: Default::default(),
            matched_files: 0,
            captured: Default::default(),
            query_paths: Default::default(),
            disk_sources: Default::default(),
        }
    }

    /// Select result `i` and show it in the panel: from a tab or the cache when they hold the file, else read off the
    /// UI thread. The main area does not move and no history step is recorded.
    fn select_result(&mut self, i: usize) -> Effect {
        let Some(r) = self.state.results.as_mut() else { return Effect::default() };
        let Some(path) = r.target(i) else { return Effect::default() };
        r.selected = Some(i);
        let id = r.id;
        let captured = r.captured.get(&path).and_then(|source| source.snapshot.clone());
        let disk_source = r.hits.get(i).and_then(|hit| r.disk_sources.get(&hit.path)).cloned();
        let stale = r.is_stale(i);
        let current = r.preview.as_ref().filter(|p| match &captured {
            Some(source) => p.doc.version() == source.key().version && Arc::ptr_eq(p.doc.source_meta(), source.source_meta()),
            None => !stale && p.doc.source() == path,
        }).map(|p| (p.doc.clone(), p.highlights.clone()));
        let held = captured.or_else(|| disk_source.is_none().then(|| self.state.tabs.iter().find(|t| t.source == path)
            .and_then(|t| self.state.source(t.id).cloned()).or_else(|| (!stale).then(|| self.cache.peek(&path)).flatten())).flatten());
        let shared = current;
        let preview = self.preview_latest.fetch_add(1, Ordering::Relaxed) + 1;
        let Some(r) = self.state.results.as_mut() else { return Effect::default() };
        match shared {
            Some((doc, highlights)) => {
                r.preview = Some(search::Preview { index: i, doc, highlights });
                self.highlight_preview();
            }
            None => {
                r.preview = None;
                self.highlight_preview();
                let fence = self.local_result_fence(crate::analysis::ResultSlot::Preview, crate::analysis::ResultStage::Preview, preview, id, Some(i), held.as_deref());
                if let Some(snapshot) = held {
                    let loaded = self.state.sources.buffers.get(&snapshot.key().buffer).map(|e| e.document.clone()).unwrap_or_default();
                    let project = fence.project;
                    let latest = self.preview_latest.clone();
                    if self.analysis.request_result_document(fence.clone(), Priority::Visible, || (crate::analysis::Input::new(snapshot, loaded, project, false), move |doc: Arc<Document>, lease: crate::analysis::Lease| {
                        if latest.load(Ordering::Relaxed) == preview { lease.send(Completion::CurrentPreview { id, index: i, doc }); }
                    })).is_err() { return self.result_failed(&fence, "Preview analysis capacity is full".into()); }
                    return Effect { repaint: true, copy: None, ..Effect::default() };
                }
                let (versions, latest) = (self.versions.clone(), self.preview_latest.clone());
                if self.analysis.request_result(fence.clone(), Priority::Visible, || move |lease: crate::analysis::Lease| {
                    if latest.load(Ordering::Relaxed) != preview {
                        return; // a later selection replaced this one before it started
                    }
                    let doc = match read(&path) {
                        Ok((stamp, bytes)) => {
                            let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                            let doc = Arc::new(decode_read(path, version, &bytes));
                            if disk_source.as_ref().is_some_and(|source| source.stamp != stamp || source.digest != search::decoded_digest(doc.text().as_bytes())) {
                                Err("the search source changed; rerun the search".into())
                            } else { Ok((stamp, doc)) }
                        }
                        Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                        Err(ReadError::Failed(e)) => Err(e),
                    };
                    lease.send(Completion::Previewed { id, index: i, doc });
                }).is_err() { return self.result_failed(&fence, "Preview analysis capacity is full".into()); }
            }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Check result `i` against the file as it is now, off the UI thread; opening follows if it still matches.
    fn validate_result(&mut self, i: usize) -> Effect {
        let Some(r) = self.state.results.as_ref() else { return Effect::default() };
        let (Some(hit), Some(path)) = (r.hits.get(i).cloned(), r.target(i)) else { return Effect::default() };
        let (id, file_scope, kind) = (r.id, matches!(r.scope, Scope::File(_)), r.kind);
        let query = lenz_content::find::Query { text: r.query.clone(), options: r.options };
        // A file search is checked against the document the reader holds (its file may be gone); a project search
        // against the file as it is now.
        let captured = r.captured.get(&path).and_then(|source| source.snapshot.clone());
        let disk_source = r.disk_sources.get(&hit.path).cloned();
        let held = captured.clone().or_else(|| file_scope.then(|| self.state.tabs.iter().find(|t| t.source == path).and_then(|t| self.state.source(t.id).cloned())).flatten());
        self.open_seq += 1;
        let (open, versions) = (self.open_seq, self.versions.clone());
        if captured.as_ref().is_some_and(|source| !Self::captured_result_current(&self.state, source, &path)) {
            return self.complete_source(Completion::Validated { id, open, index: i, result: Err("the captured draft changed".into()) }, None);
        }
        let fence = self.local_result_fence(crate::analysis::ResultSlot::Validate, crate::analysis::ResultStage::Validate, open, id, Some(i), held.as_deref());
        if let Some(snapshot) = held {
            let loaded = self.state.sources.buffers.get(&snapshot.key().buffer).map(|e| e.document.clone()).unwrap_or_default();
            let project = fence.project;
            if self.analysis.request_result_document(fence.clone(), Priority::Visible, || (crate::analysis::Input::new(snapshot, loaded, project, false), move |doc: Arc<Document>, lease: crate::analysis::Lease| {
                let result = if hit.line < doc.line_count() && search::still_matches(&hit, kind, &query, doc.line(hit.line)) { Ok((None, doc)) } else { Err("the file changed".into()) };
                lease.send(Completion::Validated { id, open, index: i, result });
            })).is_err() { return self.result_failed(&fence, "Result validation capacity is full".into()); }
            return Effect::default();
        }
        if self.analysis.request_result(fence.clone(), Priority::Visible, || move |lease: crate::analysis::Lease| {
            let checked = match read(&path) {
                    Ok((stamp, bytes)) => {
                        let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                        Ok((Some(stamp), Arc::new(decode_read(path, version, &bytes))))
                    }
                    Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                    Err(ReadError::Failed(e)) => Err(e),
            };
            let result = checked.and_then(|(stamp, doc)| {
                if disk_source.as_ref().is_some_and(|source| stamp != Some(source.stamp) || source.digest != search::decoded_digest(doc.text().as_bytes())) {
                    return Err("the search source changed".into());
                }
                let line = (hit.line < doc.line_count()).then(|| doc.line(hit.line));
                match line {
                    Some(line) if search::still_matches(&hit, kind, &query, line) => Ok((stamp, doc)),
                    _ => Err("the file changed".to_string()),
                }
            });
            lease.send(Completion::Validated { id, open, index: i, result });
        }).is_err() { return self.result_failed(&fence, "Result validation capacity is full".into()); }
        Effect::default()
    }

    /// Filesystem changes: refresh affected tabs, follow confirmed moves, rescan the project's structure.
    fn changed(&mut self, change: Change) -> Effect {
        #[cfg(feature = "ai")]
        self.canvas_touched(change.paths.iter().map(PathBuf::as_path), change.overflow);
        let mut moved = Vec::new();
        for (from, to) in &change.moves {
            for id in self.state.tabs.iter().filter(|t| t.source == *from).map(|t| t.id).collect::<Vec<_>>() {
                moved.push(id);
                self.check(id, Some(to.clone()));
            }
        }
        let affected: Vec<TabId> = self.state.tabs.iter().filter(|t| change.touches(&t.source) && !moved.contains(&t.id)).map(|t| t.id).collect();
        for id in affected {
            self.refresh(id);
        }
        if self.state.repo.as_ref().is_some_and(|r| change.overflow || change.paths.iter().any(|p| p.starts_with(&r.root) || self.state.repo_anchor.as_ref().is_some_and(|a| p.starts_with(a)))) {
            self.refresh_git_status();
        }
        let structural = change.overflow
            || change.structure
                && self.state.project.as_ref().is_some_and(|p| change.paths.iter().any(|c| c.starts_with(p.root()) && !c.components().any(|x| x.as_os_str() == ".git")));
        if structural {
            self.rescan();
        } else if self.state.project.as_ref().is_some_and(|p| change.registered.iter().any(|d| d.starts_with(p.root()))) {
            // Finish the first walk before checking the discovery/registration gap.
            if self.state.project.as_ref().is_some_and(|p| matches!(p.coverage(), project::Coverage::Scanning(_))) {
                self.rescan_again = true;
            } else {
                self.rescan();
            }
        }
        Effect::default()
    }

    /// Check tab `id`'s source against the disk off the UI thread.
    fn refresh(&mut self, id: TabId) {
        if self.state.tabs.iter().any(|t| t.id == id && (t.moving || !t.is_file())) {
            return;
        }
        self.check(id, None);
    }

    fn refresh_baseline(&self, id: TabId) -> RefreshBaseline {
        RefreshBaseline(self.state.tabs.iter().find(|t| t.id == id).and_then(|t| t.buffer)
            .and_then(|buffer| self.state.sources.buffers.get(&buffer))
            .and_then(|entry| entry.draft.as_ref().map(|draft| &draft.baseline).or(entry.snapshot.as_ref()))
            .map(|source| SemanticSource::new(source)))
    }

    /// Check tab `id` off the UI thread. With `moved_to`, follow the rename when the file there is the same file
    /// (identity) and nothing new took its old place; otherwise check the old path like any refresh.
    fn check(&mut self, id: TabId, moved_to: Option<PathBuf>) {
        if let Some(location) = self.state.tabs.iter().find(|tab| tab.id == id).and_then(|tab| crate::archive::Location::from_uri(&tab.source)) { self.check_archive(id, location); return; }
        let replacement = self.state.tabs.iter().find(|t| t.id == id).and_then(|t| t.buffer).is_some_and(|buffer| self.replacement_current(buffer));
        let snapshot = self.state.tabs.iter().find(|t| t.id == id).and_then(|t| t.buffer)
            .and_then(|buffer| self.state.sources.buffers.get(&buffer))
            .and_then(|entry| entry.draft.as_ref().map(|draft| draft.baseline.clone()).or_else(|| entry.snapshot.clone()));
        let baseline = RefreshBaseline(snapshot.as_deref().map(SemanticSource::new));
        let token = self.next_refresh();
        let Some(t) = self.tab_mut(id) else { return };
        t.refresh = token;
        t.moving = moved_to.is_some();
        let (path, stamp, vanished, shown, versions, tx) = (t.source.clone(), t.stamp, t.vanished, snapshot, self.versions.clone(), self.tx.clone());
        // A released tab's file identity is kept with its snapshot in the cache (gone once evicted).
        let identity = stamp.or_else(|| self.cache.stamp(&path)).or(vanished);
        self.jobs.submit(Priority::Visible, move || {
            if let Some(to) = moved_to {
                let same_file = identity.and_then(|s| s.file).is_some_and(|f| Stamp::of(&to).and_then(|s| s.file) == Some(f));
                // An editor that renames a file to a backup and writes a new one in its place keeps the reader on the
                // original path: a file there again means a replacement, not a move.
                if same_file && Stamp::of(&path).is_none() {
                    let now = Stamp::of(&to);
                    let canonical = std::fs::canonicalize(&to).ok();
                    let _ = tx.send_blocking(Completion::Moved { tab: id, token, to, stamp: now, canonical });
                    return;
                }
            }
            let result = if replacement {
                // Approval is not a saved baseline. Return exact read provenance even for equal bytes/stamps.
                match read(&path) {
                    Ok((stamp, bytes)) => Refresh::Changed(stamp, Arc::new(decode_read(path.clone(), versions.fetch_add(1, Ordering::Relaxed) + 1, &bytes))),
                    Err(ReadError::Unstable) => Refresh::Unstable,
                    Err(ReadError::Failed(why)) => Refresh::Gone(why),
                }
            } else { check(&path, stamp, shown.as_ref(), &versions) };
            let _ = tx.send_blocking(Completion::Refreshed { tab: id, token, baseline, result });
        });
    }

    fn next_refresh(&mut self) -> u64 {
        self.refresh_seq += 1;
        self.refresh_seq
    }

    fn refreshed(&mut self, id: TabId, token: u64, baseline: RefreshBaseline, result: Refresh) -> Effect {
        let Some(tab) = self.state.tabs.iter().find(|t| t.id == id && t.refresh == token) else { return Effect::default(); };
        if baseline != self.refresh_baseline(id) {
            // Save (or another confirmed baseline change) overtook this read. Its result may
            // describe our own write as external. Check the current disk against the new
            // baseline instead, so a genuine later external write is still detected.
            self.check(id, None);
            return Effect::default();
        }
        let buffer = tab.buffer;
        let replacement = buffer.is_some_and(|buffer| self.replacement_current(buffer));
        if let Some(buffer) = buffer {
            self.replacements.remove(&buffer);
            let replaced = replacement && matches!(result, Refresh::Changed(..));
            if replaced && let Some(entry) = self.state.sources.buffers.get_mut(&buffer) {
                entry.draft = None;
                entry.save.status = crate::save::Status::Ready;
                entry.save.checked = None;
                entry.save.revalidated = None;
            }
            // The confirmed replacement is the content now: the draft it replaced is not recoverable work.
            if replaced { self.forget_recovery(buffer); }
        }
        let shown = self.is_shown(id);
        let snapshot = self.state.source(id).cloned();
        let retained = self.state.tabs.iter().find(|t| t.id == id).and_then(|t| t.buffer)
            .and_then(|buffer| self.state.sources.buffers.get(&buffer)).is_some_and(CurrentSource::pinned);
        let Some(t) = self.tab_mut(id).filter(|t| t.refresh == token) else { return Effect::default() };
        t.moving = false;
        if !matches!(result, Refresh::Unstable) {
            t.changing = 0;
        }
        if !matches!(result, Refresh::Gone(_) | Refresh::Unstable) {
            t.vanished = None;
        }
        match result {
            Refresh::Same(stamp) => {
                let changed = t.unavailable.take().is_some() || std::mem::take(&mut t.stale_on_disk);
                t.stamp = Some(stamp);
                Effect { repaint: changed, copy: None, ..Effect::default() }
            }
            Refresh::Released => {
                t.stale_on_disk = true;
                Effect::default()
            }
            Refresh::Changed(_, _) if retained => {
                // The disk reply describes another version, never replacement authority for a draft/history.
                t.stale_on_disk = true;
                t.unavailable = None;
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Refresh::Changed(stamp, doc) => {
                let here = t.location(snapshot.as_deref());
                t.loaded = true;
                self.admit_current(id, &doc, Some(stamp));
                let Some(current) = self.state.source(id).cloned() else { return Effect::default() };
                let Some(t) = self.tab_mut(id) else { return Effect::default() };
                t.stamp = Some(stamp);
                t.unavailable = None;
                t.stale_on_disk = false;
                t.new_content();
                t.restore_to(&here, &current);
                let source = t.source.clone();
                if shown { self.mark_shown(id, current.key().version); self.decorate(id); }
                if self.state.places.has_marks(&source) && Arc::make_mut(&mut self.state.places).relocate(&source, &current) { self.places_changed(); }
                if self.state.breakpoints.has(&source) && self.state.breakpoints.relocate(&source, &current) { self.breakpoints_changed(std::slice::from_ref(&source)); }
                if let Some(text) = self.tab_mut(id).and_then(|t| t.find.as_ref()).map(|f| f.query.clone()) { self.find_in(id, text, false); }
                self.annotate(id);
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Refresh::Gone(e) => {
                if let Some(csv) = t.csv.as_mut().filter(|csv| csv.input.is_some()) {
                    csv.error = Some("CSV source is unavailable; pending field is preserved. Copy it or press Escape".into());
                }
                let (path, loaded, stamp) = (t.source.clone(), t.loaded, t.stamp);
                // A check can run after a rename and before the watcher reports it: keep the identity to follow it.
                let vanished = stamp.or_else(|| self.cache.stamp(&path));
                // Keep (or take back from the cache) the last content; it is no longer reloadable, so it is never
                // released again until the tab closes.
                if !loaded && let Some(snapshot) = self.cache.take_any(&path) { self.show_snapshot(id, snapshot, None, false); }
                let Some(t) = self.tab_mut(id) else { return Effect::default() };
                t.stamp = None;
                t.vanished = vanished.or(t.vanished);
                t.unavailable = Some(e);
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            Refresh::Unstable => {
                // The reads raced a writer every time: the shown content stays the last confirmed one. Retry shortly,
                // with a growing delay, in case the writer's last notification was already coalesced away.
                t.changing += 1;
                let (attempt, path) = (t.changing, t.source.clone());
                if attempt <= UNSTABLE_RETRIES {
                    let tx = self.tx.clone();
                    let delay = std::time::Duration::from_millis(100 << attempt.min(5));
                    std::thread::spawn(move || {
                        std::thread::sleep(delay);
                        let _ = tx.send_blocking(Completion::Changed(Change { paths: [path].into(), ..Change::default() }));
                    });
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
        }
    }

    /// Rescan the project after structural changes: at most one walk at a time, one more if changes arrive meanwhile.
    fn rescan(&mut self) {
        if self.state.project.is_none() {
            return;
        }
        if self.rescanning {
            self.rescan_again = true;
            return;
        }
        self.rescanning = true;
        let walk = self.root_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let Some(p) = &mut self.state.project else { return };
        p.begin_rescan(walk);
        let (root, latest, tx) = (p.root().to_owned(), self.root_generation.clone(), self.tx.clone());
        self.jobs.submit(Priority::Background, move || {
            project::scan(&root, walk, &latest, |batch| {
                let _ = tx.send_blocking(Completion::Scanned { generation: walk, batch });
            });
        });
    }

    /// Watch the root's folders as the inventory knows them (ignored folders are not watched) and the folders of
    /// open sources outside it.
    /// Rebuilt only when the inventory or the tabs' folders changed: a large project has thousands of folders, and
    /// navigation must not pay for them.
    fn rewatch(&mut self) {
        // An opened file cannot wait for inventory discovery or delivery, even in an already-known folder.
        let mut immediate: std::collections::BTreeSet<_> = self.state.tabs.iter().filter_map(|t| t.on_disk()?.parent().map(Path::to_path_buf)).collect();
        if let Some(p) = &self.state.project { immediate.insert(p.root().to_owned()); }
        let _ = self.watcher.include(immediate);
        let project = self.state.project.as_ref().map(|p| (p.root().to_owned(), p.walk, p.files(), !p.refreshing() && !matches!(p.coverage(), project::Coverage::Scanning(_))));
        // Tabs inside the inventory's folders add nothing: opening one of the project's files costs no rebuild.
        let inside = |d: &Path| self.state.project.as_ref().is_some_and(|p| d == p.root() || d.strip_prefix(p.root()).is_ok_and(|r| p.has_dir(&r.to_string_lossy())));
        let extra: std::collections::BTreeSet<PathBuf> = self.state.tabs.iter().filter_map(|t| t.on_disk()?.parent().map(Path::to_path_buf)).filter(|d| !inside(d)).collect();
        let key: WatchKey = (project, extra);
        if self.watching.as_ref() == Some(&key) {
            return;
        }
        self.watching = Some(key.clone());
        // Only the tabs' folders changed (or there is no project): applied now, so a file just opened outside the
        // inventory is watched before this returns.
        let reuse = match &key.0 {
            None => Some(Arc::default()),
            Some(_) => self.inventory_folders.as_ref().filter(|(i, _)| *i == key.0).map(|(_, f)| f.clone()),
        };
        if let Some(folders) = reuse {
            let mut wanted = (*folders).clone();
            wanted.extend(key.1.iter().cloned());
            return self.watch(key, wanted);
        }
        // A new inventory: its set (thousands of folders in a large project) is built off the UI thread; the
        // latest key wins.
        let (root, sorted) = self.state.project.as_ref().map_or((None, Vec::new()), |p| (Some(p.root().to_owned()), p.sorted()));
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Background, move || {
            let mut folders = std::collections::BTreeSet::new();
            if let Some(root) = root {
                folders.extend(project::folders(&sorted).map(|d| root.join(d)));
                folders.insert(root);
            }
            let _ = tx.send_blocking(Completion::Watch { key, folders: Arc::new(folders) });
        });
    }

    /// Watch a set built for the current inventory and tabs (an older one is dropped).
    fn watch(&mut self, key: WatchKey, folders: std::collections::BTreeSet<PathBuf>) {
        if self.watching.as_ref() != Some(&key) {
            return;
        }
        let n = folders.len();
        let all = self.watcher.set(folders);
        self.state.messages.retain(|m| !m.starts_with("Watching"));
        if !all {
            self.state.messages.push(format!(
                "Watching {} of {n} folders; changes elsewhere show on focus or Reload",
                crate::watch::MAX_WATCHED
            ));
        }
    }

    /// Put a file opened without a folder first in its recent list and save the list in the background.
    fn remember_alone(&mut self, path: PathBuf) {
        let list = &mut self.state.recent_alone;
        list.retain(|p| *p != path);
        list.insert(0, path);
        list.truncate(RECENT_ROOTS);
        let (list, file) = (list.clone(), self.recent_alone_file.clone());
        self.recent_alone_seq += 1;
        let (seq, saves) = (self.recent_alone_seq, self.recent_alone_saves.clone());
        self.jobs.submit(Priority::Background, move || save_recent(&file, &list, seq, &saves));
    }

    fn open_root(&mut self, root: PathBuf) {
        self.cancel_explorer_copy();
        self.command(Command::CloseSearchEverywhere);
        // Opening a folder looks its repository up again (it may have become one since).
        self.state.repo_anchor = None;
        self.checkpoint_workspace();
        if self.state.project.is_some() {
            for id in [self.state.other, self.state.active].into_iter().flatten() { self.release(id); }
            for tab in &self.state.tabs { tab.find_latest.store(u64::MAX, Ordering::Relaxed); }
            self.state.tabs.clear(); self.state.active = None; self.state.other = None; self.state.focused = 0;
            self.state.history = History::default();
            self.next_request(); self.pending = None; self.state.loading = None;
            self.current.store(0, Ordering::Relaxed); self.other_current.store(0, Ordering::Relaxed);
        }
        self.restore_workspace = self.state.tabs.is_empty();
        self.state.explorer = Default::default(); self.state.explorer_search = Default::default(); self.state.workspace_revision += 1;
        self.state.libraries = Default::default();
        self.archive_browser = Default::default();
        self.state.archive_tree = Default::default();
        self.state.tree_reveal = None;
        // What dbt does there is of no use in another folder.
        self.dbt.runs = Default::default();
        let root = normalized(&root);
        self.pending_goto = None;
        let generation = self.root_generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.query_latest.fetch_add(1, Ordering::Relaxed); // stops a ranking over the old root
        self.rescanning = false;
        self.rescan_again = false;
        self.rescan_changes = Change::default();
        self.overflow_fingerprints.clear();
        // Results belong to the root they searched, and so do the lists before them.
        if self.state.results.as_ref().is_some_and(|r| r.scope == Scope::Project) {
            self.state.results = None;
            self.search_latest.fetch_add(1, Ordering::Relaxed);
        }
        self.results_back.clear();
        self.results_forward.clear();
        // Project closure stops its language servers now, and a formatter's late answer is not this folder's.
        self.state.asking = None;
        self.cancel_format();
        self.cancel_semantic_analysis();
        self.state.semantics.stop_all();
        self.synced = 0;
        // The saver holds the old project's last save; a save for the new file writes it first.
        self.state.places = Default::default();
        self.state.missing.clear();
        self.places_file = None;
        // A canvas is about the folder it was drawn in.
        #[cfg(feature = "ai")]
        self.forget_canvases();
        self.state.project = Some(Project::new(root.clone(), generation, self.state.settings.folders_first));
        // Trust is decided on the folder with its links resolved (one lookup as it opens); a dialog about the folder
        // before it does not apply.
        self.project_real = Some(std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone()));
        self.state.trust_prompt = None;
        self.project_generation.store(generation, Ordering::Relaxed);
        self.state.index = DeclIndex::new(index::INDEX_BYTES);
        self.index_batch = None;
        self.index_revision.fetch_add(1, Ordering::Relaxed);
        self.index_rebuilding = false;
        self.index_cache = self.state.settings.persistent_index.then(|| Arc::new(std::sync::Mutex::new(crate::index_cache::Cache::new(&self.index_cache_dir, &root))));
        self.rewatch();
        self.state.recent.retain(|r| *r != root);
        self.state.recent.insert(0, root.clone());
        self.state.recent.truncate(RECENT_ROOTS);
        self.refresh_recent_branches();
        let (latest, tx) = (self.root_generation.clone(), self.tx.clone());
        let (recent, file) = (self.state.recent.clone(), self.recent_file.clone());
        self.recent_seq += 1;
        let (seq, saves) = (self.recent_seq, self.recent_saves.clone());
        let places_dir = self.places_dir.clone();
        let saved = self.places_saver.flush();
        let settings = self.state.semantics.settings().clone();
        // Nothing of the folder before stays on offer.
        (self.state.found, self.state.runs, self.state.run_selected) = Default::default();
        self.launches.last = None;
        self.test_runs.forget_configuration();
        self.launches.asked += 1;
        let asked = self.launches.asked;
        // Discovery is background work: loads of files the user is waiting for go first.
        self.jobs.submit(Priority::Background, move || {
            save_recent(&file, &recent, seq, &saves);
            let _ = saved.recv();
            let (file, from) = crate::places::files_for(&places_dir, &root);
            let result = crate::places::read(&from, &root);
            let breakpoints = crate::breakpoints::Breakpoints::file_beside(&file);
            let _ = tx.send_blocking(Completion::PlacesRead { generation, file, from, result });
            let result = crate::breakpoints::Breakpoints::read(&breakpoints, &root);
            let _ = tx.send_blocking(Completion::BreakpointsRead { generation, file: breakpoints, result });
            // The root alone, until its files are listed.
            let found = crate::run_config::find(&root, [], &settings);
            let runs = crate::run_config::all(&root, &found).0;
            let _ = tx.send_blocking(Completion::RunConfigurationsRead { generation, asked, found, runs });
            project::scan(&root, generation, &latest, |batch| {
                let _ = tx.send_blocking(Completion::Scanned { generation, batch });
            });
        });
    }

    /// Resolve a row from the currently displayed search snapshot; adapters only present or dispatch it.
    pub fn navigation_choice(&self, revision: u64, index: usize) -> Option<crate::navigation::Chosen> {
        use crate::navigation::{Chosen, Target};
        let search = self.state.navigation.as_ref().filter(|s| s.revision == revision)?;
        let row = search.rows.get(index)?;
        if search.pending || search.request != search.revision { return None; }
        if row.kind == crate::navigation::Kind::Symbol { return Some(Chosen::Command(Command::ActivateNavigation { revision, index })); }
        match &row.target {
            Target::Recent {path, at} => (!self.state.missing.contains(path)).then(|| Chosen::Command(match at {
                Some(at) => Command::OpenAt {path:path.clone(),at:*at},
                None => Command::GoToPlace(Place::File(path.clone())),
            })),
            Target::Action(id) => self.disabled(*id).is_none().then_some(Chosen::Action(*id)),
            Target::Host(i) => row.disabled.is_none().then_some(Chosen::Command(Command::ChooseHostAction(*i))),
            Target::Run {name, debug} => Some(Chosen::Command(Command::Launch {name: name.clone(), debug: *debug})),
            Target::Select {name} => Some(Chosen::Command(Command::SelectRunConfiguration(name.clone()))),
            Target::Dbt(order) => row.disabled.is_none().then(|| Chosen::Command(Command::Dbt(DbtCommand::Do(order.clone())))),
            Target::Thread {id} => Some(Chosen::Command(Command::Debug(DebugCommand::SelectThread(*id)))),
            Target::Session {id} => Some(Chosen::Command(Command::Debug(DebugCommand::ShowSession(*id)))),
            Target::Attach {socket} => Some(Chosen::Command(Command::Attach {socket: socket.clone()})),
            Target::Breakpoint {text, field} => Some(Chosen::Command(match field {
                crate::navigation::BreakpointField::Log => Command::SetLogpoint(text.clone()),
                crate::navigation::BreakpointField::Condition => Command::SetBreakpointCondition(text.clone()),
                crate::navigation::BreakpointField::HitCount => Command::SetBreakpointHitCount(text.clone()),
            })),
            Target::Evaluate {expression, watch} => Some(Chosen::Command(Command::Debug(if *watch { DebugCommand::AddWatch(expression.clone()) } else { DebugCommand::Evaluate(expression.clone()) }))),
            Target::Open {path, at} => Some(Chosen::Command(match at {
                Some(at) => Command::OpenAt {path: path.clone(), at: *at},
                None => Command::Open(path.clone()),
            })),
        }
    }

    pub fn navigation_status(&self) -> String {
        use crate::navigation::Scope as S;
        let Some(n) = &self.state.navigation else { return String::new() };
        // A background refresh keeps the shown rows and their count: only an empty list waits on "Searching…".
        let mut parts = vec![if n.pending && n.rows.is_empty() { "Searching…".into() } else if n.rows.is_empty() { "No matches".into() } else if n.scope == S::Actions { results_header::count(n.rows.len(), "action") } else if n.matched > crate::navigation::LIMIT { format!("Best {} results — type to narrow", n.rows.len()) } else { results_header::count(n.rows.len(), "result") }];
        if matches!(n.scope, S::All | S::Files | S::Symbols) {
            match &self.state.project {
                None => parts.push("Open a folder to search project files and symbols".into()),
                Some(p) => {
                    if !matches!(p.coverage(), project::Coverage::Complete(_)) { parts.push(format!("Scanning folder: {} files", p.files())); }
                    if matches!(n.scope, S::All | S::Symbols) {
                        parts.push("Syntactic symbol candidates".into());
                        let c = self.state.index.coverage();
                        // Without the saved index every open parses the whole folder again: say so where the wait shows.
                        let saved = if self.state.settings.persistent_index { "" } else { " (saved index off)" };
                        if c.pending > 0 { parts.push(format!("Indexing symbols: {}/{} files{saved}", c.indexed, c.candidates)); }
                        if c.limited { parts.push("Symbol index reached its size limit".into()); }
                        if c.too_large + c.unreadable > 0 { parts.push(format!("{} files too large or unreadable for symbols", c.too_large + c.unreadable)); }
                        if c.syntax_errors > 0 { parts.push(format!("{} files have syntax errors; symbols may be incomplete", c.syntax_errors)); }
                    }
                }
            }
        }
        if n.scope == S::Symbols && n.query.is_empty() { parts.push("Type a symbol name".into()); }
        if let Some(message) = &n.message { parts.push(message.clone()); }
        if n.scope == S::Recent { parts.push("F6 forgets".into()); }
        match n.scope {
            S::Run | S::Debug if n.rows.is_empty() && n.query.is_empty() => parts.push("No Run Configurations: Run › Edit Run Configurations adds some".into()),
            S::Run => parts.push("Enter runs".into()),
            S::Configurations => parts.push("Enter chooses what the top bar's Run and Debug start".into()),
            S::Debug => parts.push("Enter debugs".into()),
            S::Evaluate => parts.push(format!("Type an expression · Enter evaluates in the selected frame{}", self.state.debug().map_or("", |d| d.with.hint))),
            S::Watch => parts.push("Type an expression · Enter watches it".into()),
            S::Dbt => parts.push("Type what to select, as after dbt build --select · Enter runs it".into()),
            S::Attach if n.rows.is_empty() && n.query.is_empty() => parts.push("No Ruby program waits for a debugger: start it with rdbg --open (or RUBY_DEBUG_OPEN=true)".into()),
            S::Attach => parts.push("Enter attaches".into()),
            S::Threads => parts.push("Enter shows the thread's frames; steps then act on it".into()),
            S::Sessions => parts.push("Enter shows the program in the Debug window".into()),
            S::HitCount => parts.push("Type a hit count: 5 (the 5th hit only), >= 5, > 5, % 5 (every 5th)".into()),
            S::Condition => parts.push("Type a condition · Enter stops only when it is true".into()),
            S::Logpoint => parts.push("Type a message, {expressions} in braces · Enter prints it instead of stopping".into()),
            _ => {}
        }
        if n.rows.iter().any(|r| r.stops()) && let Some(key) = self.key_hint(CommandId::StopLaunch) { parts.push(format!("{key} stops")) }
        parts.join(" · ")
    }

    fn rank_navigation(&mut self) {
        use crate::navigation::{self, Snapshot};
        let Some(n) = &mut self.state.navigation else { return };
        let request = self.navigation_latest.fetch_add(1, Ordering::Relaxed) + 1;
        n.request = request; n.pending = true; n.dirty = false;
        if n.rows.is_empty() { n.revision = request; }
        let (scope, query) = (n.scope, n.query.clone());
        let files = self.state.project.as_ref().map_or(0, |p| p.files());
        let indexed = self.state.index.coverage().indexed;
        let recent = if scope == navigation::Scope::Recent {
            self.state.place_rows(PlaceList::RecentFiles, "").into_iter().filter_map(|row| match row.place { Place::File(path) => Some(path), Place::Bookmark(..) | Place::Location(..) => None }).take(navigation::LIMIT).collect()
        } else { self.state.active().into_iter().chain(self.state.tabs.iter().rev()).map(|t| t.source().to_owned()).chain(self.state.places.recent_files().iter().cloned()).take(navigation::LIMIT).collect() };
        // The configurations a chooser lists, read from the project's file once.
        let configurations = match scope {
            navigation::Scope::Run | navigation::Scope::Debug => self.run_configurations(),
            navigation::Scope::Configurations => self.saved_run_configurations(),
            _ => Default::default(),
        };
        let cannot_run = Some("Fix it in .lenz/run.toml first");
        let undebugged: Vec<_> = configurations.configurations.iter().map(|c| (scope == navigation::Scope::Debug).then(|| crate::run_config::undebuggable(c, &configurations, &self.state.found)).flatten()).collect();
        // Those that can run, each with its command, then the file's entries Lenz cannot use, each with its reason.
        let unusable = configurations.broken.into_iter().map(|b| (b.name, b.why));
        // The last tests that ran are first: run again as a configuration is.
        let tests = self.test_runs.listed.as_ref().filter(|_| matches!(scope, navigation::Scope::Run | navigation::Scope::Debug | navigation::Scope::Configurations));
        let chosen = |name: &str| scope == navigation::Scope::Configurations && self.state.run_selected.as_deref() == Some(name);
        let snapshot = Snapshot {
            runs: tests.map(|t| navigation::RunRow { icon: t.icon(), disabled: (scope == navigation::Scope::Debug).then(|| t.undebugged(&self.state.found)).flatten(), running: self.running(&t.name) }).into_iter()
                .chain(configurations.configurations.iter().zip(undebugged).map(|(c, disabled)| navigation::RunRow { icon: Some(c.kind.icon), disabled, running: self.running(&c.name) }))
                .chain(unusable.clone().map(|(name, _)| navigation::RunRow { icon: None, disabled: cannot_run, running: self.running(&name) })).collect(),
            sessions: if scope == navigation::Scope::Sessions { self.state.debug_sessions() } else { Vec::new() },
            dbt: if scope == navigation::Scope::Dbt { self.dbt_rows(&query) } else { Vec::new() },
            root: self.state.project.as_ref().map(|p| p.root().to_owned()),
            files: if matches!(scope, navigation::Scope::All | navigation::Scope::Files) { self.state.project.as_ref().map_or_else(Vec::new, Project::entries) } else { Vec::new() },
            symbols: if !query.is_empty() && matches!(scope, navigation::Scope::All | navigation::Scope::Symbols) { self.state.index.snapshot() } else { Vec::new() },
            recent,
            actions: if matches!(scope, navigation::Scope::All | navigation::Scope::Actions) { self.actions() } else { Vec::new() },
            host: self.state.host_search.clone(),
            name_letters: self.state.settings.name_letter_search,
            nearby: self.state.settings.rank_nearby_files,
            choices: tests.map(|t| (t.name.clone(), if chosen(&t.name) { "selected · last test run".into() } else { "last test run".into() })).into_iter().chain(match scope {
                navigation::Scope::Run | navigation::Scope::Debug => configurations.configurations.into_iter().map(|c| { let d = c.detail(); (c.name, d) }).chain(unusable).collect(),
                // The chosen one says so; the current file's script is Run Current File's, not a choice here.
                navigation::Scope::Configurations => configurations.configurations.into_iter().map(|c| {
                    let d = c.detail();
                    let detail = if chosen(&c.name) { format!("selected · {d}") } else { d };
                    (c.name, detail)
                }).chain(unusable).collect(),
                navigation::Scope::Condition => self.caret_breakpoint_texts(navigation::BreakpointField::Condition),
                navigation::Scope::Logpoint => self.caret_breakpoint_texts(navigation::BreakpointField::Log),
                navigation::Scope::HitCount => self.caret_breakpoint_texts(navigation::BreakpointField::HitCount),
                navigation::Scope::Threads => self.state.debug().map(|d| {
                    let g = &d.debugger;
                    g.threads().iter().map(|t| (debug_text::thread_label(&t.name), format!("{}{}", t.id, if g.stopped_in(t.id) { " · stopped here" } else { "" }))).collect()
                }).unwrap_or_default(),
                navigation::Scope::Attach => crate::run_config::debuggable().into_iter().map(|d| (format!("Ruby {}: {}", d.pid, d.what), d.socket.to_string_lossy().into_owned())).collect(),
                navigation::Scope::Evaluate | navigation::Scope::Watch => self.evaluated().iter().map(|e| (e.clone(), String::new())).collect(),
                _ => Vec::new(),
            }).collect(),
        };
        // Recent files and actions are few, and so are a standalone scope's choices: listed at once, so that a name typed
        // and Enter right after it runs.
        if scope.standalone() || scope == navigation::Scope::Actions {
            let found = navigation::rank(snapshot, scope, &query, || true);
            self.complete(Completion::Navigation {request,files,indexed,found});
            return;
        }
        if !query.is_empty() && matches!(scope, navigation::Scope::All | navigation::Scope::Symbols) && snapshot.root.is_some() {
            self.start_navigation_query(request, files, indexed, snapshot, scope, query);
            return;
        }
        let (latest, tx) = (self.navigation_latest.clone(), self.tx.clone());
        self.jobs.submit(Priority::Visible, move || {
            let found = navigation::rank(snapshot, scope, &query, || latest.load(Ordering::Relaxed) == request);
            if latest.load(Ordering::Relaxed) == request { let _ = tx.send_blocking(Completion::Navigation {request, files, indexed, found}); }
        });
    }

    /// Rank the finder's query over the files known now, off the UI thread.
    fn rank(&mut self) {
        let Some(p) = &mut self.state.project else { return };
        let Some(query) = p.finder.as_ref().map(|f| lenz_content::goto::split_path_line(&f.query).0.to_owned()) else { return };
        p.query_seq += 1;
        let seq = p.query_seq;
        self.query_latest.store(seq, Ordering::Relaxed);
        let files = p.files();
        if query.is_empty() {
            if let Some(f) = &mut p.finder {
                f.hits.clear();
                f.searched = files;
                f.ready = true;
            }
            return;
        }
        p.ranking = Some(seq);
        let (entries, generation) = (p.entries(), p.generation());
        let (latest, tx) = (self.query_latest.clone(), self.tx.clone());
        self.jobs.submit(Priority::Visible, move || {
            let hits = project::rank(&entries, &query, || latest.load(Ordering::Relaxed) == seq);
            let searched = entries.iter().map(|b| b.len()).sum();
            let _ = tx.send_blocking(Completion::Ranked { generation, seq, searched, hits });
        });
    }

    fn theme_effect(&mut self, effect: lenz_content::theme::ThemeEffect) -> Effect {
        self.theme_preview = self.theme_preview.take().filter(|id| id == "system" || self.themes.entries().iter().any(|entry| &entry.id == id));
        let palette = self.theme_preview.as_deref().and_then(|id| self.themes.preview(id))
            .unwrap_or_else(|| self.themes.snapshot().palette);
        let repaint = effect.repaint || *self.state.palette != *palette;
        if palette.terminal != self.state.palette.terminal || palette.fg != self.state.palette.fg || palette.bg != self.state.palette.bg {
            self.recolor_terminals(crate::terminal::Colors::of(&palette));
        }
        self.state.palette = palette;
        self.state.messages.extend(effect.notice);
        Effect { repaint, copy: None, ..Effect::default() }
    }

    fn next_request(&mut self) -> u64 {
        self.request += 1;
        self.latest.store(self.request, Ordering::Relaxed);
        self.request
    }

    pub fn find_options(&self) -> lenz_content::find::FindOptions {
        self.find_options
    }

    /// Whether find's replace row shows.
    pub fn replace_open(&self) -> bool {
        self.replace_open
    }

    /// Whether Replace keeps each match's case shape.
    pub fn preserve_case(&self) -> bool {
        self.preserve_case
    }

    /// The text Replace and Replace All write in place of a match (literal; empty deletes the matches).
    pub fn replace_text(&self) -> &str {
        &self.replace_text
    }

    /// Why `query` cannot be searched with the session's options (a bad regular expression); project search refuses it.
    pub fn search_refusal(&self, query: &str) -> Option<String> {
        lenz_content::find::Matcher::new(&lenz_content::find::Query { text: query.to_owned(), options: self.find_options }).err().map(|e| e.to_string())
    }

    /// Search `tab`'s document for `text` with the session's options, off the UI thread; the newest request wins.
    /// Find `text` in tab `tab`, going to the match at or after the caret when it arrives if `reveal`.
    fn find_in(&mut self, tab: TabId, text: String, reveal: bool) -> Effect {
        self.find_seq += 1;
        let request = self.find_seq;
        let Some(view) = self.state.view(tab) else { return Effect::default() };
        let snapshot = view.snapshot().clone();
        let version = snapshot.key().version;
        let loaded = self.state.sources.buffers.get(&snapshot.key().buffer).map(|entry| entry.document.clone()).unwrap_or_default();
        let input = crate::analysis::Input::new(snapshot, loaded, self.project_generation.load(Ordering::Relaxed), true);
        let Some(t) = self.tab_mut(tab) else { return Effect::default() };
        // The last matches stay drawn (and counted) until the new ones arrive, when they are for this text: a new
        // version's lines may be fewer.
        let mut state = crate::find::FindState::new(text.clone(), version, request);
        state.reveal = reveal;
        t.closing_find = None;
        if let Some(old) = t.find.take() {
            (state.scope, state.origin) = (old.scope.clone(), old.origin.clone());
            if old.error.is_none() && old.version == version {
                (state.matches, state.current, state.capped) = (old.matches, old.current, old.capped);
            }
        }
        let scope = state.scope.clone();
        t.find = Some(state);
        let latest = t.find_latest.clone();
        let query = lenz_content::find::Query { text, options: self.find_options };
        latest.store(request, Ordering::Relaxed);
        self.analysis.request(input, crate::analysis::Consumer::Find(tab), request, Priority::Visible, move |doc, lease| {
            let version = doc.version();
            let current = lease.cancellation();
            let Some(result) = crate::find::find_all(&doc, &query, scope.as_ref(), || current() && latest.load(Ordering::Relaxed) == request) else { return };
            lease.send(Completion::Matched { tab, request, version, result });
        });
        Effect { repaint: true, ..Effect::default() }
    }

    /// The caret at `at` (1-based, clamped) in the active document, its fold open and its line brought into view;
    /// a step in history.
    fn go_to_line(&mut self, at: lenz_content::goto::LineColumn) -> Effect {
        let from = self.here();
        let Some(doc) = self.state.current() else { return Effect::default() };
        let Some(t) = self.active_mut() else { return Effect::default() };
        let line = (at.line as usize).saturating_sub(1).min(doc.line_count().saturating_sub(1));
        let range = doc.reader_line_range(line);
        let offset = doc.byte_at_column(line, at.column.unwrap_or(1).saturating_sub(1) as usize);
        let byte = offset - range.start;
        t.place_selection(Some(Selection { anchor: offset, head: offset }));
        t.expansion = None;
        t.reveal(line);
        let id = t.id;
        self.bring_into_view(id, line, byte);
        if let Some(to) = self.here() {
            self.visit(from, to);
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Go where [`Command::OpenAt`] asked, once its source is the active, loaded document.
    fn apply_pending_goto(&mut self) {
        let Some((path, at)) = self.pending_goto.clone() else { return };
        let Some(t) = self.state.active().filter(|t| t.source == path || t.canonical.as_ref() == Some(&path)) else { return };
        if t.loaded {
            let Some(doc) = self.state.source(t.id) else { return };
            self.pending_goto = None;
            let at = match at {
                Goto::At(at) => at,
                Goto::Mark(m) => {
                    let line = self.current_line_of(&m).min(doc.line_count() - 1);
                    let range = doc.reader_line_range(line);
                    let column = doc.column_of(range.start.saturating_add(m.offset).min(range.end)) as u32 + 1;
                    lenz_content::goto::LineColumn { line: u32::try_from(line + 1).unwrap_or(u32::MAX), column: Some(column) }
                }
            };
            self.go_to_line(at);
        }
    }

    /// Where `m` is now: its bookmark's or recent location's line after relocation (they move together with the
    /// file's text), else the line it carried.
    fn current_line_of(&self, m: &crate::places::Mark) -> usize {
        let same = |o: &&crate::places::Mark| o.source == m.source && o.anchor == m.anchor && o.mnemonic == m.mnemonic;
        self.state.places.bookmarks().iter().chain(self.state.places.recent_locations()).filter(same).min_by_key(|o| o.line.abs_diff(m.line)).map_or(m.line, |o| o.line)
    }

    /// Open `m`'s file in the focused pane and put the caret on its line (history; its fold opens).
    fn jump_to_mark(&mut self, m: crate::places::Mark) -> Effect {
        self.pending_goto = Some((normalized(&m.source), Goto::Mark(m.clone())));
        let effect = self.command(Command::Open(m.source.to_path_buf()));
        self.apply_pending_goto();
        Effect { repaint: true, ..effect }
    }

    /// Availability of Replace and Replace All: the same source permissions as editing, and a settled find whose
    /// matches are for the document version shown now (a later edit rejects them rather than replacing stale text).
    fn find_action_disabled(&self, id: CommandId) -> Option<&'static str> {
        let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Some("No loaded file is open") };
        if let Some(why) = view.edit_disabled() { return Some(why); }
        if matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return Some("Replace works on the source; Ctrl+Shift+V shows it") }
        if !self.text_input_enabled { return Some("Text input is gated on this unvalidated platform/backend") }
        let Some(find) = view.tab().find() else { return Some("No find is open") };
        if find.error().is_some() { return Some("The search pattern is invalid") }
        if find.pending() { return Some("Wait for the search to finish") }
        if find.version != view.snapshot().key().version { return Some("The search results are out of date") }
        if find.matches().is_empty() { return Some("No matches to replace") }
        match id {
            CommandId::ReplaceAll => find.capped().then_some("Only the first 10,000 matches are listed; narrow the search to replace all"),
            _ => find.current().filter(|current| *current < find.matches().len()).is_none().then_some("No current match to replace"),
        }
    }

    /// Replace the focused tab's current find match (or every listed match) with the replacement text: one
    /// `Replace` transaction per press, at the version the matches were found for. A single replace then selects
    /// the next match once its results arrive.
    fn replace_find(&mut self, all: bool) -> Effect {
        let id = if all { CommandId::ReplaceAll } else { CommandId::ReplaceMatch };
        if let Some(why) = self.find_action_disabled(id) {
            self.state.messages.push(format!("Replace: {why}"));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
        let (tab, expected, find) = (view.tab().id(), view.snapshot().key(), view.tab().find());
        let Some(find) = find else { return Effect::default() };
        let ranges: Vec<std::ops::Range<usize>> = match (all, find.current()) {
            (false, Some(current)) => find.matches().get(current).map(|(line, range)| {
                let start = view.snapshot().reader_line_range(*line).start;
                start + range.start..start + range.end
            }).into_iter().collect(),
            _ => find.matches().iter().map(|(line, range)| {
                let start = view.snapshot().reader_line_range(*line).start;
                start + range.start..start + range.end
            }).collect(),
        };
        // Preserve Case shapes each match's replacement from its own text.
        let doc = view.snapshot();
        let preserve = self.preserve_case;
        let replacements: Vec<String> = ranges.iter().map(|range| match preserve {
            true => crate::find::preserve_case(&doc.copy_range(range.clone()).unwrap_or_default(), &self.replace_text),
            false => self.replace_text.clone(),
        }).collect();
        // Writing the matched text back changes nothing: a single replace steps on instead, as a find step does.
        let unchanged = ranges.len() == 1 && doc.copy_range(ranges[0].clone()).as_deref() == Some(replacements[0].as_str());
        let replaced = ranges.len();
        let edits: Vec<crate::text::TextEdit> = ranges.into_iter().zip(replacements).map(|(range, text)| crate::text::TextEdit { range, text: text.as_str().into() }).collect();
        if !all && unchanged { return self.find_step(true) }
        let effect = self.edit(tab, expected, edits, crate::text::EditKind::Replace);
        if effect.repaint {
            if all {
                self.state.messages.push(format!("Replaced {replaced} {}", if replaced == 1 { "match" } else { "matches" }));
            } else if let Some(find) = self.tab_mut(tab).and_then(|tab| tab.find.as_mut()) {
                // The edit's own rerun carries no reveal; ask it to select the match after the replacement.
                find.reveal = true;
            }
        }
        effect
    }

    /// See [`Command::OpenFind`].
    fn open_find(&mut self, replace: bool) -> Effect {
        let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
        let tab = view.tab().id();
        let seed = self.find_seed();
        let origin = view.selected_range().filter(|r| !r.is_empty());
        if replace { self.replace_open = true; }
        self.find_history_at = None;
        // A new selection becomes what Find in Selection limits to (at once, when it is on); with none the last stays.
        if let (Some(origin), Some(find)) = (&origin, self.tab_mut(tab).and_then(|t| t.find.as_mut())) {
            if find.scope.is_some() { find.scope = Some(origin.clone()); }
            find.origin = Some(origin.clone());
        }
        let effect = self.find_in(tab, seed, true);
        if let (Some(origin), Some(find)) = (origin, self.tab_mut(tab).and_then(|t| t.find.as_mut())) {
            find.origin = Some(origin);
        }
        effect
    }

    fn toggle_find_in_selection(&mut self) -> Effect {
        if let Some(why) = self.disabled(CommandId::FindInSelection) {
            self.state.messages.push(format!("Find in Selection: {why}"));
            return Effect { repaint: true, ..Effect::default() };
        }
        let Some(t) = self.active_mut() else { return Effect::default() };
        let id = t.id;
        let Some(find) = t.find.as_mut() else { return Effect::default() };
        find.scope = if find.scope.is_some() { None } else { find.origin.clone() };
        let query = find.query.clone();
        self.find_in(id, query, true)
    }

    /// Why Select All Matches cannot run: as Replace All, without needing an editable source.
    fn select_matches_disabled(&self) -> Option<&'static str> {
        let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Some("No loaded file is open") };
        let Some(find) = view.tab().find() else { return Some("No find is open") };
        if find.error().is_some() { return Some("The search pattern is invalid") }
        if find.pending() { return Some("Wait for the search to finish") }
        if find.version != view.snapshot().key().version { return Some("The search results are out of date") }
        if find.matches().is_empty() { return Some("No matches to select") }
        find.capped().then_some("Only the first 10,000 matches are listed; narrow the search to select them all")
    }

    /// See [`Command::SelectAllMatches`].
    fn select_all_matches(&mut self) -> Effect {
        if let Some(why) = self.select_matches_disabled() {
            self.state.messages.push(format!("Select All Matches: {why}"));
            return Effect { repaint: true, ..Effect::default() };
        }
        self.remember_find();
        let Some(view) = self.state.active().and_then(|tab| self.state.view(tab.id())) else { return Effect::default() };
        let doc = view.snapshot().clone();
        let Some(find) = view.tab().find() else { return Effect::default() };
        let selections: Vec<Selection> = find.matches().iter().map(|(line, range)| {
            let start = doc.reader_line_range(*line).start;
            Selection { anchor: start + range.start, head: start + range.end }
        }).collect();
        let primary = find.current().and_then(|i| selections.get(i)).or(selections.first()).copied();
        let Some(primary) = primary else { return Effect::default() };
        let Some(t) = self.active_mut() else { return Effect::default() };
        t.set_selections(primary, selections);
        t.expansion = None;
        t.show_head(&doc);
        Effect { repaint: true, ..Effect::default() }
    }

    /// Keep the focused tab's query in the find history: newest last, each once, at most [`FIND_HISTORY`].
    fn remember_find(&mut self) {
        let Some(query) = self.state.active().and_then(|t| t.find.as_ref()).map(|f| f.query.clone()).filter(|q| !q.is_empty()) else { return };
        self.find_history_at = None;
        self.find_history.retain(|q| *q != query);
        self.find_history.push_back(query);
        while self.find_history.len() > FIND_HISTORY { self.find_history.pop_front(); }
    }

    /// See [`Command::FindHistory`].
    fn walk_find_history(&mut self, back: bool) -> Effect {
        let Some((tab, shown)) = self.state.active().and_then(|t| Some((t.id, t.find.as_ref()?.query.clone()))) else { return Effect::default() };
        let len = self.find_history.len();
        if len == 0 { return Effect::default(); }
        let at = match (self.find_history_at, back) {
            // The first step back passes over the newest query when it is the one shown.
            (None, true) => {
                self.find_history_draft = shown.clone();
                let newest = len - 1;
                Some(if self.find_history[newest] == shown && newest > 0 { newest - 1 } else { newest })
            }
            (None, false) => return Effect::default(),
            (Some(at), true) => Some(at.saturating_sub(1)),
            (Some(at), false) => (at + 1 < len).then_some(at + 1),
        };
        self.find_history_at = at;
        let text = at.map_or_else(|| self.find_history_draft.clone(), |at| self.find_history[at].clone());
        if text == shown { return Effect::default(); }
        self.find_in(tab, text, true)
    }

    /// Step the active tab's find to its next (or previous) match, wrapping and saying so.
    fn find_step(&mut self, forward: bool) -> Effect {
        let Some(t) = self.active_mut() else { return Effect::default() };
        let id = t.id;
        let Some(f) = t.find.as_mut().filter(|f| !f.matches.is_empty()) else { return Effect::default() };
        let Some((next, wrapped)) = lenz_content::find::next_index(f.matches.len(), f.current, forward) else { return Effect::default() };
        f.current = Some(next);
        if wrapped {
            self.state.messages.push(if forward { "Search wrapped to the first match" } else { "Search wrapped to the last match" }.into());
        }
        self.show_match(id)
    }

    /// Select `tab`'s current match and bring it into view: its fold opens, and a line off the pane is placed
    /// three rows below the top, as other navigation does.
    fn show_match(&mut self, tab: TabId) -> Effect {
        let Some(doc) = self.state.source(tab).cloned() else { return Effect::default() };
        let Some(t) = self.tab_mut(tab) else { return Effect::default() };
        let Some((line, range)) = t.find.as_ref().and_then(|f| f.matches.get(f.current?).cloned()) else { return Effect::default() };
        let start = doc.reader_line_range(line).start;
        t.place_selection(Some(Selection { anchor: start + range.start, head: start + range.end }));
        t.expansion = None;
        t.reveal(line);
        self.bring_into_view(tab, line, range.start);
        Effect { repaint: true, ..Effect::default() }
    }

    /// Selection grows one row at a time; scroll only enough to keep its head inside the reported viewport.
    fn keep_selection_visible(&mut self) {
        use crate::layout::Query;
        let Some(view) = self.state.active().and_then(|tab| self.state.presentation_view(tab.id())) else { return };
        let Some(selection) = view.tab().selection() else { return };
        let (id, pane) = (view.tab().id(), view.tab().pane() as usize);
        let rows = self.state.text_size[pane].1.min(4096);
        if rows == 0 { return; }
        let source_line = view.snapshot().line_of(selection.head);
        let line = view.visible().shown(source_line);
        let head = if line == source_line { selection.head } else { view.snapshot().reader_line_range(line).end };
        let cols = self.state.wrap_cols(view.tab());
        let position = if cols.is_none() { crate::layout::Position { line, row: 0, display: 0, column: 0 } } else {
            match view.layout_position(head, cols) {
                Query::Ready(Some(position)) => position, Query::Ready(None) => return,
                Query::Pending(work) => { self.defer_layout(id, work, LayoutPurpose::Selection); return; }
            }
        };
        let shown = view.layout_rows(rows, cols);
        let top = if shown.rows.iter().any(|row| row.line == line && row.index == position.row) { None }
        else {
            if let Some(work) = shown.pending { self.defer_layout(id, work, LayoutPurpose::Selection); return; }
            Some(match cols {
                Some(cols) => match view.layout_step((line, position.row), -(rows.saturating_sub(1) as isize), cols) {
                    Query::Ready(top) => top,
                    Query::Pending(work) => { self.defer_layout(id, work, LayoutPurpose::Selection); return; }
                },
                None => (view.visible().step(line, -(rows.saturating_sub(1) as isize)), 0),
            })
        };
        if let Some((line, row)) = top && let Some(tab) = self.state.display_tab_mut(id) { tab.set_top(line, row); }
        if !self.state.presentation.as_ref().is_some_and(|p| p.current(&self.state)) { self.clear_of_band(id, line, position.row); }
        self.native.issue(&self.state, id, head);
    }

    /// Bring a line-relative source byte into the reported viewport using exact shared rows.
    fn bring_into_view(&mut self, tab: TabId, line: usize, byte: usize) {
        use crate::layout::Query;
        let Some(view) = self.state.presentation_view(tab) else { return };
        let rows = self.state.text_size[view.tab().pane() as usize].1.min(4096);
        let cols = self.state.wrap_cols(view.tab());
        let range = view.snapshot().reader_line_range(line);
        let source = view.snapshot().floor_char_boundary(range.start.saturating_add(byte).min(range.end));
        let position = if cols.is_none() { crate::layout::Position { line, row: 0, display: 0, column: 0 } } else {
            match view.layout_position(source, cols) {
                Query::Ready(Some(position)) => position, Query::Ready(None) => return,
                Query::Pending(work) => { self.defer_layout(tab, work, LayoutPurpose::Reveal { line, byte }); return; }
            }
        };
        let shown = view.layout_rows(rows, cols);
        // Three rows stay above it, where there are as many; before the first drawing their number is not known.
        let above = if rows == 0 { -3 } else { -((rows - 1).min(3) as isize) };
        let top = if rows > 0 && shown.rows.iter().any(|row| row.line == line && row.index == position.row) { None } else {
            if let Some(work) = shown.pending { self.defer_layout(tab, work, LayoutPurpose::Reveal { line, byte }); return; }
            Some(match cols {
            Some(cols) => match view.layout_step((line, position.row), above, cols) {
                Query::Ready(top) => top,
                Query::Pending(work) => { self.defer_layout(tab, work, LayoutPurpose::Reveal { line, byte }); return; }
            },
            None => (view.visible().step(line, above), 0),
            })
        };
        if let Some(top) = top && let Some(tab) = self.state.display_tab_mut(tab) { tab.set_top(top.0, top.1); }
        if !self.state.presentation.as_ref().is_some_and(|p| p.current(&self.state)) {
            self.clear_of_band(tab, line, position.row);
            // Before its first parse the headers that may cover it are not known.
            if self.state.view(tab).is_some_and(|v| v.declarations().is_none()) { self.band_goal = Some(tab); }
        }
        self.native.issue(&self.state, tab, source);
    }

    /// Save When Leaving a File: the tab another one replaces as the active tab is saved, while its draft is still
    /// shown, if it is an edited file that can be saved. Its exact text is written (no format on save: a server's
    /// answer would come for a tab no longer shown). Untitled documents and read-only, busy or blocked files are
    /// left for the user; closing a tab is the close prompt's, not this.
    fn save_on_leave(&mut self, tab: TabId) {
        let saveable = self.state.tabs.iter().any(|t| t.id == tab && t.is_file() && !t.untitled()) && self.state.tab_dirty(tab) && self.save_disabled(tab).is_none();
        if saveable { self.save(tab); }
    }

    /// Always Select Opened File: when the active file changes, its folders open (as the explorer's target button
    /// does) and its row is offered to the adapters to select. A library's row waits for its folder to be read.
    fn follow_active_file(&mut self) -> bool {
        if !self.state.settings.always_select_opened_file { return false; }
        let Some(rel) = self.state.active_in_tree() else { return false };
        let mut repaint = false;
        if self.followed.as_ref().is_none_or(|(path, _)| *path != rel) {
            self.followed = Some((rel.clone(), false));
            repaint |= self.command(Command::Locate).repaint;
        }
        if self.followed.as_ref().is_some_and(|(_, selected)| !selected) && self.state.tree_rows().any(|row| row.path == rel) {
            let ticket = self.state.tree_follow.as_ref().map_or(1, |(_, t)| t + 1);
            self.state.tree_follow = Some((rel.clone(), ticket));
            self.followed = Some((rel, true));
            repaint = true;
        }
        repaint
    }

    /// A navigation's landing kept clear of the sticky band ([`Session::band_goal`]): done once the tab shows its
    /// placed caret with its declarations parsed and a laid-out pane; given up when sticky scroll is off. Whether the
    /// view moved.
    fn settle_band_goal(&mut self) -> bool {
        let Some(id) = self.band_goal else { return false };
        if !self.state.settings.sticky_scroll || !self.is_shown(id) { self.band_goal = None; return false; }
        let Some(view) = self.state.view(id) else { return false };
        let pane = view.tab().pane() as usize;
        if view.tab().restore.is_some() || view.declarations().is_none() || self.state.text_size[pane].1 == 0 { return false; }
        let Some(line) = view.tab().selection().map(|s| view.snapshot().line_of(s.head)) else { self.band_goal = None; return false };
        self.band_goal = None;
        let top = (view.tab().top_line(), view.tab().top_row());
        self.clear_of_band(id, line, 0);
        self.state.view(id).is_some_and(|v| (v.tab().top_line(), v.tab().top_row()) != top)
    }

    /// Keep a known exact row below the sticky band. Cold layout resumes through the same bounded lane.
    fn clear_of_band(&mut self, tab: TabId, line: usize, row: usize) {
        use crate::layout::Query;
        if !self.state.settings.sticky_scroll { return; }
        let Some(view) = self.state.view(tab) else { return };
        let rows = self.state.text_size[view.tab().pane() as usize].1;
        let cap = crate::tabs::sticky_cap(rows);
        for _ in 0..=cap {
            let Some(view) = self.state.view(tab) else { return };
            let cols = self.state.wrap_cols(view.tab());
            let band = match view.layout_sticky(cap, cols) {
                Query::Ready(sticky) => sticky.len(),
                Query::Pending(work) => { self.defer_layout(tab, work, LayoutPurpose::Band { line, row }); return; }
            };
            let shown = view.layout_rows(cap + 1, cols);
            let at = shown.rows.iter().position(|shown| shown.line == line && shown.index == row);
            if at.is_none() && let Some(work) = shown.pending { self.defer_layout(tab, work, LayoutPurpose::Band { line, row }); return; }
            if at.is_none_or(|at| at >= band) || (view.tab().top_line() == 0 && view.tab().top_row() == 0) { return; }
            let top = match cols {
                Some(cols) => match view.layout_step((view.tab().top_line(), view.tab().top_row()), -1, cols) {
                    Query::Ready(top) => top,
                    Query::Pending(work) => { self.defer_layout(tab, work, LayoutPurpose::Band { line, row }); return; }
                },
                None => (view.visible().step(view.tab().top_line(), -1), 0),
            };
            if let Some(tab) = self.tab_mut(tab) { tab.set_top(top.0, top.1); }
        }
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.state.tabs.iter_mut().find(|t| t.id == id)
    }

    fn active_mut(&mut self) -> Option<&mut Tab> {
        let id = self.state.active?;
        self.tab_mut(id)
    }

    /// Where the reader is now, for history.
    fn here(&self) -> Option<Location> {
        self.state.active().filter(|t| t.comparison_side.is_none() && !t.is_canvas()).map(|t| self.state.location(t))
    }

    /// A committed navigation to `path`: the tab already showing it, else the preview tab (or a new retained tab
    /// when `retain`). `restore` positions the view (Back/Forward); `record` adds a history step.
    fn navigate(&mut self, requested: PathBuf, retain: bool, restore: Option<Location>, record: bool) -> Effect {
        self.navigate_to(requested, retain, restore, record, None)
    }

    /// [`Session::navigate`], optionally to source a language server returned (`retrieved`): its tab holds that
    /// snapshot and never reads the disk.
    fn navigate_to(&mut self, requested: PathBuf, retain: bool, restore: Option<Location>, record: bool, retrieved: Option<(RetrievedContent, semantics::VirtualSource)>) -> Effect {
        if !is_virtual(&requested) && self.save_as_destination_reserved(&normalized(&requested)) {
            self.state.messages.push("This destination is reserved by Save As; finish that operation before opening it.".into());
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        if !is_virtual(&requested) && lenz_archive::Kind::of(&requested.to_string_lossy()).is_some()
            && let Ok(location) = crate::archive::Location::new(normalized(&requested), Vec::new()) { return self.browse_archive(location); }
        self.close_saved_comparison();
        self.open_seq += 1; // a result still being checked must not move the view after this
        // A jump to another file that has not landed is given up: it must not fire on that file's next open.
        if self.pending_goto.as_ref().is_some_and(|(p, _)| *p != normalized(&requested)) {
            self.pending_goto = None;
        }
        if self.state.asking.take().is_some() {
            self.state.semantics.cancel(); // nor may a definition still being answered
        }
        // Retrieved source is identified by its opaque URI, never a path; once its tab is gone it is not held.
        let virtual_source = is_virtual(&requested);
        if virtual_source && crate::archive::Location::from_uri(&requested).is_none() && retrieved.is_none() && !self.state.tabs.iter().any(|t| t.source == requested) {
            if requested.to_str().is_some_and(|p| p.starts_with(crate::tabs::UNTITLED)) {
                self.state.messages.push("That untitled document was closed without a file".into());
                return Effect { repaint: true, copy: None, ..Effect::default() };
            }
            self.state.messages.push(format!("{} was retrieved from a language server and is no longer held; ask for its definition again", requested.display()));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        }
        // Identity is the absolute, normalized path (and the resolved path once loaded); the requested spelling is
        // what the tab shows.
        let path = if virtual_source { requested.clone() } else { normalized(&requested) };
        let from = self.here();
        // Within the focused pane: the other pane keeps its own tabs, of the same sources too.
        let pane = self.state.focused;
        let existing = self.state.tabs.iter().find(|t| t.read_only_side().is_none() && t.pane == pane && (t.source == path || t.canonical.as_ref() == Some(&path))).map(|t| t.id);
        let id = match existing {
            Some(id) => id,
            None => {
                let preview = self.state.tabs.iter().find(|t| t.pane == pane && !t.retained).map(|t| t.id).filter(|_| !retain);
                match preview {
                    Some(id) => {
                        // The preview shows something else now: its old content becomes inactive.
                        self.release(id);
                        let markdown_source = !self.previewed.contains(&path);
                        let fresh = self.fresh_tab(id, &path, &requested, false, markdown_source);
                        if let Some(t) = self.tab_mut(id) {
                            *t = fresh;
                        }
                        if self.state.active == Some(id) {
                            self.state.active = None; // so activation loads the new source
                        }
                        id
                    }
                    None => {
                        self.next_tab += 1;
                        let id = TabId(self.next_tab);
                        let at = self.state.active.and_then(|a| self.state.tabs.iter().position(|t| t.id == a)).map_or(self.state.tabs.len(), |i| i + 1);
                        let tab = self.fresh_tab(id, &path, &requested, retain, !self.previewed.contains(&path));
                        self.state.tabs.insert(at, tab);
                        id
                    }
                }
            }
        };
        if let Some((content, source)) = retrieved {
            let snapshot = match &content {
                RetrievedContent::Buffer(buffer) => self.state.sources.buffers.get(buffer).and_then(|e| e.snapshot.clone()),
                RetrievedContent::Loaded(_) => None,
            };
            let language = match &content { RetrievedContent::Loaded(doc) => doc.language(), RetrievedContent::Buffer(_) => snapshot.as_ref().and_then(|s| s.language()) };
            if let Some(t) = self.tab_mut(id) {
                t.display = PathBuf::from(format!("{} ({})", source.name(), source.provider));
                t.language = Some(language);
                t.loaded = true;
                t.new_content();
                t.retrieved = Some(source);
                t.stamp = None;
                t.unavailable = None;
                if let Some(snapshot) = &snapshot { t.buffer = Some(snapshot.key().buffer); }
            }
            if let RetrievedContent::Loaded(doc) = content { self.admit_current(id, &doc, None); }
        }
        if retain && let Some(t) = self.tab_mut(id) {
            t.retained = true;
        }
        let same = self.state.active == Some(id);
        self.activate(id);
        self.index_visible(id);
        let snapshot = self.state.source(id).cloned();
        if let Some(to) = &restore && let Some(t) = self.tab_mut(id) {
            match snapshot {
                Some(snapshot) => t.restore_to(to, &snapshot),
                None => { t.restore = Some(to.clone()); t.top_line = to.top_line; }
            }
            // Its line goes below the sticky headers of the declarations around it, once they are known.
            self.band_goal = Some(id);
        }
        // A step for another tab, or for another line of this one (a definition in the same file, as Go to Line).
        let moved = !same || from.as_ref().zip(restore.as_ref()).is_some_and(|(from, to)| from.line != to.line);
        if record && moved && let Some(to) = self.here() {
            self.visit(from, to);
        }
        self.rewatch();
        Effect { repaint: !same || restore.is_some() || retain, copy: None, ..Effect::default() }
    }

    /// Index the shown document's declarations before the rest of the project.
    fn index_visible(&mut self, id: TabId) {
        let (Some(p), Some(t)) = (&self.state.project, self.state.tabs.iter().find(|t| t.id == id)) else { return };
        if let Some(rel) = p.relative(&t.source)
            && !self.state.index.has(&rel)
        {
            self.state.index.enqueue([rel], true);
            self.pump_index();
        }
    }

    fn cancel_for_index_rebuild(&mut self) {
        self.cancel_semantic_analysis();
        self.state.asking = None;
        self.state.semantics.cancel();
        if let Some(r) = self.state.results.as_mut().filter(|r| r.kind == ResultsKind::Symbols) {
            r.done = true;
            r.error = Some("Project index is rebuilding; find symbols again".into());
        }
    }

    fn reset_index(&mut self, clear: bool) {
        let Some(p) = &self.state.project else { return };
        let (root, generation, paths) = (p.root().to_owned(), p.generation(), p.paths());
        let revision = self.index_revision.fetch_add(1, Ordering::Relaxed) + 1;
        self.index_rebuilding = clear;
        self.index_batch = None;
        self.state.index = DeclIndex::new(index::INDEX_BYTES);
        self.state.index.enqueue(paths, false);
        let cache = Arc::new(std::sync::Mutex::new(crate::index_cache::Cache::new(&self.index_cache_dir, &root)));
        self.index_cache = self.state.settings.persistent_index.then(|| cache.clone());
        if let Some(query) = self.state.results.as_ref().filter(|r| r.kind == ResultsKind::Declarations).map(|r| r.query.clone()) { self.find_declarations(query); }
        if let Some(n) = &mut self.state.navigation { n.rows.clear(); self.rank_navigation(); }
        if clear {
            self.overflow_fingerprints.clear(); // the replacement servers read the entire project
            self.cancel_for_index_rebuild();
            let (tx, latest) = (self.tx.clone(), self.index_revision.clone());
            self.state.messages.push("Clearing the saved project index…".into());
            self.jobs.submit(Priority::Visible, move || {
                if latest.load(Ordering::Relaxed) != revision { return; }
                let result = cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
                let _ = tx.send_blocking(Completion::IndexReset { generation, revision, result });
            });
        } else { self.pump_index(); }
    }

    /// Reuse the indexer's current reads; no second walk, file read, or hash runs on the event thread.
    fn notify_project_changes(&mut self, paths: impl IntoIterator<Item = (Arc<str>, bool)>) {
        let Some(project) = &self.state.project else { return };
        let mut changes = Vec::new();
        for (path, exists) in paths {
            if exists && let Some(old) = self.overflow_fingerprints.get(&path) {
                // Keep the baseline through registration-triggered follow-up scans of the same overflow.
                if self.rescan_changes.overflow && self.rescan_again { continue; }
                let Some(changed) = self.state.index.changed_since(&path, *old) else { continue };
                self.overflow_fingerprints.remove(&path);
                if !changed { continue; }
            } else { self.overflow_fingerprints.remove(&path); }
            changes.push((project.root().join(path.as_ref()), exists));
        }
        for (path, exists) in &changes { if !exists { self.state.syntax_locations.remove(path); } }
        self.state.semantics.files_changed(&changes);
        #[cfg(feature = "ai")]
        self.canvas_touched(changes.iter().map(|(path, _)| path.as_path()), false);
    }

    /// Start the next indexing chunk in the background, if any is due.
    fn pump_index(&mut self) {
        if self.index_rebuilding || self.index_batch.is_some() { return; }
        let Some(p) = &self.state.project else { return };
        let chunk = self.state.index.next_chunk();
        let settled = matches!(p.coverage(), project::Coverage::Complete(_)) && self.state.index.coverage().pending <= 1;
        if chunk.is_empty() && (!settled || self.index_cache.is_none() || self.state.index.running) { return; }
        let (root, generation, project, tx) = (p.root().to_owned(), p.generation(), self.project_generation.clone(), self.tx.clone());
        let (revision, latest, cache) = (self.index_revision.load(Ordering::Relaxed), self.index_revision.clone(), self.index_cache.clone());
        if chunk.is_empty() {
            self.jobs.submit(Priority::Background, move || {
                let current = || project.load(Ordering::Relaxed) == generation && latest.load(Ordering::Relaxed) == revision;
                if current() && let Some(cache) = cache { let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner()); cache.load(); cache.flush(current); }
            });
            return;
        }
        let batch = crate::index_work::Batch::new(root.clone(), generation, revision, chunk.clone(), tx);
        self.index_batch_seq += 1;
        let request = self.index_batch_seq;
        let mut opened = std::collections::HashMap::new();
        for tab in self.state.tabs.iter().filter(|t| t.read_only_side().is_none()) {
            opened.insert(tab.source.as_path(), tab);
            if let Some(canonical) = &tab.canonical { opened.entry(canonical.as_path()).or_insert(tab); }
        }
        let shown = [self.state.active, self.state.other];
        type OpenChunk = (crate::analysis::Input, Option<Stamp>, Vec<Arc<str>>);
        let mut groups: std::collections::HashMap<crate::text::BufferId, OpenChunk> = Default::default();
        let mut disk = Vec::new();
        for rel in chunk {
            let path = root.join(rel.as_ref());
            let entry = opened.get(path.as_path()).and_then(|tab| Some((*tab, tab.buffer?, self.state.sources.buffers.get(&tab.buffer?)?)))
                .and_then(|(tab, buffer, entry)| Some((tab, buffer, entry, entry.snapshot.as_ref()?)));
            if let Some((tab, buffer, entry, snapshot)) = entry {
                let live = self.state.tabs.iter().any(|tab| tab.buffer == Some(buffer) && shown.contains(&Some(tab.id)));
                let saved = entry.saved.as_ref().is_some_and(|saved| saved.matches(snapshot));
                groups.entry(buffer).or_insert_with(|| (crate::analysis::Input::new(snapshot.clone(), entry.document.clone(), generation, live), tab.stamp.filter(|_| saved), Vec::new())).2.push(rel);
            } else { disk.push(rel); }
        }
        for (_, (input, stamp, paths)) in groups {
            let part = batch.part(paths);
            let latest = latest.clone();
            self.analysis.request(input, crate::analysis::Consumer::Index, request, Priority::Background, move |doc, lease| {
                let wanted = lease.cancellation();
                let current = move || wanted() && latest.load(Ordering::Relaxed) == revision;
                let result = index::index_document(&doc, stamp, current);
                if lease.wanted() { part.record_all(lease.ticket(), result); }
            });
        }
        self.index_batch = Some(batch.clone());
        // Two of the three workers take a chunk's disk files one by one from the same list (a large file on one does
        // not leave the other idle), so one worker stays free for what the user opens meanwhile.
        let (disk, taken): (Arc<[Arc<str>]>, _) = (disk.into(), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        for _ in 0..index::INDEX_WORKERS.min(disk.len()) {
            let (part, files, taken) = (batch.part(Vec::new()), disk.clone(), taken.clone());
            let (root, project, latest, cache) = (root.clone(), project.clone(), latest.clone(), cache.clone());
            self.jobs.submit(Priority::Background, move || {
                let current = move || project.load(Ordering::Relaxed) == generation && latest.load(Ordering::Relaxed) == revision;
                if !current() { return; }
                let locked = || cache.as_ref().map(|c| c.lock().unwrap_or_else(|e| e.into_inner()));
                if let Some(mut c) = locked() { c.load(); }
                while let Some(rel) = files.get(taken.fetch_add(1, Ordering::Relaxed)) {
                    let result = index::index_file_cached(&root, rel, current.clone(), cache.as_deref());
                    part.record(rel, None, result);
                }
                if let Some(mut c) = locked() { if settled { c.flush(current.clone()); } else { c.flush_every(crate::index_cache::SAVE_EVERY, current.clone()); } }
            });
        }
        batch.seal();
    }

    /// Show tab `id`, loading its content if it was released; the tab left releases its own.
    fn activate(&mut self, id: TabId) {
        // A jump to another file that has not landed is given up (a tab switched to or closed meanwhile).
        if let Some(t) = self.state.tabs.iter().find(|t| t.id == id)
            && self.pending_goto.as_ref().is_some_and(|(p, _)| t.source != *p && t.canonical.as_ref() != Some(p))
        {
            self.pending_goto = None;
        }
        if self.state.active != Some(id) {
            // A question about the tab left is not answered in another.
            if self.state.asking.take().is_some() {
                self.state.semantics.cancel();
            }
            if let Some(old) = self.state.active {
                if self.state.settings.save_on_leave { self.save_on_leave(old); }
                self.release(old);
            }
            self.state.active = Some(id);
            self.state.messages.clear();
        }
        if let Some((snapshot, stamp)) = self.state.tabs.iter().find(|t| t.id == id && !t.loaded)
            .and_then(|tab| self.state.sources.buffers.get(&tab.buffer?))
            .filter(|entry| entry.pinned()).and_then(|entry| Some((entry.snapshot.clone()?, entry.stamp))) {
            self.show_snapshot(id, snapshot, stamp, false);
        }
        let Some(t) = self.state.tabs.iter().find(|t| t.id == id) else { return };
        match self.state.source(id) {
            Some(snapshot) => {
                self.current.store(snapshot.key().version, Ordering::Relaxed);
                self.decorate(id);
            }
            None => {
                if t.is_canvas() { return; }
                let path = t.source.clone();
                if self.cache.contains(&path) {
                    // Check the kept snapshot is current off the UI thread before reusing it.
                    let (request, tx) = (self.next_request(), self.tx.clone());
                    self.pending = Some((id, false));
                    self.start_loading(path.clone());
                    self.jobs.submit(Priority::Visible, move || {
                        let stamp = Stamp::of(&path);
                        let _ = tx.send_blocking(Completion::Checked { request, tab: id, path, stamp });
                    });
                } else {
                    self.load(id, false);
                }
            }
        }
    }

    fn checkpoint_workspace(&mut self) {
        if self.capture_workspace() { self.places_changed(); }
    }

    /// The workspace as it is now goes into the places, so the next save keeps it: an interrupted session reopens
    /// its last tabs, not those of the last clean exit. Returns whether there is a workspace to keep.
    fn capture_workspace(&mut self) -> bool {
        if self.state.comparison.is_some() { return false; }
        if self.restore_workspace { return false; } // A directory closed before its state arrived keeps the saved workspace.
        let Some(project) = &self.state.project else { return false };
        let tabs: Vec<_> = self.state.tabs.iter().filter(|t| t.is_file() && !self.passing(t)).take(crate::workspace::MAX_TABS).collect();
        let index = |id| tabs.iter().position(|t| Some(t.id) == id);
        let workspace = crate::workspace::Workspace {
            active: index(self.state.active.map(|id| self.code_tab(id))), other: index(self.state.other.map(|id| self.code_tab(id))), focused: self.state.focused,
            split: self.state.settings.split, layout: self.state.settings.layout, soft_wrap: self.state.settings.soft_wrap,
            expanded: project.expanded(), explorer: self.state.explorer.clone(),
            archives: self.state.archive_tree.roots().to_vec(),
            tabs: tabs.into_iter().map(|t| crate::workspace::SavedTab { path: t.source.clone(), selection: t.selection(), top_line: t.top_line, top_row: t.top_row(), column: t.column, pane: t.pane, retained: t.retained, markdown_source: t.markdown_source, image_source: t.image_source }).collect(),
            missing: Vec::new(),
        };
        if self.state.places.workspace.as_deref() != Some(&workspace) { Arc::make_mut(&mut self.state.places).workspace = Some(Box::new(workspace)); }
        true
    }

    /// Whether `tab` shows a result, which goes with the session: a canvas, or a file made for it alone.
    fn passing(&self, tab: &Tab) -> bool { tab.is_canvas() || self.test_runs.holds(&tab.source) }

    /// Tab `id`, or for a result, which is not restored, the tab it was asked in.
    fn code_tab(&self, id: TabId) -> TabId {
        let Some(at) = self.state.tabs.iter().position(|t| t.id == id && self.passing(t)) else { return id };
        let pane = self.state.tabs.get(at).map(|t| t.pane);
        self.state.tabs.iter().take(at).rev().chain(self.state.tabs.iter().skip(at + 1)).find(|t| Some(t.pane) == pane && !self.passing(t)).map_or(id, |t| t.id)
    }

    fn apply_workspace(&mut self, mut saved: crate::workspace::Workspace) {
        let missing = std::mem::take(&mut saved.missing);
        let archives = std::mem::take(&mut saved.archives);
        self.archive_browser = Default::default();
        self.state.archive_tree = Default::default();
        self.state.settings.split = saved.split; self.state.settings.layout = saved.layout; self.state.settings.soft_wrap = saved.soft_wrap;
        self.state.explorer = saved.explorer; self.state.workspace_revision += 1;
        if let Some(project) = &mut self.state.project { project.restore_expanded(saved.expanded); }
        self.state.tabs = saved.tabs.into_iter().map(|s| {
            self.next_tab += 1;
            let mut tab = Tab::new(TabId(self.next_tab), s.path, s.retained);
            tab.pane = s.pane; tab.place_selection(s.selection); tab.set_top(s.top_line, s.top_row); tab.column = s.column;
            tab.markdown_source = s.markdown_source; tab.image_source = s.image_source;
            tab
        }).collect();
        self.state.focused = saved.focused;
        let shown = |index: Option<usize>, pane| index.and_then(|i| self.state.tabs.get(i)).filter(|t| t.pane == pane).or_else(|| self.state.tabs.iter().find(|t| t.pane == pane)).map(|t| t.id);
        let mut active = shown(saved.active, saved.focused);
        self.state.other = self.state.settings.split.and_then(|_| shown(saved.other, 1 - saved.focused));
        if active.is_none() && self.state.other.is_some() { active = self.state.other.take(); self.state.focused = 1 - saved.focused; }
        self.state.active = None;
        if let Some(active) = active { self.activate(active); }
        self.load_other();
        let explorer = self.state.explorer.clone();
        for location in archives { self.browse_archive(location); }
        self.state.explorer = explorer;
        self.state.tree_reveal = None;
        self.state.archive_tree.clear_reveal();
        self.rewatch();
        // After activation, which clears messages.
        if !missing.is_empty() {
            let names: Vec<String> = missing.iter().take(3).map(|path| self.state.project.as_ref().and_then(|p| path.strip_prefix(p.root()).ok()).unwrap_or(path).display().to_string()).collect();
            let more = missing.len() - names.len();
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            self.state.messages.push(format!("Not reopened from the last session (no longer on disk): {}{more}", names.join(", ")));
        }
    }

    /// An inactive tab's content goes to the inactive cache when it can be read again; positions stay.
    /// Save the places: debounced, then merged with the file and written off the UI thread from a snapshot. Without
    /// a project, or before its file is read, they last for the session.
    fn places_changed(&mut self) {
        self.capture_workspace();
        if let Some(n) = &mut self.state.navigation
            && n.scope == crate::navigation::Scope::Recent
        {
            n.dirty = true;
            if !n.pending { self.rank_navigation(); }
        }
        self.places_seq += 1;
        let (Some(file), Some(p)) = (&self.places_file, &self.state.project) else { return };
        let save = crate::places::Save { file: file.clone(), root: p.root().to_owned(), generation: self.project_generation.load(Ordering::Relaxed), seq: self.places_seq, places: self.state.places.clone() };
        self.places_saver.save(save);
    }

    /// The project's saved places, read from `from`, go behind what is here. Later saves go to `file` and merge from
    /// what was read, or from nothing when `from` is the file's old name (nothing is under the new one yet).
    fn apply_places(&mut self, file: PathBuf, from: &Path, saved: crate::places::Places) {
        let base = if from == file { saved.clone() } else { Default::default() };
        self.places_saver.base(file.clone(), Arc::new(base));
        Arc::make_mut(&mut self.state.places).merge(saved);
        self.places_file = Some(file);
    }

    /// A committed navigation: a history step, and both ends become recent locations.
    fn visit(&mut self, from: Option<Location>, to: Location) {
        for at in from.iter().chain([&to]) {
            if self.state.tabs.iter().any(|t| t.source == at.source && shows_text(&self.state, t) && !t.before_root) {
                Arc::make_mut(&mut self.state.places).visited(crate::places::Mark::from_location(at));
            }
        }
        self.state.history.visit(from, to);
        self.places_changed();
    }

    /// The caret's line in the active tab, when it shows text.
    fn caret_mark(&self) -> Option<crate::places::Mark> {
        let t = self.state.active().filter(|t| shows_text(&self.state, t))?;
        let doc = self.state.source(t.id)?;
        let at = t.selection().map_or_else(|| doc.reader_line_range(t.top_line.min(doc.line_count() - 1)).start, |s| s.head);
        let line = doc.line_of(at);
        Some(crate::places::Mark::at(&t.source, doc, line, at - doc.reader_line_range(line).start))
    }

    fn release(&mut self, id: TabId) {
        if self.state.tabs.iter().any(|t| t.id == id && t.comparison_side.is_some()) { return; }
        if let Some(b) = self.tab_mut(id).and_then(|t| t.blame.as_mut()).filter(|b| !b.done) { b.suspend(); }
        if let Some(buffer) = self.state.tabs.iter().find(|tab| tab.id == id).and_then(|tab| tab.buffer) {
            let last = !self.state.tabs.iter().any(|tab| tab.id != id && tab.buffer == Some(buffer) && self.is_shown(tab.id));
            let dirty = self.state.sources.buffers.get(&buffer).and_then(|entry| entry.draft.as_ref()).is_some_and(crate::draft::Draft::dirty);
            self.analysis.release_view(buffer, id, last && !dirty);
            // An edited draft stays analysed, but this tab drops what was derived from it (below): with no other view
            // holding them, those results must run again when it is shown, or it stays without syntax and semantic
            // colours (each request would match the one already delivered).
            if last && dirty { self.analysis.release_derived(buffer); }
            // The semantic colours and hints go with the content below; with no other view of the file shown, they are
            // asked again when it is: a version already asked about would otherwise never be asked again.
            if last && let Some(source) = self.state.tabs.iter().find(|t| t.id == id).map(|t| t.source.clone()) { self.state.semantics.forget_path(&source); }
        }
        if let Some(t) = self.state.tabs.iter().find(|t| t.id == id).filter(|t| t.is_file() && !t.before_root) {
            let (source, at) = (t.source.clone(), shows_text(&self.state, t).then(|| self.state.location(t)));
            Arc::make_mut(&mut self.state.places).left_file(&source);
            if let Some(at) = at {
                Arc::make_mut(&mut self.state.places).visited(crate::places::Mark::from_location(&at));
            }
            self.places_changed();
        }
        if self.state.other == Some(id) {
            self.other_current.store(0, Ordering::Relaxed);
        }
        if self.state.active == Some(id) {
            self.next_request(); // supersedes its pending load
            self.state.loading = None;
            self.pending = None;
            self.current.store(0, Ordering::Relaxed);
        }
        let snapshot = self.state.source(id).cloned();
        let pinned = snapshot.as_ref().and_then(|snapshot| self.state.sources.buffers.get(&snapshot.key().buffer)).is_some_and(CurrentSource::pinned);
        let token = self.next_refresh();
        let Some(t) = self.tab_mut(id) else { return };
        t.refresh = token; // a check started while it was shown must not put content back
        // Only reloadable content is released: an unavailable source's last content stays with its tab.
        if t.stamp.is_none() {
            return;
        }
        let at = t.location(snapshot.as_deref());
        t.new_content();
        t.restore = Some(at);
        t.loaded = false;
        if !pinned && let (Some(snapshot), Some(stamp)) = (snapshot, t.stamp.take()) { self.cache.put_current(stamp, snapshot); }
        self.release_current();
    }

    fn unsplit(&mut self) -> Effect {
        if self.state.comparison.is_some() { return self.close_saved_comparison(); }
        if self.state.settings.split.take().is_none() {
            return Effect::default();
        }
        let (focused, away) = (self.state.focused, 1 - self.state.focused);
        let other = self.state.other.take();
        if other.is_some() {
            self.other_current.store(0, Ordering::Relaxed);
        }
        // From an empty pane, the other pane's file stays shown; else it is let go.
        let shown = other.filter(|_| self.state.active.is_none());
        if let Some(id) = other.filter(|_| shown.is_none()) {
            self.release(id);
        }
        // A source open in both panes keeps the focused pane's tab.
        let twins: Vec<TabId> = self.state.tabs.iter().filter(|t| t.pane == away && self.state.tabs.iter().any(|u| u.pane == focused && u.source == t.source)).map(|t| t.id).collect();
        self.state.tabs.retain(|t| !twins.contains(&t.id));
        for t in &mut self.state.tabs {
            t.pane = 0;
        }
        self.state.focused = 0;
        if let Some(id) = shown {
            self.activate(id);
        }
        self.save_settings();
        self.rewatch();
        Effect { repaint: true, copy: None, ..Effect::default() }

    }

    fn close_tab(&mut self, id: TabId) -> Effect {
        if self.state.tabs.iter().any(|t| t.id == id && t.comparison_side.is_some()) { return self.close_saved_comparison(); }
        let Some(pane) = self.state.tabs.iter().find(|t| t.id == id).map(|t| t.pane) else {
            return Effect::default();
        };
        #[cfg(feature = "ai")]
        self.canvas_closes(id);
        self.release(id);
        self.remove_tab(id, false);
        self.left_pane(pane)
    }

    /// After the user closed or moved a tab out of `pane`: a split pane left without tabs closes the split.
    fn left_pane(&mut self, pane: u8) -> Effect {
        if self.state.settings.split.is_some() && !self.state.tabs.iter().any(|t| t.pane == pane) {
            return self.unsplit();
        }
        self.rewatch();
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Remove a tab; when it was active, the nearest remaining tab becomes active (not a history step). `keep_messages`
    /// keeps the reason it went.
    fn remove_tab(&mut self, id: TabId, keep_messages: bool) {
        let Some(i) = self.state.tabs.iter().position(|t| t.id == id) else { return };
        // A result gives its place back to the tab it was asked in.
        let asked = Some(self.code_tab(id)).filter(|asked| *asked != id);
        let pane = self.state.tabs.remove(i).pane;
        self.state.syntax_problems.retain(|buffer, _| self.state.tabs.iter().any(|t| t.buffer == Some(*buffer)));
        self.state.merged_problems.get_mut().unwrap_or_else(|e| e.into_inner()).retain(|(buffer, _), _| self.state.tabs.iter().any(|t| t.buffer == Some(*buffer)));
        if self.state.active == Some(id) {
            self.state.active = None;
            let messages = std::mem::take(&mut self.state.messages.current);
            if let Some(next) = asked.or_else(|| self.nearest(pane, i)) {
                self.activate(next);
            }
            if keep_messages {
                self.state.messages.current = messages;
            }
        }
        if self.state.other == Some(id) {
            self.state.other = asked.or_else(|| self.nearest(pane, i));
            self.show_other();
        }
        self.release_current();
    }

    /// The tab of pane `pane` nearest position `i` of the tab list: the first at or after it, else the last before.
    fn nearest(&self, pane: u8, i: usize) -> Option<TabId> {
        let tabs = &self.state.tabs;
        tabs.iter().skip(i).find(|t| t.pane == pane).or_else(|| tabs.iter().take(i).rev().find(|t| t.pane == pane)).map(|t| t.id)
    }

    /// A new tab for `path` in the focused pane; a source the other pane shows lends it its snapshot (and place).
    fn fresh_tab(&mut self, id: TabId, path: &Path, requested: &Path, retained: bool, markdown_source: bool) -> Tab {
        let pane = self.state.focused;
        let mut tab = match self.state.tabs.iter().find(|t| t.read_only_side().is_none() && t.pane != pane && t.source == path && t.loaded && t.retrieved.is_none()) {
            Some(twin) => twin.duplicate(id, pane),
            None => {
                let mut tab = Tab::new(id, path.to_path_buf(), retained);
                tab.pane = pane;
                tab.markdown_source = markdown_source;
                tab
            }
        };
        tab.retained = retained;
        tab.display = requested.to_path_buf();
        tab
    }

    fn is_shown(&self, id: TabId) -> bool {
        self.state.active == Some(id) || self.state.other == Some(id)
    }

    /// The shown tabs whose document is `version`.
    fn shown_mut(&mut self, version: u64, buffer: Option<crate::text::BufferId>) -> impl Iterator<Item = &mut Tab> {
        let (active, other) = (self.state.active, self.state.other);
        let sources = &self.state.sources.buffers;
        self.state.tabs.iter_mut().filter(move |t| (Some(t.id) == active || Some(t.id) == other)
            && buffer.is_none_or(|buffer| t.buffer == Some(buffer)) && t.buffer.and_then(|buffer| sources.get(&buffer)).and_then(|entry| entry.snapshot.as_ref()).is_some_and(|snapshot| snapshot.key().version == version))
    }

    /// Record that shown tab `id` shows `version`, so work on it is wanted.
    fn mark_shown(&self, id: TabId, version: u64) {
        if self.state.active == Some(id) {
            self.current.store(version, Ordering::Relaxed);
        }
        if self.state.other == Some(id) {
            self.other_current.store(version, Ordering::Relaxed);
        }
    }

    /// Work on `version` is wanted while either pane shows it.
    #[cfg(test)]
    fn wanted(&self, version: u64) -> impl Fn() -> bool + Send + Clone + 'static {
        let (current, other) = (self.current.clone(), self.other_current.clone());
        move || current.load(Ordering::Relaxed) == version || other.load(Ordering::Relaxed) == version
    }

    /// The other pane's shown tab: decorated when in memory, else read once nothing else is loading.
    fn show_other(&mut self) {
        let Some(id) = self.state.other else {
            self.other_current.store(0, Ordering::Relaxed);
            return;
        };
        match self.state.source(id) {
            Some(doc) => {
                self.other_current.store(doc.key().version, Ordering::Relaxed);
                self.decorate(id);
            }
            None => self.load_other(),
        }
    }

    /// Read the other pane's shown tab when it has no content and no load is in flight (one load at a time: the
    /// focused pane's goes first, this one follows it).
    fn load_other(&mut self) {
        let Some(id) = self.state.other.filter(|_| self.pending.is_none()) else { return };
        if self.state.tabs.iter().any(|t| t.id == id && !t.loaded && t.is_file()) {
            self.load(id, false);
        }
    }

    /// Give keys and commands to pane `pane`: the panes' shown tabs trade roles, both stay in memory. `false` when
    /// nothing changed.
    fn focus_pane(&mut self, pane: u8) -> bool {
        if pane == self.state.focused || pane > 1 || self.state.settings.split.is_none() {
            return false;
        }
        if self.state.asking.take().is_some() {
            self.state.semantics.cancel(); // a question about the pane left is not answered in the other
        }
        self.open_seq += 1;
        std::mem::swap(&mut self.state.active, &mut self.state.other);
        let left = self.current.swap(self.other_current.load(Ordering::Relaxed), Ordering::Relaxed);
        self.other_current.store(left, Ordering::Relaxed);
        self.state.focused = pane;
        self.state.messages.clear();
        if let Some(id) = self.state.active {
            self.activate(id); // reads it when it has no content yet
        }
        self.load_other();
        true
    }

    fn move_tab(&mut self, id: TabId, pane: u8, index: usize) -> Effect {
        let Some(from) = self.state.tabs.iter().find(|t| t.id == id).map(|t| t.pane) else { return Effect::default() };
        if pane > 1 || (pane == 1 && self.state.settings.split.is_none()) {
            return Effect::default();
        }
        if from != pane {
            // It moves as what its pane shows.
            self.focus_pane(from);
            if self.state.active != Some(id) {
                self.activate(id);
            }
            let source = self.state.tabs.iter().find(|t| t.id == id).map(|t| t.source.clone());
            if let Some(twin) = self.state.tabs.iter().find(|t| t.pane == pane && Some(&t.source) == source.as_ref()).map(|t| t.id) {
                // That pane has this source already: its tab is shown there instead.
                self.release(id);
                self.remove_tab(id, false);
                self.focus_pane(pane);
                self.activate(twin);
                return self.left_pane(from);
            }
        }
        let Some(i) = self.state.tabs.iter().position(|t| t.id == id) else { return Effect::default() };
        let mut tab = self.state.tabs.remove(i);
        tab.pane = pane;
        let places: Vec<usize> = self.state.tabs.iter().enumerate().filter(|(_, t)| t.pane == pane).map(|(i, _)| i).collect();
        let at = places.get(index).copied().unwrap_or_else(|| places.last().map_or(self.state.tabs.len(), |l| l + 1));
        self.state.tabs.insert(at, tab);
        if from != pane {
            // Its old pane shows its nearest tab; its new pane shows it, focused; what that pane showed is released.
            let left = self.nearest(from, i);
            let replaced = self.state.other.replace(id);
            self.state.active = None;
            if let Some(old) = replaced {
                self.release(old);
            }
            self.state.other = left;
            self.state.active = Some(id);
            self.state.focused = pane;
            let version = self.state.source(id).map_or(0, |s| s.key().version);
            self.current.store(version, Ordering::Relaxed);
            self.activate(id);
            self.show_other();
            return self.left_pane(from);
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// A decoration setting changed: what tabs hold of `kind` goes (a hint kind turned off or on: all hints are asked
    /// again with the new kinds), work in flight is dropped, and turning it on says when the server cannot.
    fn decorations_changed(&mut self, kind: Decor, on: bool) -> Effect {
        self.save_settings();
        self.decor_generation[kind as usize] += 1;
        self.state.semantics.forget(kind);
        for t in &mut self.state.tabs {
            match kind {
                Decor::Hints => {
                    t.hints = None;
                    t.set_top(t.top_line, 0); // wrapped rows change
                }
                Decor::Tokens => { t.tokens = None; t.held_tokens = None; }
            }
        }
        if on && let Some(name) = self.state.current_source().and_then(|d| self.state.semantics.lacks_source(d.source(), kind)) {
            self.state.messages.push(match kind {
                Decor::Hints => format!("No inlay hints from {name}"),
                Decor::Tokens => format!("No semantic tokens from {name}"),
            });
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// The preset and overrides menus and key dispatch share.
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// The keys a menu shows for `id`: its keymap chords, or the fixed editing key adapters map as text input.
    pub fn key_hint(&self, id: CommandId) -> Option<String> {
        let hint = self.keymap.hint(id).or_else(|| id.input_hint().map(str::to_owned))?;
        Some(if self.mac_shortcuts { keymap::mac_spelling(&hint) } else { hint })
    }

    /// The command a key runs in the find widget's `row` while the widget has the keys (before the keymap).
    pub fn find_field_command(&self, row: crate::find::FindRow, press: &keymap::KeyPress) -> Option<CommandId> {
        crate::find::field_command(self.keymap.preset(), row, press)
    }

    /// A find widget control's tooltip: its name, every key that runs it here (the widget's own keys, then the
    /// keymap's, as this platform spells them), and why it cannot run now: `Next Match (Enter, F3)`.
    pub fn find_tooltip(&self, id: CommandId) -> String { self.find_tooltip_for(id, false) }

    /// The tooltip as a terminal shows it: without the chords terminals do not deliver (Ctrl+H, Ctrl+Alt+Shift+J).
    pub fn find_terminal_tooltip(&self, id: CommandId) -> String { self.find_tooltip_for(id, true) }

    /// What Stop or Rerun shown with `on` does, its keys, and why it cannot now; [`Self::find_tooltip`] for every other command.
    pub fn tooltip_on(&self, id: CommandId, on: &On) -> String { self.tooltip_on_for(id, on, false) }

    /// The same as a terminal shows it (see [`Self::find_terminal_tooltip`]).
    pub fn terminal_tooltip_on(&self, id: CommandId, on: &On) -> String { self.tooltip_on_for(id, on, true) }

    fn tooltip_on_for(&self, id: CommandId, on: &On, terminal: bool) -> String {
        if !matches!(id, CommandId::StopLaunch | CommandId::Relaunch) { return self.find_tooltip_for(id, terminal) }
        let tip = self.tooltip_name(id, terminal);
        match self.disabled_on(id, on) { Some(why) => format!("{tip} — {why}"), None => tip }
    }

    /// What a button of `panel`'s heading does, its keys, and why it cannot now.
    pub fn panel_tooltip(&self, panel: crate::terminal::Panel, id: CommandId) -> String {
        let tip = self.tooltip_name(id, false);
        match self.panel_disabled(panel, id) { Some(why) => format!("{tip} — {why}"), None => tip }
    }

    /// A command's name and its keys.
    fn tooltip_name(&self, id: CommandId, terminal: bool) -> String {
        let name = match id {
            CommandId::MatchCase => "Match Case",
            CommandId::WholeWord => "Whole Word",
            CommandId::RegularExpression => "Regular Expression",
            CommandId::FindInSelection => "Find in Selection",
            CommandId::PreserveCase => "Preserve Case",
            CommandId::CloseFind => "Close",
            CommandId::FindToEditor => "Back to Editor",
            _ => id.label(),
        };
        let mut keys: Vec<String> = crate::find::field_keys(self.keymap.preset()).filter(|(key, _, _)| *key == id)
            .flat_map(|(_, _, keys)| keys.iter().map(|k| (*k).to_owned())).collect();
        for chord in self.keymap.chords(id).iter().filter(|c| !(terminal && c.terminal_blocked())) {
            let label = chord.label();
            if !keys.contains(&label) { keys.push(label); }
        }
        let keys: Vec<String> = keys.into_iter().map(|k| if self.mac_shortcuts { keymap::mac_spelling(&k) } else { k }).collect();
        if keys.is_empty() { name.to_owned() } else { format!("{name} ({})", keys.join(", ")) }
    }

    fn find_tooltip_for(&self, id: CommandId, terminal: bool) -> String {
        let mut tip = self.tooltip_name(id, terminal);
        // Close names the other way out too: back to the text with the matches kept.
        if id == CommandId::CloseFind && self.disabled(id).is_none() {
            tip = format!("{tip} · {}", self.find_tooltip_for(CommandId::FindToEditor, terminal));
        }
        if let Some(why) = self.disabled(id) { tip = format!("{tip} — {why}"); }
        // Resume goes on to them, one by one.
        if id == CommandId::Resume {
            let more = self.state.debug().map_or(0, |d| d.debugger.waiting().len());
            if more > 0 { tip.push_str(&format!(" · {}", run_debug::more_stopped(more))) }
        }
        tip
    }

    /// Spell shortcut labels as macOS does (`Cmd+Opt+L`): the desktop adapter on macOS, where the Command key is the
    /// primary modifier. Terminals keep `Ctrl`: they receive Control, never Command.
    pub fn set_mac_shortcuts(&mut self, on: bool) { self.mac_shortcuts = on; }

    /// The platform's primary modifier as labels spell it.
    pub fn primary_modifier(&self) -> &'static str { if self.mac_shortcuts { "Cmd" } else { "Ctrl" } }

    /// The welcome screen's tip, with the project-tab keys as this keymap and platform spell them.
    pub fn welcome_tip(&self) -> String {
        if self.state.plain() { return String::new(); }
        crate::start::tip(self.key_hint(CommandId::NextProjectTab).as_deref(), self.key_hint(CommandId::PreviousProjectTab).as_deref())
    }

    /// The recent projects Open Recent Project lists for `query`, with the branches last read for them.
    pub fn recent_projects(&self, query: &str) -> Vec<crate::start::RecentProject> {
        let branches = &self.state.recent_branches;
        crate::start::recent_projects(&self.state.recent, query, crate::start::home().as_deref(), |p| branches.get(p).cloned())
    }

    /// Read the recent projects' git branches off the UI thread (they arrive as [`Completion::RecentBranches`]).
    pub(crate) fn refresh_recent_branches(&mut self) {
        let (roots, tx) = (self.state.recent.clone(), self.tx.clone());
        if roots.is_empty() { return; }
        self.jobs.submit(Priority::Background, move || {
            let found = roots.into_iter().map(|root| { let branch = crate::start::git_branch(&root); (root, branch) }).collect();
            let _ = tx.send_blocking(Completion::RecentBranches(found));
        });
    }

    /// The command this key press runs under the current keymap, if any; none for a command the host hides.
    pub fn key_command(&self, press: &keymap::KeyPress) -> Option<CommandId> {
        self.keymap.command(press).filter(|&id| !self.state.hidden(id))
    }

    fn set_keymap_preset(&mut self, preset: KeymapPreset) -> Effect {
        if preset == self.state.settings.keymap {
            return Effect::default();
        }
        self.state.settings.keymap = preset;
        self.keymap = self.keymap.with_preset(preset);
        self.save_settings();
        // A preset change can leave an overridden command holding a chord the new preset gives another command:
        // say so instead of letting the displaced action look bound.
        let mut lost: Vec<String> = Vec::new();
        for id in CommandId::ALL {
            for (chord, winner) in self.keymap.shadowed(id) {
                lost.push(format!("{} now runs {}; {} stays in the menus", chord.label(), winner.label(), id.label()));
            }
        }
        let mut message = format!("Keymap: {} (your overrides are kept)", preset.label());
        if !lost.is_empty() {
            message.push_str(". ");
            message.push_str(&lost.join(". "));
        }
        self.state.messages.push(message);
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn set_keybinding(&mut self, command: CommandId, chord: &str) -> Effect {
        let Some(parsed) = keymap::Chord::parse(chord) else {
            self.state.messages.push(format!("{}: a shortcut needs Ctrl, Alt or a function key (Shift may be added)", command.label()));
            return Effect { repaint: true, copy: None, ..Effect::default() };
        };
        match self.keymap.bind(command, parsed.clone()) {
            Err(keymap::BindError::TakenBy(owner)) => self.state.messages.push(format!(
                "{} already runs {}; reset that shortcut before giving it to {}",
                parsed.label(),
                owner.label(),
                command.label()
            )),
            Err(keymap::BindError::Invalid) => self.state.messages.push(format!("{}: that key cannot be a shortcut", command.label())),
            Ok(keymap) => {
                self.keymap = keymap;
                self.store_keybindings();
                self.state.messages.push(format!("{}: {}", command.label(), parsed.label()));
            }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn reset_keybinding(&mut self, command: CommandId) -> Effect {
        if !self.keymap.overridden(command) {
            return Effect::default();
        }
        self.keymap = self.keymap.reset(command);
        self.store_keybindings();
        let restored = self.keymap.labels(command).unwrap_or_else(|| "no shortcut; it stays in the menus".to_string());
        self.state.messages.push(format!("{}: {restored} ({})", command.label(), self.keymap.preset().label()));
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn reset_keymap(&mut self) -> Effect {
        if self.keymap.overrides().is_empty() {
            return Effect::default();
        }
        let preset = self.keymap.preset();
        self.keymap = Keymap::new(preset, Default::default());
        self.store_keybindings();
        self.state.messages.push(format!("Every shortcut follows the {} keymap again", preset.label()));
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Remember the keymap's overrides with the other settings, by command slug.
    fn store_keybindings(&mut self) {
        self.state.settings.keybindings = self.keymap.overrides_for_settings();
        self.save_settings();
    }

    fn set_project_preferences(&mut self, change: impl FnOnce(&mut ProjectPreferences)) -> Effect {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_owned()) else { return Effect::default() };
        let projects = &mut self.state.settings.projects;
        let mut preferences = projects.remove(&root).unwrap_or_default();
        change(&mut preferences);
        if preferences != ProjectPreferences::default() { projects.insert(root, preferences); }
        self.save_settings();
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Record this file's SQL dialect (`None`: follow the project default). Choosing one only writes the settings
    /// file; it opens no database and starts no process.
    fn set_sql_dialect(&mut self, dialect: Option<crate::sql_dialect::Dialect>) -> Effect {
        use crate::sql_dialect::Dialect;
        let Some(tab) = self.state.active().filter(|t| t.is_file()) else { return Effect::default() };
        let (path, name) = (tab.source.clone(), tab.title());
        let before = self.state.settings.sql_dialects.get(&path).copied();
        if before == dialect { return Effect::default(); }
        match dialect {
            Some(dialect) => { self.state.settings.sql_dialects.insert(path, dialect); }
            None => { self.state.settings.sql_dialects.remove(&path); }
        }
        self.sql_generation += 1;
        self.sql_context_changed();
        self.save_settings();
        let said = match dialect {
            Some(Dialect::PostgreSql) => "PostgreSQL",
            Some(Dialect::DuckDb) => "DuckDB",
            Some(Dialect::Sqlite) => "SQLite",
            None => "follows the project default",
        };
        self.state.messages.push(format!("SQL dialect for {name}: {said}"));
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Record the open project's SQL dialect default (`None`: unset).
    fn set_project_sql_dialect(&mut self, dialect: Option<crate::sql_dialect::Dialect>) -> Effect {
        let Some(before) = self.state.project_preferences().map(|p| p.sql_dialect) else { return Effect::default() };
        if before == dialect { return Effect::default(); }
        let effect = self.set_project_preferences(|p| p.sql_dialect = dialect);
        self.sql_generation += 1;
        self.sql_context_changed();
        let said = dialect.map_or("not set: Lenz does not assume PostgreSQL", |d| d.label());
        self.state.messages.push(format!("SQL dialect for this project: {said}"));
        effect
    }

    fn save_settings(&mut self) {
        let (mut settings, file) = (self.state.settings.clone(), self.settings_file.clone());
        if let Some(comparison) = &self.state.comparison { settings.split = comparison.before.split; }
        self.settings_seq += 1;
        let (seq, saves) = (self.settings_seq, self.settings_saves.clone());
        self.jobs.submit(Priority::Background, move || {
            // Two quick changes save from two workers: the newer one wins.
            let mut written = saves.lock().unwrap_or_else(|e| e.into_inner());
            if *written < seq {
                save_json(&file, &settings);
                *written = seq;
            }
        });
    }

    /// Note a load of `path`, and wake once [`LOADING_QUIET`] has passed, when a still running load gets named.
    pub(crate) fn start_loading(&mut self, path: PathBuf) {
        self.state.loading = Some(path);
        self.state.loading_since = Some(self.state.semantics.now());
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new().name("reader-loading".into()).spawn(move || {
            std::thread::sleep(LOADING_QUIET);
            let _ = tx.send_blocking(Completion::Semantic(semantics::Event::Quiet));
        });
    }

    /// Read and decode tab `id`'s source off the UI thread; a load superseded before it starts reads nothing.
    fn load(&mut self, id: TabId, reload: bool) {
        let Some(path) = self.state.tabs.iter().find(|t| t.id == id && !t.is_canvas()).map(|t| t.source.clone()) else { return };
        if let Some(location) = crate::archive::Location::from_uri(&path) { self.load_archive_entry(id, reload, location); return; }
        let request = self.next_request();
        self.pending = Some((id, reload));
        self.reload_source = reload.then(|| self.state.source(id).map(|source| SemanticSource::new(source))).flatten();
        self.start_loading(path.clone());
        let (latest, versions, tx) = (self.latest.clone(), self.versions.clone(), self.tx.clone());
        self.jobs.submit(Priority::Visible, move || {
            if latest.load(Ordering::Relaxed) != request {
                return;
            }
            let result = match read(&path) {
                Ok((stamp, bytes)) => {
                    let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                    Ok((Some(stamp), Arc::new(decode_read(path.clone(), version, &bytes)), Some(bytes.target.canonical.clone())))
                }
                Err(ReadError::Unstable) => Err("it kept changing while being read; try Reload".to_string()),
                Err(ReadError::Failed(e)) => Err(e),
            };
            let _ = tx.send_blocking(Completion::Loaded { request, tab: id, path, result });
        });
    }

    fn show(&mut self, id: TabId, doc: Arc<Document>, stamp: Option<Stamp>, reload: bool) {
        let Some(t) = self.tab_mut(id) else { return };
        t.loaded = true;
        t.language = Some(doc.language());
        self.admit_current(id, &doc, stamp);
        let Some(snapshot) = self.state.source(id).cloned() else { return };
        self.show_snapshot(id, snapshot, stamp, reload);
    }

    fn show_snapshot(&mut self, id: TabId, snapshot: Arc<crate::text::TextSnapshot>, stamp: Option<Stamp>, reload: bool) {
        self.show_snapshot_text(id, snapshot, stamp, reload);
        self.refresh_hierarchy(Some(id));
    }

    fn show_snapshot_text(&mut self, id: TabId, snapshot: Arc<crate::text::TextSnapshot>, stamp: Option<Stamp>, reload: bool) {
        let buffer = snapshot.key().buffer;
        let retained = !reload && self.state.sources.buffers.get(&buffer).is_some_and(CurrentSource::pinned);
        // Another split may still own this version's delivered analysis. The scheduler
        // deduplicates those requests, so restoring a view must reuse the current result.
        let peer = self.state.tabs.iter().find(|tab| tab.id != id && tab.loaded && tab.buffer == Some(buffer));
        let syntax = peer.filter(|tab| tab.parsed_source.as_ref().is_some_and(|source| source.matches(&snapshot)))
            .map(|tab| (tab.highlights.clone(), tab.parsed_source.clone(), tab.folds.clone(), tab.declarations.clone(), tab.tests.clone()));
        let semantic = peer.filter(|tab| tab.decor_source.as_ref().is_some_and(|source| source.matches(&snapshot)))
            .map(|tab| (tab.hints.clone(), tab.decor_source.clone(), tab.tokens.clone()));
        if let Some(entry) = self.state.sources.buffers.get_mut(&buffer) { entry.snapshot = Some(snapshot.clone()); }
        let token = self.next_refresh();
        let Some(t) = self.tab_mut(id) else { return };
        t.loaded = true;
        t.buffer = Some(buffer);
        t.refresh = token;
        if !retained {
            t.stale_on_disk = false;
            t.changing = 0;
            t.stamp = stamp;
            t.unavailable = None;
        }
        t.language = Some(snapshot.language());
        t.new_content();
        // Tests of another text (a reload) would sit on the wrong lines until the parse: dropped unless current.
        if t.tests.as_ref().is_some_and(|tests| tests.version() != snapshot.key().version) { t.tests = None; }
        if t.hierarchy.as_ref().is_some_and(|h| h.version != snapshot.key().version) { t.hierarchy = None; }
        if let Some((highlights, source, folds, declarations, tests)) = syntax {
            t.highlights = highlights; t.parsed_source = source; t.folds = folds; t.declarations = declarations; t.tests = tests;
        }
        if let Some((hints, source, tokens)) = semantic {
            t.hints = hints; t.decor_source = source; t.tokens = tokens;
        }
        let clamped = t.selection().map(|s| Selection { anchor: snapshot.floor_char_boundary(s.anchor), head: snapshot.floor_char_boundary(s.head) });
        t.place_selection(clamped);
        t.top_line = t.top_line.min(snapshot.line_count() - 1);
        if let Some(at) = t.restore.take().filter(|_| !reload) { t.restore_to(&at, &snapshot); }
        let source = t.source.clone();
        if self.is_shown(id) { self.mark_shown(id, snapshot.key().version); self.decorate(id); }
        if self.state.places.has_marks(&source) && Arc::make_mut(&mut self.state.places).relocate(&source, &snapshot) { self.places_changed(); }
        if self.state.breakpoints.has(&source) && self.state.breakpoints.relocate(&source, &snapshot) { self.breakpoints_changed(std::slice::from_ref(&source)); }
        self.apply_pending_goto();
        if let Some(text) = self.tab_mut(id).and_then(|t| t.find.as_ref()).map(|f| f.query.clone()) { self.find_in(id, text, true); }
        self.annotate(id);
    }

    fn fail_blame_analysis(&mut self) -> bool {
        let failed: Vec<_> = self.state.tabs.iter().filter(|tab| tab.blame.as_ref().is_some_and(|blame| !blame.done))
            .filter_map(|tab| self.state.source(tab.id).and_then(|snapshot| self.analysis.source_failure(snapshot, self.project_generation.load(Ordering::Relaxed)))
                .map(|error| (tab.id, error))).collect();
        let changed = !failed.is_empty();
        for (tab, error) in failed { if let Some(blame) = self.tab_mut(tab).and_then(|tab| tab.blame.as_mut()) { blame.fail(error.into()); } }
        changed
    }

    /// Any path/disk rebind invalidates attribution even when the draft's byte version is unchanged.
    fn refresh_blame(&mut self) {
        let changed: Vec<_> = self.state.tabs.iter().filter(|t| t.blame.as_ref().is_some_and(|b|
            self.state.source(t.id).is_some_and(|snapshot| !b.of(t.stamp, snapshot) || !b.done && b.project != self.project_generation.load(Ordering::Relaxed)))).map(|t| t.id).collect();
        for id in changed { self.annotate(id); }
    }

    /// Blames tab `id` when its annotations are on and are not of its content as it is (new, changed or reloaded).
    fn annotate(&mut self, id: TabId) {
        self.blame_requests += 1;
        let request = self.blame_requests;
        let Some(doc) = self.state.source(id).cloned() else { return };
        let project = self.project_generation.load(Ordering::Relaxed);
        let Some(t) = self.tab_mut(id) else { return };
        let file = t.is_file();
        let Some(b) = t.blame.as_mut() else { return };
        if b.of(t.stamp, &doc) && (b.done || b.project == project) || !file {
            return;
        }
        let file = t.canonical.clone().unwrap_or_else(|| t.source.clone());
        b.project = project;
        let work = b.start(id, file, t.stamp, &doc, request);
        if self.state.commit.as_ref().is_some_and(|popup| popup.tab == id) { self.state.commit = None; }
        let loaded = self.state.sources.buffers[&doc.key().buffer].document.clone();
        let input = crate::analysis::Input::new(doc, loaded, self.project_generation.load(Ordering::Relaxed), self.is_shown(id));
        if !self.analysis.request(input, crate::analysis::Consumer::Blame(id), request, Priority::Background, work)
            && let Some(b) = self.tab_mut(id).and_then(|t| t.blame.as_mut()) { b.fail("Background work is busy; retry annotations".into()); }
    }

    /// Work derived from the active document: syntax spans, and a Markdown file's preview.
    fn decorate(&mut self, tab: TabId) {
        self.highlight(tab);
        self.render(tab);
    }

    /// The active Markdown document's preview, made off the UI thread (what the user waits to see), then its local
    /// images: files inside the browsing root, or beside the document when it is outside the root.
    fn render(&mut self, tab: TabId) {
        if !self.is_shown(tab) || !self.state.tabs.iter().any(|t| t.id == tab && !t.markdown_source && t.preview.is_none()) { return; }
        let Some(view) = self.state.view(tab) else { return };
        let snapshot = view.snapshot().clone();
        if snapshot.language() != Some(Language::Markdown) { return; }
        let root = match self.state.project.as_ref().map(|p| p.root()).filter(|r| snapshot.source().starts_with(r)) {
            Some(root) => root.to_path_buf(),
            None => snapshot.source().parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let file = snapshot.source().to_path_buf();
        // An edited version shows the images the last preview decoded without reading them again.
        let reuse = view.tab().held.as_ref().map_or_else(Default::default, |held| crate::markdown::decoded(&held.preview));
        let loaded = self.state.sources.buffers[&snapshot.key().buffer].document.clone();
        let input = crate::analysis::Input::new(snapshot, loaded, self.project_generation.load(Ordering::Relaxed), true);
        let (renders, render) = (self.renders.clone(), self.renders.load(Ordering::Relaxed));
        self.render_seq += 1;
        self.analysis.request(input, crate::analysis::Consumer::Markdown, self.render_seq, Priority::Visible, move |source, lease| {
            let version = source.version();
            let current = lease.cancellation();
            let wanted = move || current() && renders.load(Ordering::Relaxed) == render;
            if !wanted() {
                return;
            }
            let mut preview = crate::markdown::render(source.text().clone(), wanted.clone());
            // Every image already decoded for the last preview: shown with the text at once.
            let complete = match preview.as_mut() {
                Ok(p) => crate::markdown::reused(&p.doc, &reuse).map(|images| p.images = Some(images)).is_some(),
                Err(_) => false,
            };
            let doc = preview.as_ref().ok().filter(|_| !complete).map(|p| p.doc.clone());
            if !wanted() || !lease.send(Completion::Rendered { version, preview }) {
                return;
            }
            if let Some(doc) = doc {
                let images = crate::markdown::images(&doc, &file, &root, &reuse, &wanted);
                if wanted() {
                    lease.send(Completion::PreviewImages { version, doc, images });
                }
            }
        });
    }

    /// Colour the previewed snapshot off the UI thread, once per snapshot however often the selection moves in it; a
    /// parse for a snapshot no longer previewed stops.
    fn highlight_preview(&mut self) {
        let wanted = self.state.results.as_ref().and_then(|r| r.preview.as_ref()).filter(|p| p.highlights.is_none());
        let Some((doc, lang)) = wanted.and_then(|p| Some((p.doc.clone(), p.doc.language().filter(|_| !p.doc.is_large())?))) else {
            if self.preview_parsing.take().is_some() {
                self.preview_parse.fetch_add(1, Ordering::Relaxed);
            }
            return;
        };
        let version = doc.version();
        if self.preview_parsing.is_some_and(|(v, _)| v == version) {
            return; // already being parsed
        }
        let request = self.preview_parse.fetch_add(1, Ordering::Relaxed) + 1;
        self.preview_parsing = Some((version, request));
        let (latest, tx) = (self.preview_parse.clone(), self.tx.clone());
        self.jobs.submit(Priority::Visible, move || {
            if latest.load(Ordering::Relaxed) != request {
                return;
            }
            let current = latest.clone();
            let parsed = highlight::parse_while(lang, doc.text().clone(), move || current.load(Ordering::Relaxed) == request);
            let _ = tx.send_blocking(Completion::PreviewHighlighted { request, version, parsed });
        });
    }

    /// Begin an expansion of tab `id`'s selection `from` through `steps`, taking the first.
    fn start_expansion(&mut self, id: TabId, version: u64, from: Selection, steps: Vec<std::ops::Range<usize>>, reveal: bool) -> Effect {
        let Some(doc) = self.state.source(id).cloned() else { return Effect::default() };
        let Some(t) = self.tab_mut(id) else { return Effect::default() };
        let mut e = crate::expand::Expansion { version, origin: from, steps, at: 0 };
        let next = e.extend();
        t.expansion = Some(e);
        match next {
            Some(s) => {
                t.place_selection(Some(s));
                if reveal {
                    t.show_head(&doc);
                }
                Effect { repaint: true, copy: None, ..Effect::default() }
            }
            None => Effect::default(),
        }
    }

    /// After a declarations setting changed: save, and parse the shown tabs again where declarations are now wanted
    /// but their parse had none (spans and folds come back with them).
    fn settings_changed_declarations(&mut self) -> Effect {
        self.save_settings();
        if self.state.wants_declarations() {
            let shown = [self.state.active, self.state.other];
            let tabs: Vec<_> = self.state.tabs.iter().filter(|t| shown.contains(&Some(t.id)) && t.highlights.is_some() && t.declarations.is_none())
                .filter(|t| self.state.source(t.id).is_some_and(|s| s.language().is_some_and(highlight::has_declarations))).map(|t| t.id).collect();
            for id in tabs { if let Some(t) = self.tab_mut(id) { t.highlights = None; } self.highlight(id); }
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn highlight(&mut self, tab: TabId) {
        if !self.is_shown(tab) || self.state.tabs.iter().any(|t| t.id == tab && t.highlights.is_some()) { return; }
        let Some(view) = self.state.view(tab) else { return };
        let snapshot = view.snapshot().clone();
        let large = snapshot.is_large();
        if let Some(lang) = snapshot.language().filter(|_| !large) {
            let loaded = self.state.sources.buffers[&snapshot.key().buffer].document.clone();
        let input = crate::analysis::Input::new(snapshot, loaded, self.project_generation.load(Ordering::Relaxed), true);
            let declarations = self.state.wants_declarations() && highlight::has_declarations(lang);
            let shell_setting = (lang == Language::Bash).then(|| self.state.syntax_shell_setting()).flatten();
            // A dbt project's folder is looked for up to the opened one.
            let dbt = matches!(lang, Language::Sql | Language::Yaml | Language::Python).then(|| self.state.project.as_ref().map(|p| p.root().to_owned())).flatten();
            self.analysis.request(input, crate::analysis::Consumer::Syntax, u64::from(declarations), Priority::Background, move |doc, lease| {
                let version = doc.version();
                // Only test files pay for the walk; ordinary sources get no run controls.
                let tests = highlight::has_tests(lang) && doc.source().to_str().is_some_and(crate::run_config::test_path);
                let want = highlight::Want { folds: true, declarations, tests };
                let (parsed, folds, declarations, tests, problems) = highlight::parse_with(lang, doc.text().clone(), want, lease.cancellation()).map_or((None, None, None, None, None), |s| {
                    let problems = s.errors.filter(|_| diagnostics_work::syntax_supported(&doc, shell_setting.as_deref())).map(|errors| Arc::new(diagnostics_work::syntax_diagnostics(&doc, errors)));
                    (Some(s.parsed), s.folds, s.declarations, s.tests, problems)
                });
                let tests = tests.or_else(|| crate::dbt::items::of_file(doc.source(), Some(dbt.as_deref()?), || doc.text().to_string()));
                lease.send(Completion::Highlighted { version, parsed, folds, declarations, tests, problems });
            });
        }
    }
}

impl Session {
    /// Ends the session as an interruption after the last debounce would: what was already due reaches the disk,
    /// and nothing a clean exit adds (the final workspace checkpoint, the shown file's last place) is written.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn interrupt_for_test(mut self) {
        self.recovery.flush();
        let _ = self.places_saver.flush().recv_timeout(std::time::Duration::from_secs(5));
        self.interrupted = true;
    }

    fn save_at_exit(&mut self) {
        // Places made before the project's file was read: read it now and save them over it (here wins). When it
        // cannot be read, nothing is written.
        if let Some(root) = self.state.project.as_ref().filter(|_| self.places_file.is_none()).map(|p| p.root().to_owned()) {
            let (file, from) = crate::places::files_for(&self.places_dir, &root);
            if let Ok(saved) = crate::places::read(&from, &root) {
                self.apply_places(file, &from, saved);
                self.places_changed();
            }
        }
        self.checkpoint_workspace();
        // Their jobs may still wait for a worker, and are not run any more.
        save_recent(&self.recent_file, &self.state.recent, self.recent_seq, &self.recent_saves);
        save_recent(&self.recent_alone_file, &self.state.recent_alone, self.recent_alone_seq, &self.recent_alone_saves);
        // The shown file is left at exit; the saver (a field) drops after this body and writes it.
        if let Some(id) = self.state.active {
            self.release(id);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.terminal_release_all();
        self.cancel_explorer_copy();
        self.file_clipboard.cancel();
        self.installs.stop();
        self.dbt.runs.close();
        if !self.interrupted { self.save_at_exit(); }
        // Before the job pool joins its workers: a worker blocked sending into a full channel returns, and running
        // scans and rankings stop.
        self.current.store(0, Ordering::Relaxed);
        self.other_current.store(0, Ordering::Relaxed);
        self.renders.fetch_add(1, Ordering::Relaxed);
        self.analysis.close();
        self.layouts.cancel_all();
        self.projections.cancel_all();
        self.rx.close();
        // A debugger's adapter goes with its connection, which may wait here: its reader keeps the channel until then.
        while self.rx.try_recv().is_ok() {}
        self.navigation_latest.fetch_add(1, Ordering::Relaxed);
        self.branches_requests.fetch_add(1, Ordering::Relaxed);
        self.root_generation.fetch_add(1, Ordering::Relaxed);
        self.git_status_requests.fetch_add(1, Ordering::Relaxed);
        self.query_latest.fetch_add(1, Ordering::Relaxed);
        self.latest.fetch_add(1, Ordering::Relaxed);
        self.search_latest.fetch_add(1, Ordering::Relaxed);
        self.preview_parse.store(u64::MAX, Ordering::Relaxed);
        self.expand_latest.store(u64::MAX, Ordering::Relaxed);
        self.project_generation.fetch_add(1, Ordering::Relaxed);
        self.analysis.finish_submitted_writes();
    }
}

/// What Language Server Status and Server Details say for an environment file (never any of its text).
pub const ENV_FILE_DETAILS: &str = "Environment file: its keys and values are edited as literal text. Lenz sends it to no language server, checker or formatter, never expands, substitutes or runs anything in it (`$VAR`, `${VAR}`, `$(…)` and backticks stay text), keeps it out of the saved declaration index, and its bookmarks and recent places keep only line numbers. An unsaved draft is kept in Lenz's private recovery folder until it is saved or discarded. Syntax highlighting and text search remain available.";

/// `$XDG_CACHE_HOME`, else `~/.cache`; relative values are ignored.
fn xdg_cache() -> PathBuf {
    let home = lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/dev/null"));
    lenz_content::dirs::xdg("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".cache"))
}

/// Lenz Code's folder under `base`. As Lenz Reader it was `lenz-reader`: the first run moves that folder to the new
/// name unless the new one exists; one that cannot be moved stays in use, so no setting is lost.
fn code_folder(base: &Path) -> PathBuf {
    let (new, old) = (base.join("lenz-code"), base.join("lenz-reader"));
    if !new.exists() && old.is_dir() {
        match std::fs::rename(&old, &new) {
            Ok(()) => repoint(&new, &old, &new),
            // A second instance starting at the same moment finds the folder already moved.
            Err(_) if !new.exists() => return old,
            Err(_) => {}
        }
    }
    new
}

/// Paths saved inside a moved folder (managed language servers in providers.json, scratch files of restored tabs)
/// still name the old folder: point them at the new one. Files that cannot be read or written keep their text.
fn repoint(dir: &Path, old: &Path, new: &Path) {
    let quoted = |p: &Path| serde_json::to_string(&format!("{}/", p.display())).ok().and_then(|q| q.strip_suffix('"').map(str::to_owned));
    let (Some(from), Some(to)) = (quoted(old), quoted(new)) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            repoint(&path, old, new);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "json") {
            // Saved state is small; anything larger than 4 MiB is not Lenz Code's and is left alone.
            let Some(text) = entry.metadata().ok().filter(|m| m.len() <= 4 << 20).and_then(|_| std::fs::read_to_string(&path).ok()) else { continue };
            if text.contains(&from) {
                // Private like provider settings, keeping the file's own permissions.
                let _ = semantics::provider::write_private(&path, text.replace(&from, &to).as_bytes(), || Ok(()));
            }
        }
    }
}

/// `$XDG_CONFIG_HOME`, else `~/.config`; relative values are ignored.
fn xdg_config() -> PathBuf {
    let home = lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/dev/null"));
    lenz_content::dirs::xdg("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"))
}

/// `$XDG_STATE_HOME`, else `~/.local/state`; relative values are ignored, as Lenz does.
fn xdg_state() -> PathBuf {
    let home = lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/dev/null"));
    lenz_content::dirs::xdg("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".local/state"))
}

/// Recent roots (or files opened without one) from `file`: a JSON array of paths, at most 64 KiB; anything else is no history.
fn read_recent(file: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = lenz_content::theme::read_bounded(file) else { return Vec::new() };
    let paths: Vec<PathBuf> = serde_json::from_slice(&bytes).unwrap_or_default();
    paths.into_iter().filter(|p| p.is_absolute()).take(RECENT_ROOTS).collect()
}

/// The reader's settings as saved.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settings {
    persistent_index: bool,
    folders_first: bool,
    documentation_on_hover: bool,
    /// Typing a name opens completion by itself.
    auto_completion: bool,
    /// File-type icons beside file names (Nerd Font glyphs in a terminal).
    file_icons: bool,
    /// In the window, a canvas moves from one of its states to the other.
    animations: bool,
    /// Canvases show as Sheet, else as Lines.
    canvas_sheet: bool,
    /// Long lines wrap at the pane's width.
    soft_wrap: bool,
    relative_line_numbers: bool,
    /// The explorer selects the active file whenever it changes.
    always_select_opened_file: bool,
    /// The caret line's commit shows faintly after the line's end.
    inline_blame: bool,
    /// Option+Left/Right move by word (macOS) and word stops cross the spaces between words.
    mac_word_motion: bool,
    /// Leaving a file saves its edits as Save does.
    save_on_leave: bool,
    /// Search Everywhere's All tab also lists files whose name holds the query's letters in order.
    name_letter_search: bool,
    /// Search Everywhere ranks files near the open and recent ones higher.
    rank_nearby_files: bool,
    /// A test run opens Lenz Diff by itself for its first value mismatch. (`open_diff_on_mismatch` was on unless turned off:
    /// what a file says of it is no choice.)
    open_test_difference: bool,
    /// The debugger stops on every exception raised.
    debug_exceptions: bool,
    /// While stopped, the frame's values show beside the lines that name them.
    inline_values: bool,
    /// A stop brings Lenz forward, as RubyMine's "Focus application on breakpoint".
    focus_on_breakpoint: bool,
    /// The tool window buttons at the window's left edge.
    tool_window_bar: bool,
    vim_enabled: bool,
    /// The enclosing declarations stay pinned at the top of each pane.
    sticky_scroll: bool,
    /// A bar above each pane's text shows the path and the declarations at the caret.
    breadcrumbs: bool,
    /// ↑/↓ markers beside types and methods that extend, override or are overridden.
    hierarchy_markers: bool,
    /// Language-server inlay hints naming types.
    inlay_types: bool,
    /// Language-server inlay hints naming parameters.
    inlay_parameters: bool,
    /// Language-server token colours over the syntax colours.
    semantic_highlighting: bool,
    split: Option<Split>,
    layout: Layout,
    /// Project root → its own editing preferences (kept here, never in the project).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    projects: std::collections::BTreeMap<PathBuf, ProjectPreferences>,
    /// File → the SQL dialect chosen for that file, above its project's default (never in the file).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    sql_dialects: std::collections::BTreeMap<PathBuf, crate::sql_dialect::Dialect>,
    /// Repository (its shared git folder) → the branches starred in its Git Branches popup, by full name
    /// (`refs/heads/main`, `refs/remotes/origin/main`); kept outside the checkout.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) favorite_branches: std::collections::BTreeMap<PathBuf, std::collections::BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duckdb_executable: Option<PathBuf>,
    /// Folders put first on Lenz's own `PATH` when it starts ([`extend_path`]); `~/` is the home folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    path: Vec<String>,
    /// The keyboard language menus and bare keys follow.
    keymap: KeymapPreset,
    /// Per-command chords that override the preset, by command slug (`none` leaves a command without one).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    keybindings: std::collections::BTreeMap<String, String>,
    /// AI Features: off, no AI command, mark or status item shows, and nothing listens for Claude Code.
    ai_features: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { favorite_branches: Default::default(), persistent_index: true, folders_first: true, documentation_on_hover: true, auto_completion: true, file_icons: true, animations: true, canvas_sheet: false, soft_wrap: false, relative_line_numbers: false, always_select_opened_file: false, inline_blame: false, mac_word_motion: false, save_on_leave: false, name_letter_search: false, rank_nearby_files: false, open_test_difference: false, debug_exceptions: false, inline_values: true, focus_on_breakpoint: true, tool_window_bar: true, vim_enabled: false, sticky_scroll: true, breadcrumbs: true, hierarchy_markers: true, inlay_types: true, inlay_parameters: true, semantic_highlighting: true, split: None, layout: Layout::default(), projects: Default::default(), sql_dialects: Default::default(), duckdb_executable: None, path: Vec::new(), keymap: KeymapPreset::IntelliJ, keybindings: Default::default(), ai_features: false }
    }
}

/// The remembered preset and overrides; commands or chords this version does not know are left out.
fn keymap_from_settings(settings: &Settings) -> Keymap {
    let overrides = settings.keybindings.iter().filter_map(|(command, chord)| {
        let id = keymap::from_slug(command)?;
        let chord = match chord.as_str() {
            "none" => None,
            text => Some(keymap::Chord::parse(text)?),
        };
        Some((id, chord))
    }).collect();
    Keymap::new(settings.keymap, overrides)
}

/// Settings from `file` (at most 64 KiB of JSON); missing or unreadable ones are the defaults.
fn read_settings(file: &Path) -> Settings {
    lenz_content::theme::read_bounded(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Gives this process the `PATH` Lenz Code looks programs up on and starts them with: see [`lenz_content::launch_path`].
/// Call in `main`, before anything starts a thread.
pub fn extend_path() {
    let settings = read_settings(&code_folder(&xdg_config()).join("settings.json"));
    lenz_content::launch_path::extend(&settings.path.iter().map(|dir| crate::open_path::expand(dir, Path::new(""))).collect::<Vec<_>>());
}

/// Saves the recent list `seq`, unless that or a newer one is saved: two quick changes save from two workers.
fn save_recent(file: &Path, list: &[PathBuf], seq: u64, saves: &std::sync::Mutex<u64>) {
    let mut written = saves.lock().unwrap_or_else(|e| e.into_inner());
    if *written < seq {
        save_json(file, &list);
        *written = seq;
    }
}

/// Best effort, atomically: a failed save loses history or a setting, never a project file.
fn save_json(file: &Path, value: &impl serde::Serialize) {
    if let Ok(json) = serde_json::to_vec_pretty(value) {
        crate::places::write_atomic(file, &json);
    }
}

/// Whether `t` shows text lines from a file (not an image, a Markdown preview or a language server's source).
fn shows_text(state: &State, t: &Tab) -> bool {
    state.view(t.id).is_some_and(|view| (view.snapshot().image().is_none() || t.image_source) && !matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending))) && t.is_file()
}

/// What tab content shown as `shown` (read as `stamp`) is now on disk at `path`.
fn check(path: &Path, stamp: Option<Stamp>, shown: Option<&Arc<crate::text::TextSnapshot>>, versions: &AtomicU64) -> Refresh {
    match (Stamp::of(path), shown) {
        (None, _) => Refresh::Gone("deleted or moved".into()),
        (Some(now), _) if Some(now) == stamp => Refresh::Same(now),
        (Some(_), None) => Refresh::Released,
        (Some(_), Some(old)) => match read(path) {
            // An image whose bytes are the same needs no decode to say so.
            Ok((now, bytes)) if old.image().is_some() && Document::fingerprint(&bytes) == old.source_meta().fingerprint() => Refresh::Same(now),
            Ok((now, bytes)) => {
                let version = versions.fetch_add(1, Ordering::Relaxed) + 1;
                let doc = decode_read(path.to_owned(), version, &bytes);
                if old.matches_document(&doc) { Refresh::Same(now) } else { Refresh::Changed(now, Arc::new(doc)) }
            }
            Err(ReadError::Unstable) => Refresh::Unstable,
            Err(ReadError::Failed(e)) => Refresh::Gone(e),
        },
    }
}

/// The same raw read supplies display decoding and exact writer provenance, including result previews.
fn decode_read(path: PathBuf, version: u64, read: &lenz_content::write::ExactRead) -> Document {
    let mut doc = Document::decode(path, version, read.bytes());
    doc.set_canonical(read.target.canonical.clone());
    let meta = doc.source_meta();
    if doc.image().is_some() || meta.is_binary() || meta.is_lossy() { return doc; }
    let snapshot = read.snapshot(doc.text(), meta.original_encoding(), meta.had_bom(), meta.is_lossy());
    doc.write_baseline = Some(Arc::new(crate::save::Baseline { snapshot, target: read.target.clone() }));
    doc
}

enum ReadError {
    /// The file changed during every attempt.
    Unstable,
    Failed(String),
}

/// Read a regular file whose stamp is the same before and after the read: a read that races a replacement is
/// retried, never presented as the confirmed current content.
fn read(path: &Path) -> Result<(Stamp, lenz_content::write::ExactRead), ReadError> {
    // A language server's opaque URI is never reinterpreted as a path.
    if is_virtual(path) {
        return Err(ReadError::Failed("it is source a language server returned, not a file".into()));
    }
    for attempt in 0..READ_ATTEMPTS {
        let meta = std::fs::metadata(path).map_err(|e| ReadError::Failed(e.to_string()))?;
        if !meta.is_file() {
            return Err(ReadError::Failed("not a regular file".into()));
        }
        let before = Stamp::from(&meta);
        let bytes = lenz_content::write::read_exact_bytes(path).map_err(|e| ReadError::Failed(e.to_string()))?;
        if Stamp::from(bytes.metadata()) == before && Stamp::of(path) == Some(before) {
            return Ok((Stamp::from(bytes.metadata()), bytes));
        }
        std::thread::sleep(std::time::Duration::from_millis(10 << attempt));
    }
    Err(ReadError::Unstable)
}

/// Whether `path` is a language server's opaque URI rather than a file path: `scheme://…` with a URI scheme of
/// at least two characters (not a drive letter) other than `file`.
/// Why disk-file actions are unavailable for a New File document.
pub(crate) const UNTITLED_NO_FILE: &str = "This document has no file yet; use Save As first";

fn is_virtual(path: &Path) -> bool {
    path.to_str().and_then(|s| s.split_once("://")).is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme != "file"
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

/// An absolute path without `.` and `..` (lexically: the requested path stays the displayed one; symlinks are
/// resolved only where identity is checked).
/// What a new window opens at launch: the argument (a file or a folder, relative to `cwd`), else the folder it was
/// started in, unless that is the home folder (where desktop launchers start apps) or the filesystem root.
pub fn launch_target(arg: Option<PathBuf>, cwd: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(arg) = arg {
        return Some(match &cwd {
            Some(cwd) if arg.is_relative() => normalized(&cwd.join(arg)),
            _ => arg,
        });
    }
    let cwd = normalized(&cwd?);
    (cwd.parent().is_some() && home.is_none_or(|h| normalized(&h) != cwd)).then_some(cwd)
}

fn normalized(path: &Path) -> PathBuf {
    if is_virtual(path) { return path.to_path_buf(); }
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut out = PathBuf::new();
    for c in absolute.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Where `head` goes by `motion` in `doc`.
fn layout_intent_current(state: &State, intent: &LayoutIntent) -> bool {
    layout_current(state, &intent.request) && state.layout_view(&intent.request).is_some_and(|view| {
        view.tab().selection() == intent.selection && (view.tab().top_line(), view.tab().top_row()) == intent.top
            && Arc::ptr_eq(&view.visible(), &intent.visible)
            && (!matches!(intent.purpose, LayoutPurpose::Command(_) | LayoutPurpose::Selection) || state.active().is_some_and(|tab| tab.id() == intent.request.tab))
    })
}

fn layout_current(state: &State, request: &crate::layout::Request) -> bool {
    state.shown(request.pane).is_some_and(|tab| tab.id() == request.tab)
        && state.layout_view(request).is_some()
}

fn projection_current(state: &State, request: &crate::projection::Request) -> bool {
    state.shown(request.pane).is_some_and(|tab| tab.id() == request.tab)
        && state.projection_view(request).is_some()
}

/// `spaces`: word stops cross the spaces between words (macOS Word Motion).
fn moved(doc: &crate::text::TextSnapshot, v: &crate::folds::Visible, head: usize, motion: Motion, spaces: bool) -> usize {
    let line = doc.line_of(head);
    let range = doc.reader_line_range(line);
    let column = |l: usize| {
        let r = doc.reader_line_range(l);
        doc.floor_char_boundary((r.start + (head - range.start)).min(r.end))
    };
    match motion {
        // Left and Right step over whole user-perceived characters (an emoji sequence, a letter and its accents) and
        // over a line break as one. ponytail: a cluster longer than the 256-byte window is split at the window.
        Motion::Left if head <= range.start => if line > 0 { doc.reader_line_range(line - 1).end } else { 0 },
        Motion::Right if head >= range.end => if line + 1 < doc.line_count() { doc.reader_line_range(line + 1).start } else { head },
        Motion::Left => {
            let from = doc.floor_char_boundary(head.saturating_sub(256).max(range.start));
            doc.range(from..head).and_then(|t| t.grapheme_indices(true).next_back().map(|(i, _)| from + i)).unwrap_or_else(|| doc.previous_char_boundary(head))
        }
        Motion::Right => {
            let to = doc.floor_char_boundary((head + 256).min(range.end));
            doc.range(head..to).and_then(|t| t.graphemes(true).next().map(|g| head + g.len())).unwrap_or_else(|| doc.next_char_boundary(head))
        }
        // Up and Down skip collapsed lines.
        Motion::Up if line > 0 => column(v.step(line, -1)),
        Motion::Up => range.start,
        Motion::Down if v.step(line, 1) > line => column(v.step(line, 1)),
        Motion::Down => range.end,
        Motion::WordLeft if head <= range.start => if line > 0 { doc.reader_line_range(v.step(line, -1)).end } else { 0 },
        Motion::WordRight if head >= range.end => if v.step(line, 1) > line { doc.reader_line_range(v.step(line, 1)).start } else { head },
        Motion::WordLeft => word_stop(doc, head, true, spaces),
        Motion::WordRight => word_stop(doc, head, false, spaces),
        // Home goes to the line's first non-blank character, and from there to its start, as in IntelliJ.
        Motion::LineStart => {
            let text = skip_on(doc, range.start, range.end, |c| c == ' ' || c == '\t');
            if head == text { range.start } else { text }
        }
        Motion::LineEnd => range.end,
        Motion::DocumentStart => 0,
        Motion::DocumentEnd => doc.len_bytes(),
    }
}

/// The previous (`backward`) or next word stop within the head's line: the far end of the run of spaces, word
/// characters or other symbols beside the head. With `spaces` (macOS Word Motion) the spaces between words are crossed
/// too, as macOS's Option+arrows go: from the end of `width: 80` the stops are `80`, `:` and `width`. At the line's
/// edge the head stays; spaces running to it end there.
pub(crate) fn word_stop(doc: &crate::text::TextSnapshot, head: usize, backward: bool, spaces: bool) -> usize {
    doc.word_stop(head, backward, spaces)
}

/// The first byte at or after `at` (before `end`) whose character fails `keep`, scanning a bounded window at a time.
fn skip_on(doc: &crate::text::TextSnapshot, mut at: usize, end: usize, keep: impl Fn(char) -> bool) -> usize {
    while at < end {
        let to = doc.floor_char_boundary((at + 4096).min(end)).max(doc.next_char_boundary(at).min(end));
        let Some(text) = doc.range(at..to) else { return at };
        match text.char_indices().find(|&(_, c)| !keep(c)) { Some((i, _)) => return at + i, None => at = to }
    }
    end
}

/// The head moved one visual row up or down, keeping its display column (collapsed lines skipped).
fn layout_moved(view: &View<'_>, head: Option<usize>, down: bool, cols: Option<usize>) -> crate::layout::Query<usize> {
    use crate::layout::{Position, Query};
    let position = if let Some(head) = head {
        match view.layout_position(head, cols) {
            Query::Ready(Some(position)) => position, Query::Ready(None) => return Query::Ready(head), Query::Pending(work) => return Query::Pending(work),
        }
    } else {
        match view.layout_row(view.tab().top_line(), if cols.is_some() { view.tab().top_row() } else { 0 }, cols) {
            Query::Ready(Some(row)) => Position { line: row.line, row: row.index, display: row.display.start, column: row.indent },
            Query::Ready(None) => return Query::Ready(0), Query::Pending(work) => return Query::Pending(work),
        }
    };
    let head = head.unwrap_or_else(|| view.snapshot().reader_line_range(position.line).start);
    let (line, index) = match cols {
        Some(cols) => match view.layout_step((position.line, position.row), if down { 1 } else { -1 }, cols) {
            Query::Ready(target) => target, Query::Pending(work) => return Query::Pending(work),
        },
        None => (view.visible().step(position.line, if down { 1 } else { -1 }), 0),
    };
    if cols.is_none() && (line, index) == (position.line, position.row) {
        let range = view.snapshot().reader_line_range(line);
        return Query::Ready(if down { range.end } else { range.start });
    }
    let row = match view.layout_row(line, index, cols) {
        Query::Ready(Some(row)) => row, Query::Ready(None) => return Query::Ready(head), Query::Pending(work) => return Query::Pending(work),
    };
    match view.layout_byte_at(&row, position.column, cols) {
        Query::Ready(Some(at)) if at == head && (line, index) != (position.line, position.row) => Query::Ready(if down { view.snapshot().next_char_boundary(head) } else { view.snapshot().previous_char_boundary(head) }),
        Query::Ready(at) => Query::Ready(at.unwrap_or(head)), Query::Pending(work) => Query::Pending(work),
    }
}

/// A syntax-built level: each usage that is one side of a relation in its file gives the other side (subtypes: the
/// usage is a supertype name; supertypes: it is a subtype name). Files over the large-file limit have no relations
/// read; files without a relation query give nothing.
/// Work for a level another has replaced since (`latest` moved past `request`) stops.
#[cfg(test)]
fn syntax_level(usages: Vec<semantics::Target>, direction: Direction, encoding: semantics::lsp::Encoding, latest: Arc<AtomicU64>, request: u64) -> Vec<(Call, semantics::Target)> {
    syntax_level_while(usages, direction, encoding, move || latest.load(Ordering::Relaxed) == request)
}
fn syntax_level_while(usages: Vec<semantics::Target>, direction: Direction, encoding: semantics::lsp::Encoding, current: impl Fn() -> bool + Clone + Send + 'static) -> Vec<(Call, semantics::Target)> {
    if !current() {
        return Vec::new();
    }
    let mut by_file: std::collections::BTreeMap<PathBuf, Vec<semantics::Target>> = Default::default();
    for t in usages {
        by_file.entry(t.path.clone()).or_default().push(t);
    }
    let mut out = Vec::new();
    for (path, hits) in by_file {
        let doc = hits[0].doc.clone();
        let Some(lang) = doc.language().filter(|_| !doc.is_large()) else { continue };
        let Some(relations) = lenz_content::highlight::type_relations_while(lang, doc.text().clone(), current.clone()) else {
            if current() {
                continue;
            }
            return Vec::new();
        };
        for t in &hits {
            let at = t.at;
            for r in &relations {
                let (on, other, decl) = match direction {
                    Direction::Subtypes => (&r.sup, &r.sub, r.sub_kind),
                    Direction::Supertypes => (&r.sub, &r.sup, r.sup_kind),
                    Direction::Callers | Direction::Callees | Direction::Upstream | Direction::Downstream => continue,
                };
                if !on.contains(&at) {
                    continue;
                }
                let uri = semantics::lsp::file_uri(&path);
                let range = serde_json::json!({ "start": semantics::lsp::position(&doc, other.start, encoding), "end": semantics::lsp::position(&doc, other.end, encoding) });
                let name = doc.text()[other.clone()].to_owned();
                let call = Call { source: t.stamp.is_none().then(|| semantics::SourceVersion::new(&doc)), item: serde_json::json!({ "uri": uri, "selectionRange": range, "name": name }), name, kind: 0, decl: Some(decl), calls: 1, at: serde_json::json!({ "uri": uri, "range": range }) };
                // The row goes to the child's name, on the relation's header.
                let hit = semantics::hit_at(&path, &doc, other.start, other.end);
                out.push((call, semantics::Target { path: path.clone(), stamp: t.stamp, doc: doc.clone(), hit, at: other.start, decoded_digest: t.decoded_digest }));
            }
        }
    }
    out
}



/// "<server> does not provide type hierarchy", as a disabled reason (`&'static str` like every other): made once per
/// provider name and kept for the process (at most one short string per provider).
fn no_type_hierarchy(name: &'static str) -> &'static str {
    static MADE: std::sync::Mutex<Vec<(&'static str, &'static str)>> = std::sync::Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, why)) = made.iter().find(|(n, _)| *n == name) {
        return why;
    }
    let why: &'static str = format!("{name} does not provide type hierarchy").leak();
    made.push((name, why));
    why
}

/// The kind of the declaration whose name holds byte `at`: the narrowest (an impl's name is its whole header, so
/// impls are skipped).
fn root_kind(found: &highlight::Declarations, at: usize) -> Option<highlight::DeclKind> {
    found
        .items
        .iter()
        .filter(|d| d.kind != highlight::DeclKind::Impl && (d.name_range.start as usize..d.name_range.end as usize).contains(&at))
        .min_by_key(|d| d.name_range.end - d.name_range.start)
        .map(|d| d.kind)
}

#[cfg(test)]
mod tests;

/// The times of the files that change when the index or HEAD may have.
fn git_status_signal(git_dir: &Path) -> Vec<Option<std::time::SystemTime>> {
    ["index", "logs/HEAD"].iter().map(|f| std::fs::metadata(git_dir.join(f)).and_then(|m| m.modified()).ok())
        .chain([lenz_content::branches::head_signal(git_dir)]).collect()
}

/// Which assistance a server offers, from the capabilities it declared, and what stays available without it; `lenz` lists
/// what Lenz does itself instead of asking it (a shell script's quick fixes and formatting).
fn assistance(v: &semantics::ProviderView, lenz: &[semantics::Question]) -> String {
    let mut offered: Vec<&str> = Vec::new();
    let mut missing: Vec<&str> = Vec::new();
    for q in semantics::Question::ALL.into_iter().filter(|q| !lenz.iter().any(|l| l.noun() == q.noun())) {
        let list = if v.supports.contains(&q) { &mut offered } else { &mut missing };
        if !list.contains(&q.noun()) { list.push(q.noun()); }
    }
    missing.retain(|n| !offered.contains(n));
    // A provider's own insertion request (closing tags) is listed only where it is offered.
    if v.supports.contains(&semantics::Question::AutoInsert) { offered.push(semantics::Question::AutoInsert.noun()); }
    let editing = "Typing, undo, save and text search never wait for the server.";
    if v.supports.is_empty() {
        return format!("Assistance: known once {} has started. {editing}", v.name);
    }
    let mut text = format!("Offered by {}: {}.", v.name, offered.join(", "));
    if !missing.is_empty() { text.push_str(&format!(" Not offered by this server: {}; those commands stay disabled and say so.", missing.join(", "))); }
    if !lenz.is_empty() { text.push_str(&format!(" Lenz itself provides {} (below), not the server.", lenz.iter().map(|q| q.noun()).collect::<Vec<_>>().join(" and "))); }
    text.push_str(" Problems appear when the server reports them. ");
    text.push_str(editing);
    text
}


// The closest marker matters: an unreadable parent marker must not hide a newly initialized nested repository.
fn repo_marker(anchor: &Path) -> Option<PathBuf> { anchor.ancestors().map(|d|d.join(".git")).find(|p|p.exists()) }

// Workers survive panics, so a status read must still deliver its failed result and release the single-flight slot.
fn checked_git_status(read: impl FnOnce() -> Result<lenz_content::branches::Statuses,String>) -> Result<lenz_content::branches::Statuses,String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or_else(|_|Err("Git status failed unexpectedly; retry after refreshing the repository".into()))
}
