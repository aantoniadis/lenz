//! Terminal input translates to the shared reader session; only focus and cell geometry live here.
#[path = "csv.rs"]
pub(crate) mod csv;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, ModifierKeyCode, MouseButton, MouseEvent,
    MouseEventKind,
};
use lenz_content::{
    goto::parse_line_column,
    theme::{ThemeCommand, ThemeSelection},
};
use code_core::{
    actions::{CatalogAction, CommandGroup, InterfaceAction},
    breadcrumbs::SiblingTarget,
    chrome::MenuTarget,
    navigation::{Chosen, DoubleShift, Scope},
    search::{Group, Row},
    session::{
        Command, CommandId, Completion, Config, MenuEntry, Motion, On, Place, PlaceList, Rendering,
        SearchIn, Selection, Session, StartItem,
    },
    tabs::TabId,
};
use code_core::text::{EditKind, SnapshotKey};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    Tree,
    Text,
    Results,
    Breadcrumbs,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Prompt {
    /// The Run/Debug Configurations dialog (the core's): which part has the keys, and +'s kind menu while open.
    /// `member` is the highlighted row of a compound's list; `top` its first shown one once the wheel or a click placed
    /// it (`None`: the highlighted one is in view).
    RunDialog { focus: crate::run_dialog::RunFocus, adding: Option<usize>, member: usize, top: Option<usize> },
    /// The Language Tools page (the core's): the first row and the first line of its text shown, where they were scrolled.
    Tools { top: Option<usize>, line: usize },
    /// The Evaluate window (the core's): whether its answer has the keys (else its code).
    Evaluate { result_focus: bool },
    /// The application menu under the toolbar's button: its groups (`None`) or one group's commands.
    Menu(Option<CommandGroup>),
    LanguageServer,
    Context {
        x: u16,
        y: u16,
        entries: Vec<MenuEntry>,
    },
    Open,
    OpenFolder,
    /// Open Folder in New Project Tab: the folder a new project view opens.
    OpenFolderInProjectTab,
    TerminalPath,
    WorkspaceInput { rename: bool },
    RenameTerminal { id: code_core::terminal::Id },
    /// Create Test: the new test's project-relative path, proposed by the core.
    CreateTest,
    /// Save As: the destination path for this tab's document.
    SaveAs(code_core::tabs::TabId),
    NewScratch,
    ScratchFiles(Vec<PathBuf>),
    /// New File / New Folder: the name to create in the explorer's folder (`dir`, project-relative).
    Create { kind: code_core::create::Kind, dir: String },
    /// Rename / Move: the new name or folder for explorer entry `from` (project-relative).
    Relocate { kind: code_core::relocate::Kind, from: code_core::relocate::Entries },
    PasteEntry(code_core::session::PasteEntry),
    /// Delete: confirm removing explorer entry `from` (project-relative), into the trash or permanently.
    ConfirmDelete { removal: code_core::trash::Removal, from: code_core::relocate::Entries },
    /// Compare With: the other file or folder for this one.
    Compare(PathBuf),
    WorkspaceRoot,
    SqlMetadata,
    /// Maven Profiles…: the active profiles, typed as a list.
    MavenProfiles,
    ServerRuntime,
    RecentRoots,
    Navigation,
    Search,
    Find,
    Declarations,
    Symbols,
    GoTo,
    Themes,
    Places(PlaceList),
    Mnemonic,
    Siblings {
        pane: u8,
        crumb: usize,
    },
    Help,
    /// Read-only text (About adds its half-block logo when there is room).
    /// `kind`: plain text, or one of the core's dialogs whose text and buttons follow the core (the commit popup:
    /// Show Diff / Copy Revision / Close; the checkout problem: its choices).
    Details { title: &'static str, body: String, logo: bool, kind: Details },
    /// The Git Branches popup (the core's lists; `input` filters).
    Branches,
    /// A popup row's actions, and the popup's filter and row to go back to.
    BranchMenu { target: code_core::branches::BranchTarget, label: String, query: String, row: usize },
    /// A new branch's name (`input`), where it starts (`None`: HEAD) and whether to check it out (Tab).
    NewBranch { from: Option<String>, checkout: bool },
    /// Checkout Tag or Revision (`input`).
    Revision,
    /// Every command's chord: type to filter, Enter captures a new shortcut, F6 restores the preset.
    Keymap,
}
/// What a details prompt is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Details {
    Workspace,
    Terminal(u64),
    Install,
    Sql,
    Change,
    Text,
    Commit,
    Checkout,
    Close,
    External,
    /// A dirty draft and a file that changed on disk: compare them, take disk, save over it or keep the draft.
    Reconcile,
    Replace,
    Recovered,
    /// A project chosen while this tab has another open: here, in a new project tab, or not at all.
    OpenProject,
    /// The folder-trust dialog: Escape stays restricted; Enter takes the focused choice (Stay Restricted unless Tab
    /// moved the focus just before). No letter trusts: without the kitty keyboard protocol, Alt+T arrives as Escape
    /// then T.
    Trust,
}
pub(crate) struct Modal {
    pub kind: Prompt,
    pub input: String,
    pub secondary: String,
    pub secondary_focus: bool,
    pub at: usize,
    pub top: usize,
    pub reveal_selection: bool,
    pub error: Option<String>,
    /// The keymap modal takes the next key as this command's shortcut.
    pub capture: Option<CommandId>,
    /// The focused field's text is selected, so typing replaces it (a terminal's label, a reopened search's query).
    pub selected: bool,
    /// Search Everywhere's caret in `input` (a byte offset; `None` at the end). Other prompts type at the end.
    pub caret: Option<usize>,
    pub editors: [Option<lenz_content::field_edit::Cursor>; 2],
}
#[derive(Clone)]
pub(crate) struct Choice {
    pub label: String,
    pub detail: Option<String>,
    /// A nonselectable heading rendered before the first consecutive choice in this section.
    pub section: Option<&'static str>,
    pub disabled: Option<&'static str>,
    pub target: ChoiceTarget,
}
#[derive(Clone)]
pub(crate) enum ChoiceTarget {
    Action(CommandId),
    /// A context menu's submenu, or back from one.
    Context(MenuEntry),
    Information,
    ServerRuntime(Option<PathBuf>),
    Path(PathBuf),
    Theme(String),
    Place(Place),
    /// New Scratch File's kind ([`code_core::scratch::KINDS`] index).
    ScratchKind(usize),
    Sibling {
        pane: u8,
        crumb: usize,
        index: usize,
    },
    /// A keymap row: Enter captures the next key for this command.
    Keymap(CommandId),
    /// A Git Branches row (Enter runs its first action), or one of a row's actions.
    Branch(code_core::branches::BranchTarget),
    BranchAction(code_core::branches::BranchTarget, code_core::branches::BranchAction),
}
#[derive(Clone, Copy)]
struct Hover {
    tab: TabId,
    version: u64,
    offset: usize,
    top: usize,
    due: Instant,
}
/// A scrollbar thumb held by the pointer: its pane and the tab and document shown there (a reused tab may show another
/// file), the press's offset into the thumb (cells), the row pressed, and whether the pointer has left that row since
/// (a release that did not is a click).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollbarDrag { pane: u8, shown: (TabId, code_core::text::BufferId), grab: f32, row: u16, moved: bool }

/// Current preview coordinates retain metadata identity as well as text version.
#[derive(Clone, Debug)]
pub(crate) struct PreviewSource { key: code_core::text::SnapshotKey, metadata: std::sync::Arc<code_core::document::SourceMeta> }
impl PreviewSource {
    pub(crate) fn new(view: &code_core::session::View<'_>) -> Self { Self { key: view.snapshot().key(), metadata: view.snapshot().source_meta().clone() } }
    pub(crate) fn matches(&self, view: &code_core::session::View<'_>) -> bool { self.key == view.snapshot().key() && std::sync::Arc::ptr_eq(&self.metadata, view.snapshot().source_meta()) }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TabStrip { pub first: usize, pub last: usize, pub shown: Option<TabId>, pub manual: bool }

pub(crate) struct App {
    /// `LENZ_ICONS=nerd|plain` for this run, over the File Icons setting until that is toggled here.
    pub icons_override: Option<bool>,
    /// The find prompt's mark under the pointer: the footer shows its tooltip.
    pub find_hover: Option<CommandId>,
    /// The debug toolbar's control under the pointer: the heading names it, its key, or why it cannot run now.
    pub(crate) tool_hover: Option<CommandId>,
    /// macOS's keys: with macOS Word Motion on, Alt (Option)+Left/Right move by word in the text.
    pub mac_keys: bool,
    /// The last Always Select Opened File ticket acted on.
    follow_seen: u64,
    pub session: Session,
    pub modal: Option<Modal>,
    pub focus: Focus,
    pub tree_at: usize,
    pub tree_top: usize,
    /// The highlighted rows the views last revealed: a moved highlight scrolls into view, the wheel does not move it.
    pub(crate) tree_seen: usize,
    pub results_at: usize,
    pub results_top: usize,
    pub(crate) results_seen: usize,
    pub tab_strips: std::cell::Cell<[TabStrip; 2]>,
    pub tree_shown: bool,
    pending_explorer: Option<code_core::workspace::Explorer>,
    /// The last explorer-reveal ticket applied, so a created entry is selected once.
    reveal_seen: u64,
    pub log_focus: bool,
    /// Capture the clicked path before background work can switch the active document.
    terminal_path_target: Option<Result<Command, String>>,
    pub(crate) terminal_drag: Option<code_core::terminal::Id>,
    /// The last left press in the terminal's cells (when, which cell, how many in a row), for word and line selection.
    pub(crate) terminal_clicks: Option<(Instant, (u16, u16), u8)>,
    pub log_scroll: usize,
    /// The canvases by their tab: how far each is scrolled, and what was laid out of one that shows.
    #[cfg(feature = "ai")]
    pub(crate) canvases: std::collections::HashMap<TabId, code_core::agent::canvas::page::Page>,
    /// Their colours in the theme they were last drawn in.
    #[cfg(feature = "ai")]
    pub(crate) canvas_inks: Option<std::rc::Rc<code_core::agent::canvas::hues::Inks>>,
    /// The Walkthrough's open note, and how many of its rows are scrolled away.
    #[cfg(feature = "ai")]
    pub(crate) walk_scroll: (Option<(usize, String)>, usize),
    pub independent_view: Option<(usize, usize)>,
    pub quit: bool,
    pub quit_all: bool,
    pub new_view: bool,
    /// The folder the new view opens (Open in New Window on a worktree, Open Folder in New Project Tab).
    pub new_view_root: Option<PathBuf>,
    /// A project-tab request for the runtime, which holds the views (next, previous, side by side).
    pub project_request: Option<code_core::projects::Action>,
    /// Where this view draws while it shares the terminal with other projects (see [`crate::projects`]).
    pub(crate) offscreen: Option<ratatui::Terminal<ratatui::backend::TestBackend>>,
    /// What a host puts into this view, empty in Lenz Code itself.
    pub(crate) host: crate::host::Parts,
    /// The Open Folder prompt's suggestions for the input last typed.
    folder_suggestions: std::cell::RefCell<Option<(String, Vec<PathBuf>)>>,
    pub copy: Option<String>,
    pub copy_ticket: Option<code_core::session::ClipboardTicket>,
    /// Lenz Diff's terminal app, for the runtime to run in this terminal until it quits.
    pub foreground: Option<lenz_content::open::Launch>,
    /// What Open in Editor started; tests record here instead of starting anything.
    #[cfg(test)]
    pub launched: Vec<lenz_content::open::Launch>,
    /// For tests: where Lenz Code is, so Lenz Diff is found beside it.
    #[cfg(test)]
    pub exe: Option<PathBuf>,
    pub layout: crate::render::Geometry,
    pub source_cache: std::cell::RefCell<crate::source::Cache>,
    pub(crate) source_redraw: bool,
    pub crumb_at: usize,
    pub(crate) drag: Option<(u8, TabId, u64, usize)>,
    /// The annotation edge being resized, fenced to its shown source.
    annotation_drag: Option<(u8, TabId, code_core::text::SnapshotKey)>,
    /// The explorer's width while its right edge is dragged; remembered in the layout on release.
    pub(crate) explorer_drag: Option<u16>,
    /// The pointer is over a pane's text: the runtime asks the terminal for an I-beam (OSC 22).
    pub(crate) pointer_text: bool,
    /// The first file pane's share (thousandths) while the panes' boundary is dragged; remembered on release.
    pub(crate) split_drag: Option<u32>,
    /// The results panel's share of the height while its heading is dragged.
    pub(crate) results_drag: Option<u32>,
    /// The results list's share of the panel's width while the line before its preview is dragged.
    pub(crate) results_list_drag: Option<u32>,
    /// The left edge and the width that share is of.
    pub(crate) results_list_room: (u16, u16),
    pub(crate) test_panel: crate::test_panel::TestPanel,
    /// The terminal panel's share of the height while its heading is dragged.
    pub(crate) terminal_resize: Option<u32>,
    /// The columns of the agents' panel at a side while its edge is dragged.
    pub(crate) agent_drag: Option<u16>,
    /// The scrollbar thumb being dragged, fenced to the tab its pane showed.
    pub(crate) scrollbar_drag: Option<ScrollbarDrag>,
    /// The dragged size when the button went down: a click that does not move it remembers nothing.
    pub(crate) divider_from: u32,
    /// The last text click (when, where) and how many came in a row there: two take the word, three its group.
    clicks: Option<(Instant, (u8, TabId, usize), u8)>,
    tree_click: Option<(Instant, PathBuf)>,
    hover: Option<Hover>,
    /// The line whose breakpoint a click would add or remove, under the pointer (a faint one shows there).
    pub(crate) breakpoint_hover: Option<(u8, usize)>,
    double_shift: DoubleShift,
    pub(crate) preview_selection: Option<(TabId, PreviewSource, Selection)>,
    /// A dialog's or the activity log's Copy just copied: its button says "Copied" until the next key or click.
    pub(crate) copied: bool,
    /// The Run/Debug Configurations dialog is being opened (its prompt dispatches; the sync must not run again).
    pub(crate) opening_run_dialog: bool,
    /// The Evaluate window's caret while a row's right-click menu stands over it.
    pub(crate) evaluate_under: Option<Option<lenz_content::field_edit::Cursor>>,
    /// The debug view: which part has the keys, the evaluate line's caret, the second column's first row shown.
    pub(crate) debug_focus: crate::debug_panel::DebugFocus,
    pub(crate) debug_eval: Option<lenz_content::field_edit::Cursor>,
    pub(crate) debug_pane_top: usize,
    /// The selected variable row last brought into view (a new one is brought in; the wheel keeps its place).
    pub(crate) debug_pane_revealed: Option<usize>,
    /// The Evaluate window's answer: its first row shown and the selection last brought into view.
    pub(crate) evaluate_top: (usize, Option<usize>),
    /// The core's stops-that-ask-for-attention already rung for (Bring Lenz Forward on Breakpoint).
    pub(crate) attention_seen: u64,
    pub(crate) preview_scroll: HashMap<TabId, (PreviewSource, usize)>,
}
impl App {
    pub fn new(config: Config, path: Option<PathBuf>) -> Self {
        Self::with_text_input(config, path, cfg!(any(target_os = "linux", target_os = "macos")))
    }
    fn with_text_input(config: Config, path: Option<PathBuf>, enabled: bool) -> Self {
        Self::with_session(Session::with_text_input(config, enabled), path)
    }
    /// The view of `session` (a host's, already set up), opened on `path`.
    pub(crate) fn with_session(session: Session, path: Option<PathBuf>) -> Self {
        let mut app = Self {
            // Unit tests read plain labels unless they choose glyphs (the default has its own test).
            icons_override: if cfg!(test) { Some(false) } else { std::env::var("LENZ_ICONS").ok().map(|v| v == "nerd") },
            find_hover: None,
            tool_hover: None,
            mac_keys: cfg!(target_os = "macos"),
            follow_seen: 0,
            session,
            modal: None,
            focus: Focus::Text,
            tree_at: 0,
            tree_top: 0,
            tree_seen: usize::MAX,
            results_at: 0,
            results_top: 0,
            results_seen: usize::MAX,
            tab_strips: Default::default(),
            tree_shown: true,
            pending_explorer: None,
            reveal_seen: 0,
            log_focus: false,
            terminal_path_target: None,
            terminal_drag: None,
            terminal_clicks: None,
            log_scroll: 0,
            #[cfg(feature = "ai")]
            canvases: std::collections::HashMap::new(),
            #[cfg(feature = "ai")]
            canvas_inks: None,
            #[cfg(feature = "ai")]
            walk_scroll: (None, 0),
            independent_view: None,
            quit: false, quit_all: false,
            new_view: false,
            new_view_root: None,
            project_request: None,
            offscreen: None,
            host: Default::default(),
            folder_suggestions: Default::default(),
            copy: None,
            copy_ticket: None,
            foreground: None,
            #[cfg(test)]
            launched: Vec::new(),
            #[cfg(test)]
            exe: None,
            layout: Default::default(),
            source_cache: Default::default(),
            source_redraw: false,
            crumb_at: 0,
            drag: None,
            annotation_drag: None,
            explorer_drag: None,
            pointer_text: false,
            split_drag: None,
            results_drag: None,
            results_list_drag: None,
            results_list_room: (0, 0),
            test_panel: Default::default(),
            terminal_resize: None,
            agent_drag: None,
            scrollbar_drag: None,
            divider_from: 0,
            clicks: None,
            tree_click: None,
            hover: None,
            breakpoint_hover: None,
            double_shift: DoubleShift::default(),
            preview_selection: None,
            copied: false,
            opening_run_dialog: false,
            evaluate_under: None,
            debug_focus: Default::default(),
            debug_eval: None,
            debug_pane_top: 0,
            debug_pane_revealed: None,
            evaluate_top: (0, None),
            attention_seen: 0,
            preview_scroll: HashMap::new(),
        };
        if let Some(path) = path {
            if path.is_dir() {
                app.open_root(path);
            } else {
                app.dispatch(Command::Open(path));
            }
        }
        app
    }
    pub(crate) fn remember_explorer(&mut self) {
        if self.pending_explorer.is_some() {
            return;
        }
        if !self.session.state().shows_explorer() { return; }
        let explorer = code_core::workspace::Explorer {
            visible: self.tree_shown,
            selected: self.session.state().tree_rows().nth(self.tree_at).map(|r| r.path.to_string()),
            top: self.session.state().tree_rows().nth(self.tree_top).map(|r| r.path.to_string()),
        };
        if self.session.state().explorer() != &explorer {
            self.session.dispatch(Command::SetExplorer(explorer));
        }
    }

    fn sync_workspace(&mut self, previous: u64) {
        if self.session.state().workspace_revision() != previous {
            let explorer = self.session.state().explorer().clone();
            self.tree_shown = explorer.visible;
            self.tree_at = 0;
            self.tree_top = 0;
            self.results_at = 0;
            self.results_top = 0;
            self.pending_explorer = Some(explorer);
        }
        let (Some(explorer), Some(project)) =
            (&self.pending_explorer, self.session.state().project())
        else {
            return;
        };
        let at = |path: &Option<String>| {
            path.as_ref()
                .and_then(|path| project.rows().iter().position(|r| r.path.as_ref() == path))
        };
        let selected = at(&explorer.selected);
        let top = at(&explorer.top);
        let done = matches!(
            project.coverage(),
            code_core::project::Coverage::Complete(_)
                | code_core::project::Coverage::Unavailable(_)
        );
        if (explorer.selected.is_none() || selected.is_some() || done)
            && (explorer.top.is_none() || top.is_some() || done)
        {
            self.tree_at = selected.unwrap_or(0);
            self.tree_top = top.unwrap_or(0);
            // A restored view keeps its saved scroll, even when its highlight is off screen.
            self.tree_seen = self.tree_at;
            self.pending_explorer = None;
        }
    }

    /// Always Select Opened File: highlight the active file's row and scroll to it, once per ticket; a hidden explorer
    /// stays hidden.
    pub(crate) fn sync_follow(&mut self) {
        let Some((path, ticket)) = self.session.state().tree_follow() else { return };
        if ticket <= self.follow_seen { return; }
        self.follow_seen = ticket;
        if let Some(at) = self.session.state().tree_rows().position(|r| r.path == path) {
            self.tree_at = at;
            self.tree_seen = usize::MAX;
            self.tree_top = self.tree_top.min(at);
        }
    }

    /// Show and select the row the session asked for, once per ticket.
    pub(crate) fn sync_reveal(&mut self) {
        let Some((path, ticket)) = self.session.state().tree_reveal() else { return };
        if ticket <= self.reveal_seen { return; }
        self.reveal_seen = ticket;
        if let Some(at) = self.session.state().tree_rows().position(|r| r.path == path) {
            self.tree_at = at;
            self.tree_seen = usize::MAX; // revealed even if it was already the highlight
            self.tree_shown = true;
            self.tree_top = self.tree_top.min(at);
            if self.session.state().archive_tree().is_virtual(&path) && !self.session.state().archive_tree().is_member(&path) {
                self.focus = Focus::Tree;
            }
        }
    }

    pub fn dispatch(&mut self, command: Command) {
        if !matches!(command, Command::ColourResults(_)) {
            self.hover = None;
        }
        match &command {
            Command::ScrollRows(delta) if self.scroll_preview(self.session.state().focused_pane(), Some(*delta), 0) => return,
            Command::Scroll(row) if self.scroll_preview(self.session.state().focused_pane(), None, *row) => return,
            _ => {}
        }
        let preview_positions = self.preview_positions();
        let reset_preview_position = matches!(
            command,
            Command::Back
                | Command::Forward
                | Command::GoToLine(_)
                | Command::ToggleMarkdownSource
                | Command::FindStep { .. }
                | Command::StepBookmark { .. }
                | Command::GoToPlace(_)
                | Command::OpenAt { .. }
                | Command::JumpMnemonic(_)
        );
        if let Command::OpenResult(index) = &command
            && let Some(path) = self
                .session
                .state()
                .results()
                .and_then(|r| r.target(*index))
        {
            for tab in self
                .session
                .state()
                .tabs()
                .iter()
                .filter(|tab| tab.source() == path)
            {
                self.preview_scroll.remove(&tab.id());
            }
        }
        let navigates = matches!(
            command,
            Command::Open(_)
                | Command::OpenRetained(_)
                | Command::OpenArchiveEntry(_)
                | Command::NewScratch(_)
                | Command::OpenScratch(_)
                | Command::ActivateTree { .. }
                | Command::OpenAt { .. }
                | Command::ActivateTab(_)
                | Command::Close
                | Command::CloseTab(_)
                | Command::CloseTabs { .. }
                | Command::OpenRoot(_)
        );
        let results = matches!(
            command,
            Command::CheckProjectSyntax
                | Command::ShowProblems
                | Command::Outline
                | Command::ListMatches
                | Command::FindDeclarations(_)
                | Command::Symbols(_)
                | Command::FileSymbols
                | Command::Search { .. }
                | Command::RerunSearch
                | Command::Usages
                | Command::CallHierarchy(_)
                | Command::TypeHierarchy(_)
        );
        let show_results = matches!(command, Command::ToggleResults);
        // Another list, or another result of this one: the highlighted row follows its selection.
        let reselect = matches!(command, Command::ResultsHistory { .. } | Command::StepResult { .. } | Command::ToggleResults);
        if matches!(&command, Command::OpenRoot(_)) {
            self.remember_explorer();
        }
        let workspace = self.session.state().workspace_revision();
        let tree_revision = self.session.state().tree_revision();
        let terminal_focus = self.session.state().terminal().focused();
        let mut effect = self.session.dispatch(command);
        if terminal_focus != self.session.state().terminal().focused() && self.layout.terminal.area.bottom().max(self.layout.agents.area.bottom()) < 7 { self.layout.invalidate_source(); }
        if let Some(ticket) = self.session.external_ready() {
            let delivery = self.session.dispatch(Command::TakeExternal { ticket });
            effect.repaint |= delivery.repaint;
            effect.external = delivery.external.or(effect.external);
        }
        self.sync_workspace(workspace);
        if self.session.state().tree_revision() != tree_revision {
            self.pending_explorer = None;
            self.tree_shown = true;
            self.tree_at = self.session.state().active_in_tree().and_then(|path| self.session.state().tree_rows().position(|r| r.path == path)).unwrap_or(0);
        }
        self.sync_reveal();
        self.sync_follow();
        if let Some(plan) = effect.external { self.start(plan.launch,plan.toast); }
        self.take_test_difference();
        if let Some(copy) = effect.copy {
            self.copy = Some(copy);
            self.copy_ticket = effect.copy_ticket;
            self.session.dispatch(Command::Notice("Copied to terminal clipboard".into()));
        }
        if navigates {
            self.drag = None;
            self.crumb_at = 0;
        }
        if reset_preview_position && let Some(tab) = self.session.state().active() {
            self.preview_scroll.remove(&tab.id());
        }
        self.invalidate_preview_positions(preview_positions);
        self.sync_preview_selection();
        if results {
            self.results_at = 0;
            self.results_top = 0;
            self.focus = Focus::Results;
        }
        if reselect && let Some(r) = self.session.state().results() {
            self.results_at = r.selected().and_then(|i| r.row_of_hit(i)).unwrap_or(0);
        }
        // Shown results take the keys; hidden or closed ones give them back to the text.
        if self.focus == Focus::Results && self.session.state().results().is_none() {
            self.focus = Focus::Text;
        } else if show_results && self.session.state().results().is_some() {
            self.focus = Focus::Results;
        }
        self.clamp();
        self.sync_change_inspector();
        self.sync_run_dialog();
        self.sync_tools_page();
        self.sync_evaluate_window();
    }
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.source_redraw { Some(Instant::now()) } else { self.hover.map(|h| h.due).into_iter().chain(self.test_panel.clock).min() }
    }
    fn hover_current(&self, hover: Hover) -> bool {
        self.modal.is_none()
            && self.session.state().hover_asks()
            && self.layout.panes.iter()
                .filter_map(|pane| pane.source_view(self))
                .any(|view| {
                    view.tab().id() == hover.tab
                        && view.snapshot().key().version == hover.version
                        && view.tab().top_line() == hover.top
                })
    }
    pub fn tick(&mut self, now: Instant) -> bool {
        // A run's time moves on.
        let clock = self.test_panel.clock.take_if(|due| now >= *due).is_some();
        let repaint = std::mem::take(&mut self.source_redraw) || clock;
        let Some(hover) = self.hover else {
            return repaint;
        };
        if !self.hover_current(hover) {
            self.hover = None;
            return repaint;
        }
        if now < hover.due {
            return repaint;
        }
        self.hover = None;
        self.dispatch(Command::DocumentationAt {
            tab: hover.tab,
            offset: hover.offset,
        });
        true
    }
    pub fn apply(&mut self, completion: Completion) -> bool {
        let theme = self.highlighted_theme();
        let branch_selection = matches!(&completion, Completion::Branches { .. }).then(|| {
            self.modal.as_ref().and_then(|m| {
                let (query, row) = match &m.kind {
                    Prompt::Branches => (&m.input, m.at),
                    Prompt::BranchMenu { query, row, .. } => (query, *row),
                    _ => return None,
                };
                self.session.state().branch_rows(query).into_iter().nth(row)
                    .map(|r| (query.clone(), r.section, r.target))
            })
        }).flatten();
        let tree_path = self.session.state().tree_rows().nth(self.tree_at).map(|r| r.path.clone());
        let tree_parent = tree_path.as_deref().and_then(|path| self.session.state().archive_tree().parent(path));
        let tree_revision = self.session.state().tree_revision();
        let restoring = self.pending_explorer.is_some();
        let results_id = self.session.state().results().map(|r| r.id());
        let preview_positions = self.preview_positions();
        let workspace = self.session.state().workspace_revision();
        let mut effect = self.session.dispatch(completion);
        // A cached list can refresh while the user is selecting a row. Follow the target, not the old
        // numeric index; Recent and Local may contain the same branch. Hit rows belong to the old paint
        // until the next draw and must not activate a different branch in the refreshed list.
        if effect.repaint && let Some((query, section, target)) = branch_selection {
            let rows = self.session.state().branch_rows(&query);
            let at = rows.iter().position(|r| r.section == section && r.target == target)
                .or_else(|| rows.iter().position(|r| r.target == target));
            if let Some(m) = self.modal.as_mut() {
                match &mut m.kind {
                    Prompt::Branches => {
                        m.at = at.unwrap_or(0);
                        if at.is_none() { m.top = 0; }
                        m.reveal_selection = true;
                    }
                    Prompt::BranchMenu { row, .. } => *row = at.unwrap_or(0),
                    _ => {}
                }
            }
            self.layout.modal_items.clear();
        }
        if let Some(ticket) = self.session.external_ready() {
            let delivery = self.session.dispatch(Command::TakeExternal { ticket });
            effect.repaint |= delivery.repaint;
            effect.external = delivery.external.or(effect.external);
        }
        if let Some(id) = theme {
            self.select_theme_row(&id);
        }
        self.sync_workspace(workspace);
        if self.session.state().tree_revision() != tree_revision {
            self.pending_explorer = None;
            self.tree_shown = true;
            self.tree_at = self.session.state().active_in_tree().and_then(|path| self.session.state().tree_rows().position(|r| r.path == path)).unwrap_or(0);
        } else if !restoring && let Some(path) = tree_path
            && self.session.state().tree_rows().nth(self.tree_at).is_none_or(|r| r.path != path) {
            self.tree_at = self.session.state().tree_rows().position(|r| r.path == path)
                .or_else(|| tree_parent.and_then(|parent| self.session.state().tree_rows().position(|row| row.path == parent))).unwrap_or(0);
        }
        self.sync_reveal();
        self.sync_follow();
        if self.session.state().results().map(|r| r.id()) != results_id {
            self.results_at = 0;
            self.results_top = 0;
        }
        self.invalidate_preview_positions(preview_positions);
        if self.hover.is_some_and(|h| !self.hover_current(h)) {
            self.hover = None;
        }
        if let Some(plan) = effect.external { self.start(plan.launch,plan.toast); }
        self.take_test_difference();
        if let Some(copy) = effect.copy {
            self.copy = Some(copy);
            self.copy_ticket = effect.copy_ticket;
        }
        self.sync_preview_selection();
        self.clamp();
        self.show_documentation();
        effect.repaint
    }
    pub(crate) fn show_documentation(&mut self) {
        // The core's commit popup opens, follows and closes its dialog.
        for (kind, title, now) in [(Details::Workspace, "Edit Preview · A applies · Esc cancels · 1–9 toggle files", self.session.workspace_preview().map(|p|p.text())), (Details::Commit, "Commit", self.session.commit_text()), (Details::Checkout, "Checkout", self.session.checkout_text()), (Details::Trust, code_core::session::TRUST_TITLE, self.session.trust_text())] {
            match (now, self.modal.as_mut()) {
                (Some(text), Some(Modal { kind: Prompt::Details { kind: k, body, .. }, .. })) if *k == kind => *body = text,
                (None, Some(Modal { kind: Prompt::Details { kind: k, .. }, .. })) if *k == kind => {
                    if kind == Details::Workspace { self.focus = Focus::Text; }
                    self.modal = None;
                },
                (Some(body), None) => self.prompt(Prompt::Details { title, body, logo: false, kind }),
                _ => {}
            }
        }
        // The core's Run/Debug Configurations dialog opens and closes this one.
        self.sync_run_dialog();
        self.sync_tools_page();
        self.sync_evaluate_window();
        // The core's Git Branches popup opens and closes its list.
        match (self.session.state().branches().is_some(), self.modal.as_ref().map(|m| &m.kind)) {
            (true, None) => self.prompt(Prompt::Branches),
            (false, Some(Prompt::Branches | Prompt::BranchMenu { .. })) => self.modal = None,
            _ => {}
        }
        if self.modal.is_none()
            && let Some(doc) = self.session.state().documentation()
        {
            self.prompt(Prompt::Details { title: doc.title, body: doc.preview.doc.text.clone(), logo: false, kind: Details::Text });
        }
    }
    fn open_root(&mut self, path: PathBuf) {
        self.dispatch(Command::OpenRoot(path));
    }
    /// Whether file names show Nerd Font file-type glyphs (the File Icons setting, on by default).
    pub fn nerd_icons(&self) -> bool {
        self.icons_override.unwrap_or_else(|| self.session.state().file_icons())
    }
    /// `label`, or "Copied" for a Copy button that just copied.
    pub(crate) fn copy_label(&self, label: &'static str) -> &'static str {
        if self.copied && matches!(label, "Copy" | "Copy Revision") { "Copied" } else { label }
    }

    pub fn run(&mut self, id: CommandId) {
        // A command the host hides runs from no button, key or menu either.
        if self.session.state().hidden(id) { return; }
        // Copy copies the selected variable's value while a variables list has the keys.
        let id = if id == CommandId::Copy && self.debug_value_has_keys() { CommandId::CopyDebugValue } else { id };
        if matches!(id, CommandId::CopyRevision | CommandId::CopyActivityLog | CommandId::CopyServerDetails) && self.session.disabled(id).is_none() {
            self.run_command(id);
            self.copied = true;
            return;
        }
        self.run_command(id);
        // Show Debugger hands the keys to its evaluate line, ready to type.
        if id == CommandId::ShowDebugger && self.debug_shown() { self.focus_debug_evaluate(); }
    }

    /// Says whether the Debug window has the keys: Stop and Rerun then mean the program it shows.
    pub(crate) fn say_debug_keys(&mut self) {
        let on = self.focus == Focus::Results && self.debug_shown();
        self.session.set_debug_keys(on);
    }

    pub(crate) fn run_command(&mut self, id: CommandId) {
        self.say_debug_keys();
        if id == CommandId::PasteTerminalPath && let Some(command) = self.terminal_path_target.take() {
            if let Some(why) = self.session.disabled(id) { return self.dispatch(Command::Notice(why.into())); }
            match command {
                Ok(command) => self.dispatch(command),
                Err(why) => self.dispatch(Command::Notice(why)),
            }
            return;
        }
        if matches!(id, CommandId::ShowTerminal | CommandId::FocusTerminal | CommandId::NewTerminal
            | CommandId::ShowAgentPanel | CommandId::FocusAgent | CommandId::StartClaudeCode | CommandId::StartPi | CommandId::NextTerminal | CommandId::PreviousTerminal) { self.log_focus = false; }
        if id == CommandId::ToggleActivityLog {
            self.log_focus = !self.session.state().activity_log_shown();
            self.log_scroll = 0;
        }
        // A command acts on the explorer's highlighted row, which only this adapter knows.
        if id.targets_explorer() {
            self.remember_explorer();
        }
        // Toggling flips what is shown, then the setting alone decides.
        if id == CommandId::FileIcons {
            let on = !self.nerd_icons();
            self.icons_override = None;
            return self.dispatch(Command::SetFileIcons(on));
        }
        match self.session.action(id) {
            CatalogAction::Disabled(why) => self.dispatch(Command::Notice(why.into())),
            CatalogAction::Command(command) => {
                if self.preview_command(&command) {
                    return;
                }
                self.dispatch(command);
                // The code a canvas opens takes the keys.
                #[cfg(feature = "ai")]
                if id == CommandId::OpenCanvasCode { self.leave_panels(); }
                if id == CommandId::LocateFile {
                    self.tree_shown = true;
                    self.focus = Focus::Tree;
                    self.tree_at = self.session.state().active_in_tree().and_then(|path| self.session.state().tree_rows().position(|r| r.path == path)).unwrap_or(0);
                    self.tree_seen = usize::MAX; // revealed even if it was already the highlight
                    self.clamp();
                }
            }
            CatalogAction::Interface(action) => self.interface(action),
        }
    }
    fn preview_positions(&self) -> Vec<(TabId, usize)> {
        self.session
            .state()
            .tabs()
            .iter()
            .filter(|tab| self.preview_scroll.contains_key(&tab.id()))
            .map(|tab| (tab.id(), tab.top_line()))
            .collect()
    }
    fn invalidate_preview_positions(&mut self, before: Vec<(TabId, usize)>) {
        for (id, top) in before {
            if self
                .session
                .state()
                .tabs()
                .iter()
                .find(|tab| tab.id() == id)
                .is_none_or(|tab| tab.top_line() != top)
            {
                self.preview_scroll.remove(&id);
            }
        }
    }
    /// Scroll pane `pane`'s preview by `delta` layout rows, or to row `absolute`; the source follows when the pane is
    /// focused (a session scroll moves the active tab). Whether `pane` shows a preview.
    fn scroll_preview(&mut self, pane: u8, delta: Option<isize>, absolute: usize) -> bool {
        let state = self.session.state();
        let focused = pane == state.focused_pane();
        let Some(pane) = self
            .layout
            .panes
            .iter()
            .find(|p| p.pane == pane && p.preview)
        else {
            return false;
        };
        let Some(tab) = state.shown(pane.pane) else {
            return false;
        };
        if !matches!(self.session.state().view(tab.id()).and_then(|v| v.rendering()), Some(Rendering::Preview(_))) {
            return false;
        }
        let current = self
            .preview_scroll
            .get(&tab.id())
            .filter(|(source, _)| state.view(tab.id()).is_some_and(|v| source.matches(&v)))
            .map_or(pane.preview_top, |(_, top)| *top);
        let top = match delta {
            Some(delta) => current.saturating_add_signed(delta),
            None => absolute,
        }
        .min(
            pane.preview_total
                .saturating_sub(pane.text.height.max(1) as usize),
        );
        let source = pane.preview_source_lines.get(top).copied().unwrap_or(0);
        if let Some(view) = state.view(tab.id()) { self.preview_scroll.insert(tab.id(), (PreviewSource::new(&view), top)); }
        if focused { self.session.dispatch(Command::Scroll(source)); }
        true
    }
    fn sync_preview_selection(&mut self) {
        let state = self.session.state();
        self.preview_scroll.retain(|id, (source, _)| state.tabs().iter().any(|tab| tab.id() == *id
            && (!tab.loaded() || state.view(*id).is_some_and(|v| source.matches(&v)))));
        if let Some((id, source, _)) = &self.preview_selection {
            let current = state.active().is_some_and(|tab| tab.id() == *id)
                && state.view(*id).is_some_and(|view| source.matches(&view) && matches!(view.rendering(), Some(Rendering::Preview(_))));
            if !current { self.preview_selection = None; self.drag = None; }
        }
    }
    fn preview_command(&mut self, command: &Command) -> bool {
        if !matches!(command, Command::SelectAll | Command::Copy) {
            return false;
        }
        let Some(tab) = self.session.state().active() else {
            return false;
        };
        let (Some(view), Some(Rendering::Preview(preview))) = (self.session.state().view(tab.id()), self.session.state().view(tab.id()).and_then(|v| v.rendering()))
        else {
            return false;
        };
        let (id, source) = (tab.id(), PreviewSource::new(&view));
        if matches!(command, Command::SelectAll) {
            self.preview_selection = Some((
                id,
                source,
                Selection {
                    anchor: 0,
                    head: preview.doc.text.len(),
                },
            ));
        } else {
            let text = self
                .preview_selection.as_ref()
                .filter(|(tab, source, _)| *tab == id && source.matches(&view))
                .and_then(|(_, _, s)| preview.doc.text.get(s.range()))
                .unwrap_or_default()
                .to_owned();
            self.dispatch(Command::CopyText(text));
        }
        true
    }
    /// Starts `launch` detached (a terminal editor gets its own window, as in Lenz Diff); a failure, or else
    /// `toast`, shows with the core's messages.
    fn start(&mut self, launch: lenz_content::open::Launch, toast: Option<String>) {
        #[cfg(test)]
        let started = { self.launched.push(launch.clone()); Ok::<(), std::io::Error>(()) };
        #[cfg(not(test))]
        let started = lenz_content::open::spawn(&launch);
        if let Some(message) = started.err().map(|e| format!("Cannot start {}: {e}", launch.program)).or(toast) {
            self.dispatch(Command::Notice(message));
        }
    }
    /// One key or menu step of a panel's size, within the limits its drag keeps: two explorer columns, or a
    /// twentieth of the height (results) or the panel (split). A hidden explorer is shown first.
    /// The share the panels at the bottom have of their room, in thousandths: as remembered, else as laid out now.
    fn terminal_share(&self) -> u32 {
        let shown = self.bottom_panel().map_or(0, |t| u32::from(t.area.height) * 1000 / u32::from(t.room.height));
        self.session.state().layout().terminal_permille.unwrap_or(shown)
    }

    /// A panel of terminals at the bottom: only there it has a room.
    fn bottom_panel(&self) -> Option<&crate::terminal::Geometry> {
        [&self.layout.terminal, &self.layout.agents].into_iter().find(|t| !t.room.is_empty())
    }

    fn resize_panel(&mut self, panel: code_core::actions::Panel, grow: bool) {
        use code_core::actions::Panel;
        let mut layout = self.session.state().layout();
        let step = |now: u32, unit: u32, lo: u32, hi: u32| if grow { now + unit } else { now.saturating_sub(unit) }.clamp(lo, hi.max(lo));
        match panel {
            Panel::Explorer if !self.tree_shown => { self.tree_shown = true; self.remember_explorer(); return; }
            Panel::Explorer if self.layout.tree.width == 0 => return,
            Panel::Explorer => layout.explorer_columns = Some(step(u32::from(self.layout.tree.width), 2, 12, u32::from(self.layout.reading.right().saturating_sub(self.layout.tree.x)).saturating_sub(24))),
            Panel::Results => {
                let main = self.layout.reading.union(self.layout.results);
                let now = layout.results_permille.unwrap_or(u32::from(self.layout.results.height) * 1000 / u32::from(main.height.max(1)));
                layout.results_permille = Some(step(now, 50, 50, 950));
            }
            Panel::FirstPane => layout.split_permille = Some(step(layout.split_permille.unwrap_or(500), 50, 100, 900)),
            Panel::Terminal => {
                layout.terminal_permille = Some(step(self.terminal_share(), 50, 50, 950));
            }
            Panel::Agents => match self.session.state().agent_step(grow) {
                Some(share) => layout.agent_permille = Some(share),
                None => return,
            },
        }
        self.dispatch(Command::SetLayout(layout));
    }
    fn interface(&mut self, action: InterfaceAction) {
        let kind = match action {
            InterfaceAction::Resize { panel, grow } => return self.resize_panel(panel, grow),
            InterfaceAction::CloseWindow => { self.quit = true; return; }
            InterfaceAction::QuitAll => { self.quit_all = true; return; }
            InterfaceAction::Open => Prompt::Open,
            InterfaceAction::GoToCanvas => {
                #[cfg(feature = "ai")]
                self.show_result();
                return
            }
            InterfaceAction::PasteTerminalPath => Prompt::TerminalPath,
            InterfaceAction::WorkspaceInput { rename } => Prompt::WorkspaceInput { rename },
            InterfaceAction::StartAgent | InterfaceAction::MoveAgentPanel => {
                let (of, entries) = if action == InterfaceAction::StartAgent { (CommandId::StartAgent, self.session.agent_menu()) } else { (CommandId::MoveAgentPanel, self.session.agent_side_menu()) };
                let (x, y) = self.layout.controls.iter().find(|(id, _)| *id == of).map_or((0, 1), |(_, r)| (r.x, r.y + 1));
                Prompt::Context { x, y, entries }
            }
            InterfaceAction::RenameTerminal(id) => Prompt::RenameTerminal { id },
            InterfaceAction::CreateTest => Prompt::CreateTest,
            InterfaceAction::NewScratch => Prompt::NewScratch,
            InterfaceAction::ScratchFiles => {
                match self.session.scratch_files() {
                    Ok(files) => Prompt::ScratchFiles(files),
                    Err(why) => return self.dispatch(Command::Notice(format!("Scratch files: {why}"))),
                }
            },
            InterfaceAction::SaveAs => match self.session.state().active() {
                Some(tab) => Prompt::SaveAs(tab.id()),
                None => return,
            },
            InterfaceAction::Create(kind) => match self.session.create_target() {
                // The highlighted row is the folder to create in: remember it before asking the core.
                Some(dir) => Prompt::Create { kind, dir },
                None => return self.dispatch(Command::Notice("No folder is open".into())),
            },
            InterfaceAction::PasteExplorerEntry => match self.session.paste_entry_request() {
                Ok(request) if request.several() => return self.dispatch(Command::PasteExplorerEntry { request, name: String::new() }),
                Ok(request) => Prompt::PasteEntry(request),
                Err(why) => return self.dispatch(Command::Notice(why.into())),
            },
            InterfaceAction::ExplorerHistory => {
                match self.session.explorer_history_launch(&self.exe(), true) {
                    Ok(launch) => self.foreground = Some(launch),
                    Err(why) => self.dispatch(Command::Notice(why)),
                }
                return;
            }
            InterfaceAction::Relocate(kind) => match Some(self.session.explorer_targets()).filter(|from| !from.is_empty()) {
                Some(from) => Prompt::Relocate { kind, from },
                None => return self.dispatch(Command::Notice("Highlight a file or folder in the explorer".into())),
            },
            InterfaceAction::ConfirmDelete(removal) => match Some(self.session.explorer_targets()).filter(|from| !from.is_empty()) {
                Some(from) => Prompt::ConfirmDelete { removal, from },
                None => return self.dispatch(Command::Notice("Highlight a file or folder in the explorer".into())),
            },
            InterfaceAction::OpenFolder => Prompt::OpenFolder,
            InterfaceAction::Project(project) => match project {
                code_core::projects::Action::New => { self.new_view = true; return; }
                code_core::projects::Action::OpenFolder => Prompt::OpenFolderInProjectTab,
                code_core::projects::Action::Close => { self.quit = true; return; }
                code_core::projects::Action::Next | code_core::projects::Action::Previous | code_core::projects::Action::ToggleSideBySide => {
                    self.project_request = Some(project);
                    return;
                }
            },
            InterfaceAction::OpenInEditor | InterfaceAction::OpenWithDefaultApp => {
                let default_app = action == InterfaceAction::OpenWithDefaultApp;
                match self.session.external_command(&lenz_content::open::Host::current(), lenz_content::appearance::editor().as_deref(), default_app) {
                    Ok(command) => self.dispatch(command),
                    Err(why) => self.dispatch(Command::Notice(why.into())),
                }
                return;
            }
            InterfaceAction::NewBranch => Prompt::NewBranch { from: None, checkout: true },
            InterfaceAction::CheckoutRevision => Prompt::Revision,
            InterfaceAction::CompareWithBase => return self.git_diff(&code_core::branches::GitDiff::BaseBranch),
            InterfaceAction::CompareSelected => {
                let exe = self.exe();
                match self.session.compare_selected_launch(&exe, true) {
                    Ok(launch) => { self.dispatch(Command::Notice(code_core::external::COMPARISON_NOTICE.into())); self.foreground = Some(launch); },
                    Err(e) => self.dispatch(Command::Notice(e)),
                }
                return;
            }
            InterfaceAction::ShowTestDifference => {
                let exe = self.exe();
                match self.session.test_difference_launch(&exe, true) {
                    Ok(launch) => self.foreground = Some(launch),
                    Err(e) => self.dispatch(Command::Notice(e)),
                }
                return;
            }
            InterfaceAction::ShowLocalChanges => return self.git_diff(&code_core::branches::GitDiff::LocalChanges),
            InterfaceAction::ShowBranchChanges => return self.git_diff(&code_core::branches::GitDiff::BranchChanges(None)),
            InterfaceAction::ResolveConflicts => {
                let exe = self.exe();
                match self.session.merge_launch(&exe, true) {
                    Ok(launch) => self.foreground = Some(launch),
                    Err(e) => return self.dispatch(Command::Notice(e)),
                }
                return;
            }
            InterfaceAction::ShowCommitDiff => {
                let exe = self.exe();
                let launch = self.session.commit_diff_launch(&exe, true);
                self.dispatch(Command::CloseCommit);
                match launch {
                    Ok(launch) => self.foreground = Some(launch),
                    Err(e) => return self.dispatch(Command::Notice(e)),
                }
                return;
            }
            InterfaceAction::Paste => return self.dispatch(Command::Notice("Use terminal Paste (usually Ctrl+Shift+V); bracketed paste inserts one transaction".into())),
            InterfaceAction::CompareWith => {
                let row = (self.focus == Focus::Tree).then(|| self.session.state().tree_rows().nth(self.tree_at).map(|r| r.path.clone())).flatten();
                match self.session.compare_source(row.as_deref()) {
                    Ok(left) => Prompt::Compare(left),
                    Err(why) => return self.dispatch(Command::Notice(why.into())),
                }
            }
            InterfaceAction::OpenRecent => {
                // The branches may have moved since they were read.
                self.dispatch(Command::RefreshRecentBranches);
                Prompt::RecentRoots
            }
            InterfaceAction::FindFile => return self.open_navigation(Scope::Files),
            InterfaceAction::SearchEverywhere => return self.open_navigation(Scope::All),
            InterfaceAction::FindSymbol => return self.open_navigation(Scope::Symbols),
            InterfaceAction::FindAction => return self.open_navigation(Scope::Actions),
            InterfaceAction::SearchProject => Prompt::Search,
            InterfaceAction::FindInFile => Prompt::Find,
            InterfaceAction::ToggleReplace => return self.toggle_replace(),
            // F6 in the find prompt: the text takes the keys and the find stays.
            InterfaceAction::FindToEditor => {
                if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Find) { self.close_modal(); }
                return;
            }
            InterfaceAction::GoToLine => Prompt::GoTo,
            InterfaceAction::FindDeclarations => Prompt::Declarations,
            InterfaceAction::Symbols => Prompt::Symbols,
            InterfaceAction::SetBookmarkMnemonic => Prompt::Mnemonic,
            InterfaceAction::ShowBookmarks => Prompt::Places(PlaceList::Bookmarks),
            InterfaceAction::RecentFiles => return self.open_navigation(Scope::Recent),
            InterfaceAction::Choose(scope) => return self.open_navigation(scope),
            InterfaceAction::RecentLocations => Prompt::Places(PlaceList::RecentLocations),
            InterfaceAction::ChooseTheme => {
                self.dispatch(Command::Theme(ThemeCommand::OpenChooser));
                Prompt::Themes
            }
            InterfaceAction::ServerRuntime => {
                self.dispatch(Command::OpenServerRuntime);
                Prompt::ServerRuntime
            }
            InterfaceAction::ConfigureSqlMetadata => Prompt::SqlMetadata,
            InterfaceAction::WorkspaceRoot => Prompt::WorkspaceRoot,
            InterfaceAction::MavenProfiles => Prompt::MavenProfiles,
            InterfaceAction::LanguageServer => Prompt::LanguageServer,
            InterfaceAction::EditingPreferences => Prompt::Details { title: "Editing preferences", body: self.session.editing_preferences_details(), logo: false, kind: Details::Text },
            InterfaceAction::SqlDialect => Prompt::Details { title: "SQL dialect", body: self.session.sql_dialect_details(), logo: false, kind: Details::Sql },
            InterfaceAction::Problems => Prompt::Details { title: "Problems", body: self.session.problems_details(), logo: false, kind: Details::Text },
            InterfaceAction::Keymap => Prompt::Keymap,
            InterfaceAction::ServerDetails | InterfaceAction::StatusDetails => {
                let (title, details) = if action == InterfaceAction::ServerDetails {
                    ("Server details", self.session.language_server_details())
                } else {
                    ("Status details", self.session.status_details())
                };
                Prompt::Details { title, body: details, logo: false, kind: Details::Text }
            },
            InterfaceAction::About => Prompt::Details { title: code_core::chrome::ABOUT_TITLE, body: code_core::chrome::about(), logo: true, kind: Details::Text },
            InterfaceAction::NewWindow => {
                self.new_view = true;
                return;
            }
            InterfaceAction::ToggleExplorer => {
                self.tree_shown = !self.tree_shown;
                self.remember_explorer();
                if !self.tree_shown && self.focus == Focus::Tree {
                    self.focus = Focus::Text;
                }
                return;
            }
            InterfaceAction::FocusBreadcrumbs => {
                self.focus = Focus::Breadcrumbs;
                self.crumb_at = self
                    .session
                    .state()
                    .breadcrumbs_for(self.session.state().focused_pane())
                    .map_or(0, |b| b.crumbs.len().saturating_sub(1));
                return;
            }
        };
        self.prompt(kind);
    }
    /// Run a find box command from its keys or marks: the prompt follows what it changes (closing, the query the
    /// history walked to, the selections Select All Matches made).
    pub(crate) fn find_command(&mut self, id: CommandId) {
        match id {
            CommandId::CloseFind => {
                self.close_modal();
                self.dispatch(Command::CloseFind);
            }
            CommandId::ToggleReplace => self.toggle_replace(),
            CommandId::FindHistoryBack | CommandId::FindHistoryForward => {
                self.run(id);
                let query = self.session.state().active().and_then(|t| t.find()).map(|f| f.query().to_owned());
                if let (Some(m), Some(query)) = (self.modal.as_mut(), query) {
                    (m.input, m.caret, m.selected, m.editors[0]) = (query, None, false, None);
                }
            }
            CommandId::SelectAllMatches => {
                self.run(id);
                // The new selections take the keys; the matches stay drawn.
                if self.session.state().active().is_some_and(|t| t.selections().count() > 1) { self.close_modal(); }
            }
            // As before: list every match, the prompt keeping the keys and the text its focus.
            CommandId::ListMatches => {
                let focus = self.focus;
                self.dispatch(Command::ListMatches);
                self.focus = focus;
            }
            id => {
                if let Some(why) = self.session.disabled(id) {
                    return self.dispatch(Command::Notice(format!("{}: {why}", id.label())));
                }
                self.run(id);
            }
        }
    }

    /// Ctrl+H (or the chevron): find with its replace row shown and given the keys; again from that row, the row
    /// closes and the query takes the keys.
    pub(crate) fn toggle_replace(&mut self) {
        if let Some(m) = self.modal.as_mut().filter(|m| m.kind == Prompt::Find) {
            if m.secondary_focus && self.session.replace_open() {
                m.secondary_focus = false;
                self.dispatch(Command::SetReplaceOpen(false));
            } else {
                m.secondary_focus = true;
                self.dispatch(Command::SetReplaceOpen(true));
            }
            return;
        }
        self.prompt(Prompt::Find);
        self.dispatch(Command::SetReplaceOpen(true));
        if let Some(m) = self.modal.as_mut() { m.secondary_focus = true; }
    }

    pub(crate) fn prompt(&mut self, kind: Prompt) {
        self.terminal_path_target = None;
        self.terminal_drag = None;
        if !matches!(kind, Prompt::Details { .. }) {
            self.dispatch(Command::CloseDocumentation);
        }
        let mut input = String::new();
        let mut secondary = String::new();
        let mut error = None;
        match kind {
            Prompt::Find => {
                self.dispatch(Command::OpenFind { replace: false });
                input = self.session.state().active().and_then(|t| t.find()).map(|f| f.query().to_owned()).unwrap_or_default();
                secondary = self.session.replace_text().to_owned();
            }
            Prompt::Search => {
                if let Some(results) = self.session.state().results() {
                    input = results.query().into();
                    secondary = results.pattern().into();
                }
            }
            Prompt::ServerRuntime => {
                input = self
                    .session
                    .state()
                    .server_runtime()
                    .and_then(|m| m.configured.as_ref())
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
            }
            Prompt::SqlMetadata => input = self.session.sql_metadata_source().into(),
            Prompt::MavenProfiles => input = self.session.maven_project().map(|p| p.active.join(", ")).unwrap_or_default(),
            Prompt::WorkspaceRoot => {
                input = self
                    .session
                    .state()
                    .provider()
                    .and_then(|v| v.root)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            }
            Prompt::Places(_) => self.dispatch(Command::CheckPlaces),
            Prompt::SaveAs(_) => {
                let (dir, name) = self.session.save_as_start();
                input = dir.join(name.unwrap_or_default()).display().to_string();
            }
            Prompt::WorkspaceInput { rename } => input = if rename { self.session.find_seed() } else { self.session.replace_text().to_owned() },
            Prompt::RenameTerminal { id, .. } => input = self.session.state().terminal().tabs().iter().find(|tab| tab.id() == id).map_or(String::new(), |tab| tab.label().into()),
            Prompt::CreateTest => input = self.session.create_test_proposal().map(|(path, _)| path).unwrap_or_default(),
            Prompt::PasteEntry(ref request) => input = self.session.paste_entry_start(request),
            Prompt::Relocate { kind, ref from } => input = self.session.relocate_start(kind, from),
            Prompt::ConfirmDelete { removal, ref from } => error = self.session.delete_refusal(removal, from),
            _ => {}
        }
        let selected = matches!(kind, Prompt::WorkspaceInput { .. } | Prompt::RenameTerminal { .. } | Prompt::Search | Prompt::Find) && !input.is_empty();
        let at = if kind == Prompt::LanguageServer { self.session.language_server_initial_action() } else { 0 };
        self.modal = Some(Modal {
            kind,
            input,
            secondary,
            secondary_focus: false,
            at,
            top: 0,
            reveal_selection: true,
            error,
            capture: None,
            selected,
            caret: None,
            editors: [None; 2],
        });
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == Prompt::Themes)
        {
            self.select_theme_row(&self.session.theme_id());
        }
        self.drag = None;
        self.hover = None;
    }
    pub(crate) fn open_menu(&mut self, group: Option<CommandGroup>, at: usize) {
        self.prompt(Prompt::Menu(group));
        if let Some(modal) = &mut self.modal {
            modal.at = at;
        }
    }
    pub(crate) fn open_navigation(&mut self, scope: Scope) {
        self.close_modal();
        self.prompt(Prompt::Navigation);
        self.dispatch(Command::SearchEverywhere {
            scope,
            query: String::new(),
        });
    }
    fn navigation_scope(&mut self, scope: Scope) {
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        modal.at = 0;
        modal.top = 0;
        modal.reveal_selection = true;
        let query = modal.input.clone();
        self.dispatch(Command::SearchEverywhere { scope, query });
    }
    fn modal_visible_rows(&self) -> usize {
        (self.layout.modal_rows.height as usize).max(1)
    }
    fn modal_len(&self) -> usize {
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == Prompt::Navigation)
        {
            self.session
                .state()
                .navigation()
                .map_or(0, |s| s.rows.len())
        } else {
            self.choices().len()
        }
    }
    fn accept_navigation(&mut self, revision: u64, index: usize) {
        // a heading names no row
        let Some(&index) = self.navigation_order().get(index) else { return };
        let Some(chosen) = self.session.navigation_choice(revision, index) else {
            return;
        };
        if let Chosen::Command(command @ Command::ActivateNavigation { .. }) = chosen {
            return self.dispatch(command);
        }
        self.close_modal();
        self.focus = Focus::Text;
        match chosen {
            Chosen::Command(command) => self.dispatch(command),
            Chosen::Action(id) => self.run(id),
        }
    }
    /// Stops the program of the configuration in the list's row `at`, if one runs.
    fn navigation_stop(&mut self, at: usize) {
        let Some(&index) = self.navigation_order().get(at) else { return };
        let stop = self.session.state().navigation().and_then(|n| self.session.navigation_stop(n.revision, index));
        if let Some(stop) = stop { self.dispatch(stop); }
    }
    fn choose_open_project(&mut self,choice:code_core::projects::OpenChoice) {
        if let Some(prompt)=self.session.open_project_prompt() { let ticket=prompt.ticket; self.dispatch(Command::ChooseOpenProject {ticket,choice}); }
    }
    fn choose_external(&mut self,choice:code_core::external::Choice) {
        if let Some(prompt)=self.session.external_prompt() { self.dispatch(Command::ChooseExternal {ticket:prompt.ticket,choice}); }
    }
    fn choose_reconcile(&mut self,choice:code_core::reconcile::Choice) {
        if let Some(prompt)=self.session.reconcile_prompt() { self.dispatch(Command::ChooseReconcile {ticket:prompt.ticket,choice}); }
    }
    fn choose_replace(&mut self,choice:code_core::save::ReplaceChoice) {
        if let Some(prompt)=self.session.save_as_prompt() { self.dispatch(Command::ChooseReplace {ticket:prompt.ticket,choice}); }
    }
    fn choose_close(&mut self,choice:code_core::close::Choice) {
        if let Some(p)=self.session.close_prompt() { self.dispatch(Command::ChooseClose {ticket:p.ticket,buffer:p.buffer,choice}); }
    }
    fn choose_recovery(&mut self,choice:code_core::recovery::Choice) {
        if let Some(p)=self.session.recovery_prompt() { self.dispatch(Command::ChooseRecoveredDraft {ticket:p.ticket,choice}); }
    }
    fn close_modal(&mut self) {
        self.terminal_path_target = None;
        if let Some(modal) = self.modal.take() {
            match modal.kind {
                Prompt::Themes => self.dispatch(Command::PreviewTheme(None)),
                Prompt::RunDialog { .. } => self.dispatch(Command::RunDialog(code_core::session::DialogCommand::Press(code_core::session::DialogButton::Cancel))),
                Prompt::Evaluate { .. } => self.dispatch(Command::Debug(code_core::session::DebugCommand::CloseEvaluate)),
                Prompt::Tools { .. } => self.dispatch(Command::Tools(code_core::session::ToolsCommand::Close)),
                Prompt::Navigation => self.dispatch(Command::CloseSearchEverywhere),
                Prompt::ServerRuntime => self.dispatch(Command::CloseServerRuntime),
                Prompt::Details { kind: Details::Terminal(ticket), .. } => self.terminal_command(code_core::terminal::Command::Confirm { ticket, accept: false }),
                Prompt::Details { kind: Details::Install, .. } => self.dispatch(Command::CloseServerInstall),
                Prompt::Details { kind: Details::External, .. } => self.choose_external(code_core::external::Choice::Cancel),
                Prompt::Details { kind: Details::Reconcile, .. } => self.choose_reconcile(code_core::reconcile::Choice::KeepDraft),
                Prompt::Details { kind: Details::Replace, .. } => self.choose_replace(code_core::save::ReplaceChoice::Cancel),
                Prompt::Details { kind: Details::OpenProject, .. } => self.choose_open_project(code_core::projects::OpenChoice::Cancel),
                Prompt::Details { kind: Details::Close, .. } => self.choose_close(code_core::close::Choice::Cancel),
                Prompt::Details { kind: Details::Recovered, .. } => self.choose_recovery(code_core::recovery::Choice::Later),
                Prompt::Details { kind: Details::Workspace, .. } => self.dispatch(Command::CancelWorkspaceEdit),
                Prompt::Details { kind: Details::Change, .. } => self.dispatch(Command::CloseChange),
                Prompt::Details { kind: Details::Commit, .. } => self.dispatch(Command::CloseCommit),
                Prompt::Details { kind: Details::Checkout, .. } => self.dispatch(Command::CheckoutChoice(code_core::branches::CheckoutChoice::Cancel)),
                // Dismissed: the folder stays restricted, as Escape chooses.
                Prompt::Details { kind: Details::Trust, .. } => self.dispatch(Command::TrustChoice(code_core::session::TrustChoice::StayRestricted)),
                Prompt::Branches | Prompt::BranchMenu { .. } => self.dispatch(Command::CloseBranches),
                Prompt::Details { .. } if self.session.state().documentation().is_some() => {
                    self.dispatch(Command::CloseDocumentation)
                }
                _ => {}
            }
        }
        self.sync_install_prompt();
    }
    fn highlighted_theme(&self) -> Option<String> {
        let modal = self.modal.as_ref().filter(|m| m.kind == Prompt::Themes)?;
        if modal.at == 0 {
            Some("system".into())
        } else {
            self.session
                .theme_entries()
                .get(modal.at - 1)
                .map(|e| e.id.clone())
        }
    }
    fn select_theme_row(&mut self, id: &str) {
        let at = self
            .session
            .theme_entries()
            .iter()
            .position(|e| e.id == id)
            .map_or(0, |at| at + 1);
        if let Some(modal) = &mut self.modal
            && modal.at != at
        {
            modal.at = at;
            modal.reveal_selection = true;
        }
    }
    pub fn choices(&self) -> Vec<Choice> {
        self.choices_for(self.layout.modal_rows.width.saturating_sub(2).max(1) as usize)
    }
    pub(crate) fn choices_for(&self, width: usize) -> Vec<Choice> {
        let Some(modal) = &self.modal else {
            return Vec::new();
        };
        let query = modal.input.to_lowercase();
        let simple = |label: String, target| Choice {
            label,
            detail: None,
            section: None,
            disabled: None,
            target,
        };
        let choices: Vec<Choice> = match modal.kind {
            Prompt::Context { ref entries, .. } => entries
                .iter()
                .filter_map(|entry| match entry {
                    MenuEntry::Command(id) => Some(Choice {
                        label: id.agent().map_or_else(|| id.label().into(), |(icon, name)| format!("{} {name}", icon.glyph)),
                        detail: None,
                        section: None,
                        disabled: self.session.disabled(*id),
                        target: ChoiceTarget::Action(*id),
                    }),
                    MenuEntry::Submenu(_) | MenuEntry::Back(_) => entry.label().map(|label| simple(label.into(), ChoiceTarget::Context(*entry))),
                    MenuEntry::Separator => None,
                })
                .collect(),
            Prompt::ServerRuntime => {
                self.session
                    .state()
                    .server_runtime()
                    .map_or_else(Vec::new, |model| {
                        model
                            .choices(&modal.input)
                            .into_iter()
                            .map(|(label, detail, path)| Choice {
                                label,
                                detail,
                                section: None,
                                disabled: self.session.disabled(CommandId::ServerRuntime),
                                target: ChoiceTarget::ServerRuntime(path),
                            })
                            .chain(
                                crate::render::wrap_text(&model.message, width)
                                    .into_iter()
                                    .map(|label| simple(label, ChoiceTarget::Information)),
                            )
                            .collect()
                    })
            }
            Prompt::LanguageServer => self.session.language_server_rows().into_iter()
                .filter_map(|(label, action)| action.map(|id| Choice {
                    label: if self.copied && id == CommandId::CopyServerDetails { "Copied".into() } else { label },
                    detail: None,
                    section: None,
                    disabled: self.session.disabled(id),
                    target: ChoiceTarget::Action(id),
                })).collect(),
            Prompt::Menu(group) => self
                .session
                .menu(group)
                .into_iter()
                .map(|r| Choice {
                    // A separator reads as a line; it is passed over and does nothing.
                    label: if r.target == MenuTarget::Separator { "─".repeat(24) } else { r.label },
                    detail: None,
                    section: None,
                    disabled: r.disabled,
                    target: match r.target {
                        MenuTarget::Run(id) => ChoiceTarget::Action(id),
                        _ => ChoiceTarget::Information,
                    },
                })
                .collect(),
            Prompt::Keymap => self
                .session
                .keymap()
                .rows()
                .into_iter()
                .filter(|r| query.is_empty() || r.label.to_lowercase().contains(&query))
                .map(|r| Choice {
                    label: format!("{} — {}{}", r.label, r.chords, r.note.map_or_else(String::new, |note| format!(" ({note})"))),
                    detail: None,
                    section: None,
                    disabled: None,
                    target: ChoiceTarget::Keymap(r.command),
                })
                .collect(),
            Prompt::ScratchFiles(ref files) => files.iter()
                .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&query)))
                .cloned()
                .map(|p| simple(p.file_name().unwrap_or_default().to_string_lossy().into_owned(), ChoiceTarget::Path(p))).collect(),
            Prompt::RecentRoots => self.recent_choices(&modal.input),
            // Open Folder: the recent projects until something is typed, then the folders it names.
            Prompt::OpenFolder | Prompt::OpenFolderInProjectTab if modal.input.trim().is_empty() => self.recent_choices(""),
            Prompt::OpenFolder | Prompt::OpenFolderInProjectTab => {
                let home = code_core::start::home();
                self.folder_suggestions(&modal.input).into_iter().enumerate().map(|(i, path)| {
                    let (name, location) = code_core::start::place(&path, home.as_deref());
                    let exact = i == 0 && path == self.resolve_path(&modal.input);
                    Choice { label: format!("{name}/"), detail: Some(if exact { format!("open · {location}") } else { location }), disabled: None, section: None, target: ChoiceTarget::Path(path) }
                }).collect()
            }
            Prompt::Themes => std::iter::once(simple(
                "Follow system".into(),
                ChoiceTarget::Theme("system".into()),
            ))
            .chain(
                self.session
                    .theme_entries()
                    .iter()
                    .map(|e| simple(e.label.clone(), ChoiceTarget::Theme(e.id.clone()))),
            )
            .collect(),
            Prompt::NewScratch => code_core::scratch::matching(&modal.input)
                .into_iter()
                .map(|i| {
                    let kind = &code_core::scratch::KINDS[i];
                    // Its kind's file-type icon, as the explorer shows it (when Nerd Font icons are on).
                    let label = lenz_content::file_icons::file(&format!("scratch.{}", kind.extension)).label(self.nerd_icons(), kind.label).into_owned();
                    Choice { label, detail: Some(format!(".{}", kind.extension)), section: None, disabled: None, target: ChoiceTarget::ScratchKind(i) }
                })
                .collect(),
            Prompt::Places(list) => self
                .session
                .state()
                .place_rows(list, &modal.input)
                .into_iter()
                .map(|r| Choice {
                    label: r.label,
                    detail: Some(r.detail),
                    section: None,
                    disabled: r.missing.then_some("File is missing"),
                    target: ChoiceTarget::Place(r.place),
                })
                .collect(),
            Prompt::Branches => self
                .session
                .state()
                .branch_rows(&modal.input)
                .into_iter()
                .map(|r| Choice {
                    label: code_core::branches::row_text(&r),
                    // drawn right-aligned on the row's line, never appended and wrapped
                    detail: (!r.detail.is_empty()).then_some(r.detail.clone()),
                    section: (!r.section.is_empty()).then_some(r.section),
                    disabled: None,
                    target: ChoiceTarget::Branch(r.target),
                })
                .collect(),
            Prompt::BranchMenu { ref target, .. } => self
                .session
                .branch_actions(target)
                .into_iter()
                .map(|(label, action)| simple(label.into(), ChoiceTarget::BranchAction(target.clone(), action)))
                .collect(),
            Prompt::Siblings { pane, crumb } => self
                .session
                .state()
                .siblings(pane, crumb)
                .into_iter()
                .enumerate()
                .map(|(index, s)| {
                    simple(
                        format!("{}{}", s.label, if s.dir { "/" } else { "" }),
                        ChoiceTarget::Sibling { pane, crumb, index },
                    )
                })
                .collect(),
            _ => Vec::new(),
        };
        if matches!(
            modal.kind,
            Prompt::Places(_) | Prompt::NewScratch | Prompt::ServerRuntime | Prompt::Themes | Prompt::Branches | Prompt::BranchMenu { .. }
                // These filter themselves: by name or location, or by the path typed.
                | Prompt::RecentRoots | Prompt::OpenFolder | Prompt::OpenFolderInProjectTab
        ) || query.is_empty()
        {
            choices
        } else {
            choices
                .into_iter()
                .filter(|c| c.label.to_lowercase().contains(&query))
                .collect()
        }
    }
    pub fn modal_title(&self) -> String {
        self.modal.as_ref().map_or_else(String::new, |m| {
            match &m.kind {
                Prompt::RunDialog { .. } => "Run/Debug Configurations",
                Prompt::Evaluate { .. } => "Evaluate",
                Prompt::Tools { .. } => "Language Tools",
                Prompt::LanguageServer => "Language server status · ↑↓ scroll · Enter runs action",
                Prompt::Context { .. } | Prompt::Menu(_) => "",
                Prompt::Open => "Open file · enter path",
                Prompt::WorkspaceInput { rename: true } => "Rename symbol · new name · Enter previews · Esc cancels",
                Prompt::WorkspaceInput { rename: false } => "Replace in Project · literal replacement · Enter previews · empty deletes · Esc cancels",
                Prompt::RenameTerminal { .. } => "Rename terminal tab · Enter renames · Esc cancels",
                Prompt::CreateTest => "Create Test · edit the test's path · Enter creates · Esc cancels",
                Prompt::TerminalPath => "Paste path into terminal · Enter pastes · no Enter is sent to the shell",
                Prompt::NewScratch => "New scratch file · type to filter · Enter creates the next scratch_N file · Esc cancels",
                Prompt::ScratchFiles(_) => "Personal scratch files · type to filter · Enter opens · Esc cancels",
                Prompt::SaveAs(_) => "Save As · enter the new file's path",
                Prompt::Create { kind, dir } => {
                    let where_ = if dir.is_empty() { "the project root" } else { dir.as_str() };
                    return format!("{} in {where_} · Enter creates · Esc cancels", kind.label());
                }
                Prompt::PasteEntry(request) => return format!("Paste {} in {} · saved contents · edit name · Ctrl+A selects all · Enter copies · Esc cancels", request.source().display(), if request.folder().is_empty() { "the project root" } else { request.folder() }),
                Prompt::Relocate { kind, from } => {
                    return format!("{} {from} · type {} · Enter · Esc cancels · references are not changed", kind.label(), kind.asks());
                }
                Prompt::ConfirmDelete { removal, from } => {
                    return format!("{} · Enter: {} · Esc cancels", self.session.delete_prompt(*removal, from), removal.label());
                }
                Prompt::OpenFolder => "Open folder · type a path (~ and relative work)",
                Prompt::OpenFolderInProjectTab => "Open folder in a new project tab · type a path",
                Prompt::Compare(_) => code_core::external::COMPARISON_PROMPT,
                Prompt::SqlMetadata => self.session.sql_metadata_prompt(),
                Prompt::MavenProfiles => return self.session.maven_profiles_prompt(),
                Prompt::WorkspaceRoot => "Workspace root · empty restores discovery",
                Prompt::ServerRuntime => {
                    "Language server runtime · type a path or choose · Enter restarts the server with it"
                }
                Prompt::RecentRoots => "Open recent project · type to filter",
                Prompt::Navigation => "Search Everywhere · Tab scope · ↑↓ select · Enter open",
                Prompt::Search => "Search in Project",
                Prompt::Find => "Find",
                Prompt::Declarations => "Find declaration · Tab: workspace symbols",
                Prompt::Symbols => "Workspace symbols · Tab: declarations",
                Prompt::GoTo => "Go to line · line:column",
                Prompt::Themes => "Theme",
                Prompt::Places(PlaceList::Bookmarks) => "Bookmarks · F6 forgets",
                Prompt::Places(PlaceList::RecentFiles) => "Recent files · F6 forgets",
                Prompt::Places(PlaceList::RecentLocations) => "Recent locations · F6 forgets",
                Prompt::Mnemonic => "Bookmark key · press 0–9 or A–Z",
                Prompt::Keymap if self.modal.as_ref().is_some_and(|m| m.capture.is_some()) => {
                    "Keymap · press the new shortcut (Esc cancels)"
                }
                Prompt::Keymap => {
                    return format!(
                        "Keymap: {} · type to filter · Enter rebinds · F6 restores the preset · Esc closes",
                        self.session.keymap().preset().label()
                    );
                }
                Prompt::Siblings { .. } => "Breadcrumb entries",
                Prompt::Help => "Help",
                Prompt::Details { title, .. } => title,
                Prompt::Branches => {
                    let Some(b) = self.session.state().branches() else { return String::new() };
                    return match b.state_text() {
                        Some(state) => format!("{} · {state}", b.heading()),
                        None if b.worktrees_only => format!("{} · type to filter · Enter compares · Alt+Enter actions", b.heading()),
                        None if b.revisions_only => format!("{} · type to filter or a revision · Enter compares", b.heading()),
                        None => format!("{} · type to filter · Enter checks out · Alt+Enter actions", b.heading()),
                    };
                }
                Prompt::BranchMenu { .. } => "Actions · ← back",
                Prompt::NewBranch { checkout: true, from } => return format!("New branch from {} · [x] check out (Tab) · Enter", from.as_deref().map_or("HEAD", code_core::branches::short_ref)),
                Prompt::NewBranch { checkout: false, from } => return format!("New branch from {} · [ ] check out (Tab) · Enter", from.as_deref().map_or("HEAD", code_core::branches::short_ref)),
                Prompt::Revision => "Checkout tag or revision · Enter",
            }
            .to_owned()
        })
    }
    pub fn handle(&mut self, event: Event) -> bool {
        // "Copied" lasts until the next key or click (the terminal redraws only on input).
        if matches!(&event, Event::Key(k) if k.kind == KeyEventKind::Press) || matches!(&event, Event::Mouse(m) if matches!(m.kind, MouseEventKind::Down(_))) {
            self.copied = false;
        }
        match event {
            Event::Key(key) => {
                // foot with a two-group layout (us,gr) reports a Shift press as Shift but its release as Caps Lock.
                let shift_release_as_lock = key.code == KeyCode::CapsLock && key.kind == KeyEventKind::Release && self.double_shift.held();
                let code = if shift_release_as_lock { KeyCode::Modifier(ModifierKeyCode::LeftShift) } else { key.code };
                if let KeyCode::Modifier(modifier) = code {
                    if matches!(
                        modifier,
                        ModifierKeyCode::LeftShift | ModifierKeyCode::RightShift
                    ) {
                        if key.kind == KeyEventKind::Repeat {
                            self.double_shift.interrupt();
                            return false;
                        }
                        let other = key.modifiers.intersects(
                            KeyModifiers::CONTROL
                                | KeyModifiers::ALT
                                | KeyModifiers::SUPER
                                | KeyModifiers::HYPER
                                | KeyModifiers::META,
                        );
                        // A Shift release may come without its press (foot): only a Shift release counts that way.
                        let tapped = if key.kind == KeyEventKind::Press {
                            self.double_shift.update(true, other, Instant::now())
                        } else {
                            self.double_shift.release(other, Instant::now())
                        };
                        if tapped
                            && self.modal.is_none()
                            && !self.session.state().terminal().focused()
                        {
                            self.open_navigation(Scope::All);
                            return true;
                        }
                    } else {
                        // Another modifier, as another key: a chord with Shift held is not a tap.
                        self.double_shift.key(key.modifiers.contains(KeyModifiers::SHIFT));
                    }
                    return false;
                }
                self.double_shift.key(key.modifiers.contains(KeyModifiers::SHIFT));
                if key.kind == KeyEventKind::Release {
                    return false;
                }
                self.hover = None;
                if self.modal.is_some() {
                    self.modal_key(key);
                } else {
                    let quits = matches!(key.code, KeyCode::Char('q' | 'Q')) && key.modifiers.contains(KeyModifiers::CONTROL);
                    // Behind a run's tests no program takes that key.
                    if !(quits && self.tests_have_keys()) && (self.test_panel_key(key) || self.terminal_key(key)) { return true; }
                    if quits {
                        if key.modifiers.contains(KeyModifiers::SHIFT) { self.quit_all = true; } else { self.quit = true; }
                    } else { self.key(key); }
                }
            }
            Event::Paste(text) => {
                if self.log_focus && self.modal.is_none() && !self.session.state().terminal().focused() { return false; }
                #[cfg(feature = "ai")]
                if self.result_keys() { return false; }
                if self.modal.is_some() {
                    self.double_shift.key(false);
                    // Pasted into the folder-trust dialog: its focus goes back to Stay Restricted.
                    if matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::Details { kind: Details::Trust, .. })) {
                        self.dispatch(Command::TrustFocus(code_core::session::FocusMove::Reset));
                    }
                    self.edit_prompt(&text, false);
                } else if self.tests_have_keys() || self.debug_evaluate_edit(lenz_content::field_edit::Command::Insert(text.clone())) {
                } else if self.session.state().terminal().focused() {
                    self.terminal_command(code_core::terminal::Command::Paste(text));
                } else if self.session.state().active().and_then(|tab| self.session.state().csv(tab.id())).is_some() {
                    self.dispatch(Command::Csv(code_core::csv::Command::Input(text)));
                } else {
                    {
                        self.double_shift.key(false);
                        self.replace_draft_input(&text, EditKind::Paste);
                    }
                }
            }
            // The pointer ends a first tap; with Shift held (a Shift-click or drag) that Shift is not a tap.
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::Moved => {
                self.double_shift.key(mouse.modifiers.contains(KeyModifiers::SHIFT));
                let before = (self.modal.as_ref().map(|m| m.at), self.find_hover, self.breakpoint_hover, self.tool_hover);
                self.mouse(mouse);
                // A find mark's tooltip shows or goes as the pointer moves, and the faint breakpoint, and a debug tool's.
                return before != (self.modal.as_ref().map(|m| m.at), self.find_hover, self.breakpoint_hover, self.tool_hover);
            }
            Event::Mouse(mouse) => {
                self.double_shift.key(mouse.modifiers.contains(KeyModifiers::SHIFT));
                self.mouse(mouse);
            }
            Event::FocusGained => self.dispatch(Command::Recheck),
            Event::Resize(_, _) => {
                self.tree_click = None;
                self.hover = None;
                self.annotation_drag = None;
                self.layout.invalidate_source();
                (self.layout.terminal, self.layout.agents) = Default::default();
                self.terminal_drag = None;
                self.clamp();
            }
            Event::FocusLost => {
                self.terminal_drag = None;
                self.tree_click = None;
                self.double_shift.reset();
                self.hover = None;
                self.drag = None;
                self.annotation_drag = None;
            }
        }
        true
    }
    fn edit_prompt(&mut self, text: &str, backspace: bool) { self.type_field(text, backspace); }
    // Callers require an open modal; branches that dismiss or replace it return before accessing it again.
    fn modal_key(&mut self, key: KeyEvent) {
        if self.run_dialog_key(key) || self.tools_key(key) { return; }
        if self.evaluate_key(key) { return; }
        // The find box's own keys (the core's table for this keymap), and the keymap's find chords, before the field's
        // (Ctrl+H deletes a word there).
        if let Some(Modal { kind: Prompt::Find, secondary_focus, capture: None, .. }) = &self.modal && let Some(press) = key_press(key) {
            let row = if *secondary_focus { code_core::find::FindRow::Replace } else { code_core::find::FindRow::Query };
            let command = self.session.find_field_command(row, &press).or_else(|| self.session.keymap().command(&press)
                .filter(|id| matches!(id, CommandId::NextMatch | CommandId::PreviousMatch | CommandId::SelectAllMatches | CommandId::ToggleReplace)));
            if let Some(id) = command { return self.find_command(id); }
        }
        if self.field_key(key) { return; }
        let kind = self.modal.as_ref().unwrap().kind.clone();
        if let Prompt::Details { kind: Details::Terminal(ticket), .. } = kind
            && matches!(key.code, KeyCode::Enter | KeyCode::Esc)
        {
            self.modal = None;
            self.terminal_command(code_core::terminal::Command::Confirm { ticket, accept: key.code == KeyCode::Enter });
            return;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // The keymap waiting for a key: Escape cancels, any other shortcut becomes the highlighted command's.
        if kind == Prompt::Keymap
            && let Some(command) = self.modal.as_ref().and_then(|m| m.capture)
        {
            if key.code == KeyCode::Esc {
                if let Some(m) = self.modal.as_mut() { m.capture = None; m.error = None; }
                return;
            }
            let Some(press) = key_press(key) else { return };
            let Some(chord) = code_core::keymap::Chord::from_press(&press) else {
                if let Some(m) = self.modal.as_mut() { m.error = Some("A shortcut needs Ctrl, Alt or a function key".into()); }
                return;
            };
            if let Some(m) = self.modal.as_mut() { m.capture = None; m.error = None; }
            let blocked = chord.terminal_blocked();
            self.dispatch(Command::SetKeybinding { command, chord: chord.label() });
            if blocked {
                self.dispatch(Command::Notice(format!("{} is not delivered by most terminals; the command stays in F10", chord.label())));
            }
            return;
        }
        if kind == Prompt::LanguageServer
            && control
            && !alt
            && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.run(CommandId::CopyServerDetails);
            return;
        }
        if let Prompt::Details { kind: Details::Checkout, .. } = &kind {
            // s Smart Checkout, f Force, y confirms the discard (another key than f, so a held f never does); Esc
            // cancels; Enter takes the first safe choice.
            use code_core::branches::CheckoutChoice as C;
            let choices: Vec<C> = self.session.checkout_choices().into_iter().map(|c| c.1).collect();
            let pick = match key.code {
                KeyCode::Esc => Some(C::Cancel),
                KeyCode::Char('s' | 'S') if !control && !alt => Some(C::Smart),
                KeyCode::Char('f' | 'F') if !control && !alt => Some(C::Force),
                KeyCode::Char('y' | 'Y') if !control && !alt => Some(C::ConfirmForce),
                KeyCode::Enter => choices.first().copied().filter(|c| *c != C::ConfirmForce),
                _ => None,
            };
            if let Some(c) = pick.filter(|c| choices.contains(c)) {
                self.dispatch(Command::CheckoutChoice(c));
            }
            return;
        }
        // The Git Branches popup: Right opens the highlighted row's actions; in them Left or Esc goes back.
        // a folder opens on → and closes on ←, as a tree's do
        if kind == Prompt::Branches && matches!(key.code, KeyCode::Right | KeyCode::Left) {
            let at = self.modal.as_ref().map_or(0, |m| m.at);
            if let Some(row) = self.session.state().branch_rows(&self.modal.as_ref().map_or(String::new(), |m| m.input.clone())).get(at).cloned()
                && let code_core::branches::BranchTarget::Folder(section, name) = row.target
            {
                if row.open == (key.code == KeyCode::Left) { self.dispatch(Command::ToggleBranchFolder(section, name)); }
                return;
            }
        }
        if kind == Prompt::Branches && (key.code == KeyCode::Right || key.code == KeyCode::Enter && alt) {
            return self.open_branch_menu(self.modal.as_ref().map_or(0, |m| m.at));
        }
        if matches!(kind, Prompt::BranchMenu { .. }) && key.code == KeyCode::Right {
            return self.accept();
        }
        if let Prompt::BranchMenu { query, row, .. } = &kind
            && matches!(key.code, KeyCode::Left | KeyCode::Esc)
        {
            let (query, row) = (query.clone(), *row);
            self.prompt(Prompt::Branches);
            if let Some(m) = self.modal.as_mut() {
                (m.input, m.at) = (query, row);
            }
            return;
        }
        if key.code == KeyCode::Tab
            && let Some(Modal { kind: Prompt::NewBranch { checkout, .. }, .. }) = self.modal.as_mut()
        {
            *checkout = !*checkout;
            return;
        }
        if kind == Prompt::Find && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) && !control && !alt {
            // Tab gives the replacement row the keys, showing it; Shift-Tab (BackTab) returns to the query, as in the GUI.
            let replace = !(matches!(key.code, KeyCode::BackTab) || key.modifiers.contains(KeyModifiers::SHIFT));
            if replace && !self.session.replace_open() { self.dispatch(Command::SetReplaceOpen(true)); }
            if let Some(m) = self.modal.as_mut() { m.secondary_focus = replace; }
            return;
        }
        // The folder-trust dialog may open while the user types: Escape stays restricted, and Enter takes the focused
        // choice, Stay Restricted unless Tab moved the focus just before (any other key puts it back). No letter
        // trusts: a terminal without the kitty keyboard protocol sends Alt+T as Escape then T, which a quick Escape
        // and T also make. Only its scrolling keys go on; nothing reaches behind it.
        if matches!(kind, Prompt::Details { kind: Details::Trust, .. }) {
            use code_core::session::{FocusMove, TrustChoice};
            match key.code {
                KeyCode::Tab if !control && !alt && !key.modifiers.contains(KeyModifiers::SHIFT) => return self.dispatch(Command::TrustFocus(FocusMove::Next)),
                KeyCode::Tab | KeyCode::BackTab if !control && !alt => return self.dispatch(Command::TrustFocus(FocusMove::Previous)),
                KeyCode::Enter | KeyCode::Esc => {}
                _ => { self.dispatch(Command::TrustFocus(FocusMove::Reset)); }
            }
            let choice = match key.code {
                // Alt+Enter is Escape then Enter: Escape's choice.
                KeyCode::Enter if !alt && !control => self.session.trust_focus(),
                KeyCode::Enter | KeyCode::Esc => Some(TrustChoice::StayRestricted),
                _ => None,
            };
            if let Some(choice) = choice.filter(|c| self.session.trust_choices().iter().any(|(_, d)| d == c)) {
                // Answered: the core closes its dialog.
                self.modal = None;
                return self.dispatch(Command::TrustChoice(choice));
            }
            if !matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End) || control || alt { return; }
        }
        // A delete confirmation takes Enter and Escape only: nothing types into it or reaches behind it.
        if matches!(kind, Prompt::ConfirmDelete { .. }) && !matches!(key.code, KeyCode::Enter | KeyCode::Esc) { return; }
        if matches!(kind, Prompt::Details {kind:Details::OpenProject,..}) {
            let choice=match key.code {
                KeyCode::Char('t'|'T') | KeyCode::Enter if !control && !alt => Some(code_core::projects::OpenChoice::ThisTab),
                KeyCode::Char('n'|'N') if !control && !alt => Some(code_core::projects::OpenChoice::NewTab),
                KeyCode::Esc => Some(code_core::projects::OpenChoice::Cancel),
                _=>None,
            };
            if let Some(choice)=choice { self.choose_open_project(choice); }
            return;
        }
        if matches!(kind, Prompt::Details {kind:Details::Replace,..}) {
            let choice=match key.code {
                KeyCode::Char('r'|'R') if !control && !alt => Some(code_core::save::ReplaceChoice::Replace),
                KeyCode::Esc => Some(code_core::save::ReplaceChoice::Cancel),
                _=>None,
            };
            if let Some(choice)=choice { self.choose_replace(choice); return; }
        }
        if matches!(kind, Prompt::Details {kind:Details::Reconcile,..}) {
            let choice=match key.code {
                KeyCode::Char('c'|'C') if !control && !alt => Some(code_core::reconcile::Choice::Compare),
                KeyCode::Char('d'|'D') if !control && !alt => Some(code_core::reconcile::Choice::TakeDisk),
                KeyCode::Char('s'|'S') if !control && !alt => Some(code_core::reconcile::Choice::SaveDraft),
                KeyCode::Esc => Some(code_core::reconcile::Choice::KeepDraft),
                _=>None,
            };
            if let Some(choice)=choice { self.choose_reconcile(choice); return; }
        }
        if matches!(kind, Prompt::Details {kind:Details::External,..}) {
            let choice=match key.code {
                KeyCode::Char('s'|'S') if !control && !alt => Some(code_core::external::Choice::SaveAndOpen),
                KeyCode::Char('o'|'O') if !control && !alt => Some(code_core::external::Choice::OpenSavedVersion),
                KeyCode::Esc => Some(code_core::external::Choice::Cancel),
                _=>None,
            };
            if let Some(choice)=choice { self.choose_external(choice); return; }
        }
        if matches!(kind, Prompt::Details {kind:Details::Recovered,..}) {
            let choice=match key.code {
                KeyCode::Char('r'|'R') if !control && !alt => Some(code_core::recovery::Choice::Restore),
                KeyCode::Char('d'|'D') if !control && !alt => Some(code_core::recovery::Choice::Discard),
                KeyCode::Esc => Some(code_core::recovery::Choice::Later),
                _=>None,
            };
            if let Some(choice)=choice { self.choose_recovery(choice); return; }
        }
        if matches!(kind, Prompt::Details {kind:Details::Install,..}) && !control && !alt {
            match key.code {
                KeyCode::Char('s'|'S') | KeyCode::Enter => return self.run(self.session.server_install_start_action()),
                KeyCode::Char('r'|'R') if self.session.server_install_actions().contains(&CommandId::ServerRuntime) => return self.run(CommandId::ServerRuntime),
                KeyCode::Char('c'|'C') => return self.run(CommandId::CancelServerInstall),
                KeyCode::Char('d'|'D') => return self.run(CommandId::ServerDetails),
                _ => {}
            }
        }
        if matches!(kind, Prompt::Details {kind:Details::Close,..}) {
            let choice=match key.code {
                KeyCode::Char('s'|'S') if !control && !alt => Some(code_core::close::Choice::Save),
                KeyCode::Char('d'|'D') if !control && !alt => Some(code_core::close::Choice::Discard),
                KeyCode::Esc => Some(code_core::close::Choice::Cancel),
                _=>None,
            };
            if let Some(choice)=choice { self.choose_close(choice); return; }
        }
        if matches!(kind, Prompt::Details { kind: Details::Workspace, .. }) && !control && !alt {
            match key.code {
                KeyCode::Char(c @ ('n'|'N'|'p'|'P')) => { if let Some(m) = &mut self.modal { m.top = 0; } self.dispatch(Command::MoveWorkspaceFile(if matches!(c, 'n'|'N') { 1 } else { -1 })); return; }
                KeyCode::Char(' ') => { self.dispatch(Command::ToggleCurrentWorkspaceFile); return; }
                KeyCode::Char('a'|'A') => { self.dispatch(Command::ApplyWorkspaceEdit); return; }
                KeyCode::Char(c @ '1'..='9') => { self.dispatch(Command::ToggleWorkspaceFile((c as u8 - b'1') as usize)); return; }
                _ => {}
            }
        }
        if matches!(kind,Prompt::Details {kind:Details::Change,..}) && !control && !alt {
            match key.code { KeyCode::Char('d'|'D') => return self.run(CommandId::ShowChangeDiff),KeyCode::Char('r'|'R') => return self.run(CommandId::RevertChange),_=>{} }
        }
        if matches!(kind, Prompt::Details { kind: Details::Sql, .. }) && !control && !alt && matches!(key.code, KeyCode::Char('m' | 'M')) {
            return self.open_menu(Some(CommandGroup::Sql), 1);
        }
        if let Prompt::Details { kind: Details::Commit, .. } = &kind
            && !alt
        {
            match key.code {
                KeyCode::Char('c' | 'C') => return self.run(CommandId::CopyRevision),
                KeyCode::Char('d' | 'D') if !control => return self.run(CommandId::ShowCommitDiff),
                _ => {}
            }
        }
        if let Prompt::Details { body, .. } = &kind
            && control && !alt && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.dispatch(Command::CopyText(body.clone()));
            self.copied = true;
            return;
        }
        // As in the GUI: Left or Escape goes back from a group to the groups, Right opens a group.
        match (&kind, key.code) {
            (Prompt::Context { x, y, entries }, KeyCode::Left | KeyCode::Esc) if matches!(entries.first(), Some(MenuEntry::Back(_))) => return self.step_context(entries[0], *x, *y),
            (Prompt::Context { .. }, KeyCode::Right) => {
                if self.modal.as_ref().and_then(|m| self.choices().get(m.at).map(|c| c.target.clone())).is_some_and(|t| matches!(t, ChoiceTarget::Context(MenuEntry::Submenu(_)))) { self.accept(); }
                return;
            }
            (Prompt::Menu(Some(group)), KeyCode::Left | KeyCode::Esc) => {
                let parent = group.menu_parent();
                let at = self.session.menu(parent).iter().position(|row| row.target == MenuTarget::Group(*group)).unwrap_or(0);
                return self.open_menu(parent, at);
            }
            (Prompt::Menu(group), KeyCode::Right) => {
                if self.modal.as_ref().and_then(|m| self.session.menu(*group).get(m.at).map(|row| row.target)).is_some_and(|target| matches!(target, MenuTarget::Group(_))) { self.accept(); }
                return;
            }
            _ => {}
        }
        if key.code == KeyCode::Esc {
            self.close_modal();
            if kind == Prompt::Find {
                self.dispatch(Command::CloseFind);
            }
            return;
        }
        if kind == Prompt::Mnemonic {
            if let KeyCode::Char(c) = key.code
                && c.is_ascii_alphanumeric()
                && !control
                && !alt
            {
                self.close_modal();
                self.dispatch(Command::SetMnemonic(c.to_ascii_uppercase()));
            }
            return;
        }
        // Search Everywhere's query and Search in Project's fields: arrows by character, Ctrl or Alt (macOS's Option)
        // by word, and in Search in Project Home/End to the ends (Search Everywhere's pick rows); Backspace and Delete,
        // with Ctrl or Alt a word (Ctrl+Backspace reaches a terminal as Ctrl+H, Ctrl+W or a modified Backspace).
        if matches!(kind, Prompt::Navigation | Prompt::Search) {
            use code_core::line_edit::Edit;
            let recent = kind == Prompt::Navigation && self.session.state().navigation().is_some_and(|s| s.scope == Scope::Recent);
            let shift = key.modifiers.contains(KeyModifiers::SHIFT);
            let edit = match key.code {
                KeyCode::Home if kind == Prompt::Search && !control && !shift => Some(Edit::Start),
                KeyCode::End if kind == Prompt::Search && !control && !shift => Some(Edit::End),
                KeyCode::Left if control || alt => Some(Edit::WordLeft),
                KeyCode::Right if control || alt => Some(Edit::WordRight),
                KeyCode::Left => Some(Edit::Left),
                KeyCode::Right => Some(Edit::Right),
                KeyCode::Backspace if control || alt => Some(Edit::BackspaceWord),
                KeyCode::Char('w' | 'h') if control && !alt => Some(Edit::BackspaceWord),
                KeyCode::Backspace => Some(Edit::Backspace),
                KeyCode::Delete if !recent && (control || alt) => Some(Edit::DeleteWord),
                KeyCode::Delete if !recent => Some(Edit::Delete),
                _ => None,
            };
            if let Some(edit) = edit {
                let Some(modal) = self.modal.as_mut() else { return };
                let field = if modal.secondary_focus { &mut modal.secondary } else { &mut modal.input };
                let mut caret = modal.caret.map_or(field.len(), |c| code_core::line_edit::clamp(field, c));
                let changed = code_core::line_edit::apply_selected(field, &mut caret, &mut modal.selected, edit);
                modal.caret = Some(caret);
                if changed { self.edit_prompt("", false); }
                return;
            }
        }
        // Stop's key stops the highlighted configuration's program; the list stays.
        if kind == Prompt::Navigation && key_press(key).and_then(|press| self.session.key_command(&press)) == Some(CommandId::StopLaunch) {
            if let Some(at) = self.modal.as_ref().map(|m| m.at) { self.navigation_stop(at); }
            return;
        }
        if kind == Prompt::Navigation && control {
            let shift = key.modifiers.contains(KeyModifiers::SHIFT);
            let scope = match (key.code, shift, alt) {
                (KeyCode::Char('p' | 'P'), false, false)
                | (KeyCode::Char('n' | 'N'), true, false) => Some(Scope::Files),
                (KeyCode::Char('n' | 'N'), true, true) => Some(Scope::Symbols),
                (KeyCode::Char('a' | 'A' | 'p' | 'P'), true, false) => Some(Scope::Actions),
                (KeyCode::Char('k' | 'K'), false, false) => Some(Scope::All),
                (KeyCode::Char('e' | 'E'), false, false) => Some(Scope::Recent),
                _ => None,
            };
            if let Some(scope) = scope {
                self.navigation_scope(scope);
                return;
            }
            if !shift && !alt && matches!(key.code, KeyCode::Char('a' | 'A')) {
                if let Some(modal) = &mut self.modal {
                    modal.input.clear();
                    modal.caret = None;
                }
                self.edit_prompt("", false);
                return;
            }
        }
        if alt && matches!(key.code, KeyCode::Home | KeyCode::End)
            && matches!(kind, Prompt::Navigation | Prompt::Branches | Prompt::Declarations | Prompt::Symbols | Prompt::Places(_) | Prompt::Keymap | Prompt::ScratchFiles(_) | Prompt::ServerRuntime | Prompt::Siblings { .. } | Prompt::Themes | Prompt::RecentRoots | Prompt::LanguageServer | Prompt::Menu(_) | Prompt::Context { .. } | Prompt::BranchMenu { .. })
        {
            let count = self.modal_len();
            if let Some(modal) = self.modal.as_mut() {
                modal.at = if key.code == KeyCode::Home { 0 } else { count.saturating_sub(1) };
                modal.reveal_selection = true;
            }
            self.clamp();
            return;
        }
        if alt {
            let command = match key.code {
                KeyCode::Char('c') => Some(CommandId::MatchCase),
                KeyCode::Char('w') => Some(CommandId::WholeWord),
                KeyCode::Char('r') => Some(CommandId::RegularExpression),
                _ => None,
            };
            if kind == Prompt::Search
                && let Some(id) = command
            {
                self.run(id);
            }
            return;
        }
        // Open Recent Project and Open Folder: Ctrl+Enter opens the choice in a new project tab; Tab completes the
        // chosen folder into the path typed so far.
        if matches!(kind, Prompt::RecentRoots | Prompt::OpenFolder | Prompt::OpenFolderInProjectTab) {
            let chosen = self.modal.as_ref().and_then(|m| self.choices().get(m.at).map(|c| c.target.clone()));
            match (key.code, chosen) {
                (KeyCode::Enter, Some(ChoiceTarget::Path(path))) if control => {
                    self.close_modal();
                    self.new_view = true;
                    self.new_view_root = Some(path);
                    return;
                }
                (KeyCode::Tab, Some(ChoiceTarget::Path(path))) if kind != Prompt::RecentRoots => {
                    let typed = format!("{}/", code_core::start::tilde(&path, code_core::start::home().as_deref()).trim_end_matches('/'));
                    if let Some(m) = self.modal.as_mut() { m.input = typed; m.at = 0; m.top = 0; }
                    return;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Enter => self.accept(),
            KeyCode::Tab | KeyCode::BackTab if kind == Prompt::Navigation => {
                if let Some(search) = self.session.state().navigation() {
                    if search.scope.standalone() {
                        return;
                    }
                    let at = Scope::ALL
                        .iter()
                        .position(|s| *s == search.scope)
                        .unwrap_or(0);
                    let previous =
                        key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
                    self.navigation_scope(Scope::ALL[(at + if previous { 3 } else { 1 }) % 4]);
                }
            }
            KeyCode::Tab if kind == Prompt::Search => {
                let m = self.modal.as_mut().unwrap();
                m.secondary_focus = !m.secondary_focus;
                m.selected = false;
                m.caret = None;
            }
            KeyCode::Tab if matches!(kind, Prompt::Declarations | Prompt::Symbols) => {
                let m = self.modal.as_mut().unwrap();
                m.kind = if kind == Prompt::Declarations {
                    Prompt::Symbols
                } else {
                    Prompt::Declarations
                };
                self.edit_prompt("", false);
            }
            KeyCode::Delete | KeyCode::F(6) if kind == Prompt::Navigation => {
                if self
                    .session
                    .state()
                    .navigation()
                    .is_some_and(|s| s.scope == Scope::Recent)
                    && let Some(revision) = self.layout.navigation_revision
                    && let Some(index) = self.modal.as_ref().map(|m| m.at)
                {
                    self.dispatch(Command::ForgetNavigation { revision, index });
                }
            }
            KeyCode::Delete | KeyCode::F(6) if matches!(kind, Prompt::Places(_)) => {
                if let Some(choice) = self.choices().get(self.modal.as_ref().unwrap().at)
                    && let ChoiceTarget::Place(place) = &choice.target
                {
                    self.dispatch(Command::ForgetPlace(place.clone()));
                }
                self.clamp();
            }
            KeyCode::Delete | KeyCode::F(6) if kind == Prompt::Keymap => {
                let at = self.modal.as_ref().map(|m| m.at);
                let choices = self.choices();
                let command = at.and_then(|at| choices.get(at)).and_then(|c| match c.target {
                    ChoiceTarget::Keymap(command) => Some(command),
                    _ => None,
                });
                if let Some(command) = command {
                    self.dispatch(Command::ResetKeybinding(command));
                }
                self.clamp();
            }
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End => {
                let count = if matches!(kind, Prompt::Help | Prompt::Details { .. }) {
                    self.layout.modal_content_rows
                } else {
                    self.modal_len()
                };
                let height = self.layout.modal_rows.height;
                let page = if kind == Prompt::Themes {
                    8
                } else {
                    height
                };
                let m = self.modal.as_mut().unwrap();
                if matches!(kind, Prompt::Help | Prompt::Details { .. }) {
                    m.top = stepped(m.top, count, key.code, page.max(1) as usize)
                        .min(count.saturating_sub(height as usize));
                } else {
                    let before = m.at;
                    m.at = stepped(m.at, count, key.code, page.max(1) as usize);
                    // A menu's separator line is passed over in the direction of the move.
                    if let Prompt::Menu(group) = &kind && self.session.menu(*group).get(m.at).is_some_and(|row| row.target == MenuTarget::Separator) {
                        m.at = if m.at < before { m.at.saturating_sub(1) } else { (m.at + 1).min(count.saturating_sub(1)) };
                    }
                    m.reveal_selection = true;
                }
                self.clamp();
                if kind == Prompt::Themes {
                    self.dispatch(Command::PreviewTheme(self.highlighted_theme()));
                }
            }
            KeyCode::Backspace if !control => self.edit_prompt("", true),
            KeyCode::Char('a') if control && matches!(kind, Prompt::PasteEntry(_)) => {
                if let Some(m) = self.modal.as_mut() { m.input.clear(); m.error = None; }
            }
            KeyCode::Char('a') if control && kind == Prompt::Search => {
                let Some(m) = self.modal.as_mut() else { return };
                m.selected = !if m.secondary_focus { &m.secondary } else { &m.input }.is_empty();
            }
            KeyCode::Char('u') if control => {
                let m = self.modal.as_mut().unwrap();
                m.caret = None;
                if m.secondary_focus {
                    m.secondary.clear();
                } else {
                    m.input.clear();
                }
                self.edit_prompt("", false);
            }
            KeyCode::Char(c) if !control => self.edit_prompt(&c.to_string(), false),
            _ => {}
        }
    }
    // The initial Some guard keeps the modal present in error branches; successful dismissals do not reuse it.
    /// The actions of Git Branches row `at` (none for the popup's own commands).
    fn open_branch_menu(&mut self, at: usize) {
        let query = self.modal.as_ref().map(|m| m.input.clone()).unwrap_or_default();
        let Some(r) = self.session.state().branch_rows(&query).into_iter().nth(at) else { return };
        if self.session.branch_actions(&r.target).is_empty() {
            return;
        }
        self.prompt(Prompt::BranchMenu { target: r.target, label: r.label, query, row: at });
    }
    /// Runs a Git Branches row's action.
    /// `diff`: what a comparison action opens, read while the popup was open.
    fn branch_action(&mut self, target: code_core::branches::BranchTarget, action: code_core::branches::BranchAction, diff: Option<code_core::branches::GitDiff>) {
        use code_core::branches::{BranchAction, BranchTarget};
        self.dispatch(Command::CloseBranches);
        match (action, target) {
            (BranchAction::Checkout, t) => {
                if let Some(target) = t.checkout() {
                    self.dispatch(Command::Checkout(target));
                }
            }
            (BranchAction::NewBranchFrom, t) => self.prompt(Prompt::NewBranch { from: t.rev(), checkout: true }),
            (BranchAction::Open, BranchTarget::Worktree(path)) => self.dispatch(Command::OpenWorktree(path)),
            (BranchAction::OpenInNewWindow, BranchTarget::Worktree(path)) => {
                self.new_view = true;
                self.new_view_root = Some(path);
            }
            (BranchAction::CompareWithWorkingTree | BranchAction::BranchChanges | BranchAction::CompareWithCurrent, _) => {
                if let Some(diff) = diff {
                    self.git_diff(&diff);
                }
            }
            (BranchAction::CompareWithBranch, t) => if let Some(rev) = t.rev() { self.dispatch(Command::CompareBranchWith(rev)) },
            (BranchAction::Open | BranchAction::OpenInNewWindow, _) => {}
            (BranchAction::ToggleFavorite, t) => if let Some(rev) = t.rev() { self.dispatch(Command::ToggleFavoriteBranch(rev)) },
        }
    }
    /// Runs Lenz Diff on a Git comparison in this terminal, or shows why not.
    fn git_diff(&mut self, diff: &code_core::branches::GitDiff) {
        let exe = self.exe();
        match self.session.git_diff_launch(diff, &exe, true) {
            Ok(launch) => self.foreground = Some(launch),
            Err(e) => self.dispatch(Command::Notice(e)),
        }
    }
    /// Open Lenz Diff on Test Value Mismatch: a run asked for its first mismatch.
    fn take_test_difference(&mut self) {
        if !self.session.test_difference_pending() { return; }
        let exe = self.exe();
        match self.session.take_test_difference(&exe, true) {
            Some(Ok(launch)) => self.foreground = Some(launch),
            Some(Err(e)) => { self.session.dispatch(Command::Notice(e)); }
            None => {}
        }
    }

    /// This program, for the apps installed beside it.
    fn exe(&self) -> PathBuf {
        #[cfg(test)]
        if let Some(exe) = &self.exe {
            return exe.clone();
        }
        std::env::current_exe().and_then(std::fs::canonicalize).unwrap_or_default()
    }
    fn accept(&mut self) {
        let Some(m) = self.modal.as_ref() else { return };
        if matches!(m.kind, Prompt::Menu(_) | Prompt::LanguageServer) && self.choices().get(m.at).is_some_and(|c| c.disabled.is_some()) { return; }
        let (kind, input, secondary, at) =
            (m.kind.clone(), m.input.clone(), m.secondary.clone(), m.at);
        match kind {
            Prompt::Navigation => {
                if let Some(search) = self.session.state().navigation() {
                    self.accept_navigation(search.revision, at);
                }
            }
            Prompt::Menu(group) => match self.session.menu(group).get(at).map(|r| r.target) {
                Some(MenuTarget::Group(group)) => self.open_menu(Some(group), 1),
                Some(MenuTarget::Back) => {
                    let parent = group.and_then(CommandGroup::menu_parent);
                    let at = self.session.menu(parent).iter().position(|row| matches!(row.target, MenuTarget::Group(g) if Some(g) == group)).unwrap_or(0);
                    self.open_menu(parent, at);
                },
                Some(MenuTarget::Run(id)) => {
                    self.close_modal();
                    self.run(id);
                }
                Some(MenuTarget::AllCommands) => self.open_navigation(Scope::Actions),
                Some(MenuTarget::Separator) | None => {}
            },
            Prompt::Context { x, y, .. } => {
                let choice = self.choices().get(at).cloned();
                if let Some(Choice { target: ChoiceTarget::Context(entry), .. }) = choice { return self.step_context(entry, x, y); }
                let terminal_path = self.terminal_path_target.take();
                self.close_modal();
                if let Some(Choice {
                    target: ChoiceTarget::Action(id),
                    ..
                }) = choice
                {
                    if id == CommandId::PasteTerminalPath { self.terminal_path_target = terminal_path; }
                    self.run(id);
                }
            }
            Prompt::GoTo => match parse_line_column(&input) {
                Ok(at) => {
                    self.close_modal();
                    self.dispatch(Command::GoToLine(at));
                }
                Err(_) => {
                    self.modal.as_mut().unwrap().error =
                        Some("Enter a positive line or line:column".into())
                }
            },
            Prompt::Compare(left) => {
                let exe = self.exe();
                let launch = match input.is_empty() {
                    true => Err("Enter a file or folder path".to_string()),
                    false => self.session.compare_launch(&left, &self.resolve_path(&input), &exe, true),
                };
                match launch {
                    Ok(launch) => {
                        self.close_modal();
                        self.dispatch(Command::Notice(code_core::external::COMPARISON_NOTICE.into()));
                        self.foreground = Some(launch);
                    }
                    Err(e) => {
                        if let Some(modal) = self.modal.as_mut() {
                            modal.error = Some(e);
                        }
                    }
                }
            }
            Prompt::NewScratch => {
                if let Some(Choice { target: ChoiceTarget::ScratchKind(kind), .. }) = self.choices().get(at).cloned() {
                    self.close_modal();
                    self.focus = Focus::Text;
                    self.dispatch(Command::NewScratchFile(kind));
                }
            }
            Prompt::SaveAs(tab) => {
                if input.is_empty() {
                    if let Some(modal) = self.modal.as_mut() { modal.error = Some("Enter the new file's path".into()); }
                } else {
                    let path = self.resolve_path(&input);
                    self.close_modal();
                    self.dispatch(Command::SaveAs { tab, path });
                }
            }
            Prompt::ConfirmDelete { removal, from } => match self.session.delete_refusal(removal, &from) {
                Some(why) => {
                    if let Some(modal) = self.modal.as_mut() { modal.error = Some(why); }
                }
                None => {
                    self.close_modal();
                    self.dispatch(Command::DeleteEntry { removal, from });
                }
            },
            Prompt::PasteEntry(request) => match self.session.paste_entry_refusal(&request, input.trim()) {
                Some(why) => { if let Some(modal) = self.modal.as_mut() { modal.error = Some(why); } }
                None => { self.close_modal(); self.dispatch(Command::PasteExplorerEntry { request, name: input.trim().to_string() }); }
            },
            Prompt::Relocate { kind, from } => match self.session.relocate_refusal(kind, &from, &input) {
                Some(why) => {
                    if let Some(modal) = self.modal.as_mut() { modal.error = Some(why); }
                }
                None => {
                    self.close_modal();
                    self.dispatch(Command::RelocateEntry { kind, from, input });
                }
            },
            Prompt::Create { kind, dir } => {
                let name = input.trim().to_string();
                match self.session.create_refusal(&dir, &name) {
                    Some(why) => {
                        if let Some(modal) = self.modal.as_mut() { modal.error = Some(why); }
                    }
                    None => {
                        self.close_modal();
                        // A created file opens; the keys go to it, as in the desktop.
                        if kind == code_core::create::Kind::File { self.focus = Focus::Text; }
                        self.dispatch(Command::CreateEntry { kind, dir: dir.into(), name });
                    }
                }
            }
            Prompt::WorkspaceInput { rename } => {
                if rename && input.is_empty() { if let Some(m) = &mut self.modal { m.error = Some("Enter the new symbol name".into()); } }
                else { self.close_modal(); self.dispatch(if rename { Command::RenameSymbol(input) } else { Command::PreviewProjectReplace(input) }); }
            }
            Prompt::RenameTerminal { id, .. } => {
                if let Some(why) = self.session.terminal_rename_refusal(id, &input) {
                    if let Some(modal) = self.modal.as_mut() { modal.error = Some(why); }
                } else {
                    self.close_modal();
                    self.dispatch(Command::Terminal(code_core::terminal::Command::Rename { id, label: input }));
                }
            }
            Prompt::CreateTest => {
                if let Some(why) = self.session.create_test_refusal(&input) {
                    if let Some(modal) = self.modal.as_mut() { modal.error = Some(why); }
                } else {
                    self.close_modal();
                    // The new test opens; the keys go to it, as in the desktop.
                    self.focus = Focus::Text;
                    self.dispatch(Command::CreateTestAt { path: input });
                }
            }
            Prompt::TerminalPath => {
                if input.is_empty() {
                    if let Some(modal) = &mut self.modal { modal.error = Some("Enter a file or folder path".into()); }
                }
                else {
                    let path = self.resolve_path(&input);
                    self.close_modal();
                    self.terminal_command(code_core::terminal::Command::Paths(vec![path]));
                }
            }
            Prompt::Open | Prompt::OpenFolder | Prompt::OpenFolderInProjectTab => {
                let chosen = match (&kind, self.choices().get(at).map(|c| c.target.clone())) {
                    (Prompt::OpenFolder | Prompt::OpenFolderInProjectTab, Some(ChoiceTarget::Path(path))) => Some(path),
                    _ => None,
                };
                // Nothing typed opens only a recent project chosen from the list; a typed path is taken exactly, spaces included.
                let picked = chosen.is_some();
                let path = chosen.unwrap_or_else(|| self.resolve_path(&input));
                let target = if kind == Prompt::Open { code_core::open_path::Kind::File } else { code_core::open_path::Kind::Folder };
                if (input.is_empty() && !picked) || target.validate(path.clone()).is_err() {
                    self.modal.as_mut().unwrap().error = Some("Enter an existing file or folder path".into());
                } else {
                    self.close_modal();
                    if kind == Prompt::OpenFolderInProjectTab {
                        self.new_view = true;
                        self.new_view_root = Some(path);
                    } else if kind == Prompt::OpenFolder {
                        self.open_root(path);
                    } else {
                        self.dispatch(Command::Open(path));
                    }
                }
            }
            Prompt::ServerRuntime => {
                if let Some(Choice {
                    target: ChoiceTarget::ServerRuntime(path),
                    ..
                }) = self.choices().get(at).cloned()
                {
                    if let Some(modal) = &mut self.modal {
                        modal.input = path
                            .as_ref()
                            .map_or_else(String::new, |p| p.display().to_string());
                    }
                    self.dispatch(Command::SetServerRuntime(path));
                }
            }
            Prompt::SqlMetadata => {
                self.close_modal();
                self.dispatch(Command::ConfigureSqlMetadata(input));
            }
            Prompt::MavenProfiles => {
                self.close_modal();
                self.dispatch(Command::SetMavenProfiles(input));
            }
            Prompt::WorkspaceRoot => {
                let path = (!input.is_empty()).then(|| self.resolve_path(&input));
                if path.as_ref().is_some_and(|p| !p.is_dir()) {
                    self.modal.as_mut().unwrap().error =
                        Some("Workspace root must be a folder".into());
                } else {
                    self.close_modal();
                    self.dispatch(Command::SetWorkspaceRoot(path));
                }
            }
            Prompt::Search => {
                if self.session.search_refusal(&input).is_some() {
                    return;
                }
                self.close_modal();
                self.dispatch(Command::Search {
                    query: input,
                    scope: if secondary.trim().is_empty() {
                        SearchIn::Project
                    } else {
                        SearchIn::Matching(secondary)
                    },
                });
            }
            // From the replacement field Enter replaces the current match and keeps the prompt for the next one;
            // from the query field it steps on and closes, as before.
            Prompt::Find if self.modal.as_ref().is_some_and(|m| m.secondary_focus) => {
                self.dispatch(Command::ReplaceFind { all: false });
            }
            Prompt::Find => self.run(CommandId::NextMatch),
            Prompt::Declarations | Prompt::Symbols => {
                self.close_modal();
                self.focus = Focus::Results;
            }
            Prompt::Help | Prompt::Details { .. } => self.close_modal(),
            Prompt::NewBranch { from, checkout } => match self.session.validate_branch_name(&input) {
                Ok(()) => {
                    self.close_modal();
                    self.dispatch(Command::NewBranch { name: input.trim().to_string(), from, checkout });
                }
                Err(e) => if let Some(m) = self.modal.as_mut() { m.error = Some(e) },
            },
            Prompt::Revision => match self.session.validate_revision(&input) {
                Ok(_) => {
                    self.close_modal();
                    self.dispatch(Command::Checkout(lenz_content::branches::Target::Detached(input.trim().to_string())));
                }
                Err(e) => if let Some(m) = self.modal.as_mut() { m.error = Some(e) },
            },
            Prompt::Mnemonic => {}
            // Enter on a keymap row asks for the next key instead of closing the dialog.
            Prompt::Keymap => {
                let command = self.choices().get(at).and_then(|c| match c.target {
                    ChoiceTarget::Keymap(command) => Some(command),
                    _ => None,
                });
                if let Some(modal) = &mut self.modal {
                    modal.capture = command;
                    modal.error = None;
                }
            }
            // A section's Show more row lists the rest of it; the highlight stays on the first row it brings in.
            Prompt::Branches if let Some(ChoiceTarget::Branch(code_core::branches::BranchTarget::More(section))) = self.choices().get(at).map(|c| c.target.clone()) => {
                self.dispatch(Command::ExpandBranches(section));
            }
            // A folder row opens or closes; the highlight stays on it.
            Prompt::Branches if let Some(ChoiceTarget::Branch(code_core::branches::BranchTarget::Folder(section, name))) = self.choices().get(at).map(|c| c.target.clone()) => {
                self.dispatch(Command::ToggleBranchFolder(section, name));
            }
            // A star changes the list, not the repository: back to the list, on the same branch where it moved.
            Prompt::BranchMenu { ref query, row, .. } if let Some(ChoiceTarget::BranchAction(target, code_core::branches::BranchAction::ToggleFavorite)) = self.choices().get(at).map(|c| c.target.clone()) => {
                let query = query.clone();
                if let Some(rev) = target.rev() { self.dispatch(Command::ToggleFavoriteBranch(rev)); }
                let at = self.session.state().branch_rows(&query).iter().position(|r| r.target == target).unwrap_or(row);
                self.prompt(Prompt::Branches);
                if let Some(m) = self.modal.as_mut() { (m.input, m.at) = (query, at); }
            }
            // Enter on the current branch or worktree does nothing (its other actions are in its menu), as in the GUI.
            Prompt::Branches if self.choices().get(at).is_some_and(|c| matches!(&c.target, ChoiceTarget::Branch(t) if !matches!(t, code_core::branches::BranchTarget::Action(_)) && self.session.branch_enter(t).is_none())) => {}
            _ => {
                let Some(choice) = self.choices().get(at).cloned() else {
                    return;
                };
                if matches!(choice.target, ChoiceTarget::Information) {
                    return;
                }
                if let Some(why) = choice.disabled {
                    self.modal.as_mut().unwrap().error = Some(why.into());
                    return;
                }
                // Asked while the popup is open: what Enter does depends on it (Compare with Worktree compares).
                let enter = match &choice.target {
                    ChoiceTarget::Branch(t) => self.session.branch_enter(t),
                    _ => None,
                };
                // and what it compares: closing the popup ends Compare with Branch…'s pair
                let diff = match &choice.target {
                    ChoiceTarget::Branch(t) => enter.and_then(|a| self.session.branch_diff(t, a)),
                    ChoiceTarget::BranchAction(t, a) => self.session.branch_diff(t, *a),
                    _ => None,
                };
                self.close_modal();
                match choice.target {
                    ChoiceTarget::Context(_) | ChoiceTarget::Information | ChoiceTarget::ServerRuntime(_) | ChoiceTarget::Keymap(_) => {}
                    ChoiceTarget::Action(id) => self.run(id),
                    // Asks where when this tab already has a project open.
                    ChoiceTarget::Path(path) if kind == Prompt::RecentRoots => self.dispatch(Command::OpenProject(path)),
                    ChoiceTarget::Path(path) if matches!(kind, Prompt::ScratchFiles(_)) => {
                        self.focus = Focus::Text;
                        self.dispatch(Command::OpenScratch(path));
                    }
                    ChoiceTarget::Path(path) => self.dispatch(Command::Open(path)),
                    ChoiceTarget::Theme(id) => {
                        if let Some(theme) = ThemeSelection::from_id(&id) {
                            self.dispatch(Command::Theme(ThemeCommand::Select(theme)));
                        }
                    }
                    ChoiceTarget::Place(place) => self.dispatch(Command::GoToPlace(place)),
                    ChoiceTarget::ScratchKind(kind) => {
                        self.focus = Focus::Text;
                        self.dispatch(Command::NewScratchFile(kind));
                    }
                    ChoiceTarget::Branch(target) => match target {
                        code_core::branches::BranchTarget::Action(id) => self.run(id),
                        t => {
                            if let Some(action) = enter {
                                self.branch_action(t, action, diff);
                            }
                        }
                    },
                    ChoiceTarget::BranchAction(target, action) => self.branch_action(target, action, diff),
                    ChoiceTarget::Sibling { pane, crumb, index } => {
                        self.dispatch(Command::FocusPane(pane));
                        if let Some(s) = self.session.state().siblings(pane, crumb).get(index) {
                            match s.target.clone() {
                                SiblingTarget::Folder(path) => {
                                    self.dispatch(Command::RevealInTree(path));
                                    self.tree_shown = true;
                                    self.focus = Focus::Tree;
                                }
                                SiblingTarget::File(path) => {
                                    if let Some(location) = code_core::archive::Location::from_uri(Path::new(path.as_ref())) {
                                        self.focus = Focus::Text;
                                        self.dispatch(Command::OpenArchiveEntry(location));
                                    } else if let Some(project) = self.session.state().project() {
                                        self.dispatch(Command::Open(project.root().join(&*path)));
                                    }
                                }
                                SiblingTarget::Line(line) => self.dispatch(Command::GoToLine(
                                    lenz_content::goto::LineColumn {
                                        line: (line + 1).try_into().unwrap_or(u32::MAX),
                                        column: Some(1),
                                    },
                                )),
                            }
                        }
                    }
                }
            }
        }
    }
    fn resolve_path(&self, input: &str) -> PathBuf {
        let cwd = self.session.state().project().map_or_else(
            || std::env::current_dir().unwrap_or_default(), |p| p.root().to_owned(),
        );
        code_core::open_path::expand(input, &cwd)
    }
    #[cfg(test)]
    pub(crate) fn enable_draft_input_for_test(&mut self) { self.session.enable_text_input_for_test(); }

    fn draft_context(&self) -> bool {
        self.session.text_input_enabled() && self.session.vim_insert_allowed() && self.modal.is_none() && self.focus == Focus::Text
            && self.session.state().active().and_then(|t| self.session.state().view(t.id())).is_some_and(|v| !matches!(v.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)))
    }

    fn draft_target(&self) -> Option<(TabId, SnapshotKey, std::ops::Range<usize>)> {
        if !self.draft_context() { return None; }
        let state = self.session.state();
        let view = state.view(state.active()?.id())?;
        if view.edit_disabled().is_some() || matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return None; }
        let range = if let Some(selection) = view.tab().selection() { selection.range() }
            else { let start = view.snapshot().line_range(view.tab().top_line())?.start; start..start };
        Some((view.tab().id(), view.snapshot().key(), range))
    }

    /// Typed text replaces every selection of the focused view; the core makes it one transaction.
    fn replace_draft_input(&mut self, text: &str, kind: EditKind) -> bool {
        if self.draft_target().is_none() {
            if self.draft_context() && self.session.disabled(CommandId::Paste).is_some() { return true; }
            return false;
        }
        self.dispatch(Command::InsertText { text: text.to_owned(), kind });
        true
    }

    fn draft_key(&mut self, key: KeyEvent) -> bool {
        if !self.draft_context() { return false; }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let other = key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::META);
        match key.code {
            KeyCode::Home | KeyCode::End if !other => {
                let motion=match (control,key.code) { (true,KeyCode::Home)=>Motion::DocumentStart,(true,_)=>Motion::DocumentEnd,(false,KeyCode::Home)=>Motion::LineStart,_=>Motion::LineEnd };
                self.dispatch(if key.modifiers.contains(KeyModifiers::SHIFT){Command::Extend(motion)}else{Command::MoveCaret(motion)});
                true
            }
            KeyCode::Char('z') if control && !other => {
                if self.draft_target().is_none() { return false; }
                self.run(if key.modifiers.contains(KeyModifiers::SHIFT) { CommandId::Redo } else { CommandId::Undo });
                true
            }
            // Ctrl+Shift+V is Markdown Source / Preview, as in the GUI, not Paste.
            KeyCode::Char('x' | 'v') if control && !other && !(key.code == KeyCode::Char('v') && key.modifiers.contains(KeyModifiers::SHIFT)) => {
                if !self.session.text_input_enabled() { return false; }
                self.run(if key.code == KeyCode::Char('x') { CommandId::Cut } else { CommandId::Paste }); true
            }
            // Cmd+Backspace, where the terminal reports Cmd (the kitty keyboard protocol), deletes the lines the
            // selections touch, as in the GUI and IntelliJ's macOS keymap. Most macOS terminals send it as Ctrl+U
            // instead (iTerm2's Natural Text Editing, Ghostty), so on macOS Ctrl+U in the text does the same.
            KeyCode::Backspace if key.modifiers.contains(KeyModifiers::SUPER) && !control && !key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::META | KeyModifiers::SHIFT) => {
                if self.draft_target().is_none() { return false; }
                self.run(CommandId::DeleteLine); true
            }
            KeyCode::Char('u') if control && !other && !key.modifiers.contains(KeyModifiers::SHIFT) && CMD_BACKSPACE_IS_CTRL_U => {
                if self.draft_target().is_none() { return false; }
                self.run(CommandId::DeleteLine); true
            }
            // Ctrl (where the terminal reports it with Backspace) or Alt deletes to the word stop, as IntelliJ's
            // Ctrl+Backspace / Ctrl+Delete; a Ctrl+Backspace sent as Ctrl+H or Ctrl+W stays that key's command.
            KeyCode::Backspace | KeyCode::Delete if !key.modifiers.intersects(KeyModifiers::SUPER | KeyModifiers::META) => {
                if self.draft_target().is_none() { return false; }
                let word = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                self.dispatch(Command::Delete { backward: key.code == KeyCode::Backspace, word }); true
            }
            KeyCode::Enter if !control && !other => {
                let newline = self.session.state().active().and_then(|t| self.session.state().view(t.id())).map_or("\n", |v| v.input_newline());
                self.replace_draft_input(newline, EditKind::Typing)
            }
            // Tab indents what is selected (or inserts the file's step); Shift+Tab, sent as BackTab or Tab+Shift,
            // takes a step back. A completion popup took the key before this.
            KeyCode::Tab | KeyCode::BackTab if !control && !key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::META) => {
                if self.draft_target().is_none() { return false; }
                let outdent = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
                self.run(if outdent { CommandId::OutdentSelection } else { CommandId::IndentSelection });
                true
            }
            KeyCode::Char(character) if !control && !other && !character.is_control() => self.replace_draft_input(&character.to_string(), EditKind::Typing),
            _ => false,
        }
    }

    /// Ctrl+Space (or the terminal's NUL for it) asks for completion; while its popup shows, it takes Up/Down/Page
    /// keys, Tab/Enter (accept) and Esc. Every other key, punctuation included, types as usual.
    fn completion_key(&mut self, key: KeyEvent) -> bool {
        if !self.draft_context() { return false; }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let other = key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::SUPER | KeyModifiers::META);
        if !other && (key.code == KeyCode::Null || (control && key.code == KeyCode::Char(' '))) { self.run(CommandId::Completion); return true; }
        // The quick-fix list takes the same keys while it shows.
        if !control && !other && self.session.state().code_actions().is_some() {
            let command = match key.code {
                KeyCode::Up => Command::MoveCodeAction(-1),
                KeyCode::Down => Command::MoveCodeAction(1),
                KeyCode::PageUp => Command::MoveCodeAction(-(crate::render::COMPLETION_ROWS as isize)),
                KeyCode::PageDown => Command::MoveCodeAction(crate::render::COMPLETION_ROWS as isize),
                KeyCode::Enter | KeyCode::Tab => Command::ApplyCodeAction,
                KeyCode::Esc => Command::CloseCodeActions,
                _ => return false,
            };
            self.dispatch(command);
            return true;
        }
        if !control && !other && key.code == KeyCode::Esc && self.session.state().completion().is_none() && self.session.state().signature_help().is_some() {
            self.dispatch(Command::CloseSignature);
            return true;
        }
        if key.modifiers==KeyModifiers::ALT && self.session.state().completion().is_some() && matches!(key.code,KeyCode::PageUp|KeyCode::PageDown|KeyCode::Home|KeyCode::End) {
            let height=self.layout.completion_doc.height as usize;
            let maximum=self.layout.completion_doc_rows.saturating_sub(height);
            let top=self.layout.completion_doc_top;
            self.layout.completion_doc_top=match key.code {KeyCode::Home=>0,KeyCode::End=>maximum,KeyCode::PageUp=>top.saturating_sub(height),_=>top.saturating_add(height).min(maximum)};
            return true;
        }
        if control || other || self.session.state().completion().is_none() { return false; }
        let command = match key.code {
            KeyCode::Up => Command::MoveCompletion(-1),
            KeyCode::Down => Command::MoveCompletion(1),
            KeyCode::PageUp => Command::MoveCompletion(-(crate::render::COMPLETION_ROWS as isize)),
            KeyCode::PageDown => Command::MoveCompletion(crate::render::COMPLETION_ROWS as isize),
            KeyCode::Enter | KeyCode::Tab => Command::AcceptCompletion,
            KeyCode::Esc => Command::CloseCompletion,
            _ => return false,
        };
        self.dispatch(command);
        true
    }

    fn explorer_search_key(&mut self, key: KeyEvent) -> bool {
        use code_core::session::ExplorerSearchInput as Search;
        if self.focus != Focus::Tree { return false; }
        let active = !self.session.state().explorer_search().query().is_empty();
        let Some(input) = lenz_terminal_ui::tree::search_input(key, active) else { return false };
        self.remember_explorer();
        if matches!(&input, Search::Activate) && self.session.state().tree_rows().nth(self.tree_at)
            .is_some_and(|row| self.session.state().archive_tree().is_member(&row.path)) {
            self.focus = Focus::Text;
        }
        self.dispatch(Command::ExplorerSearch(input));
        true
    }

    /// The recent projects whose name or location holds `query`, as choices: the name, then where it lives.
    fn recent_choices(&self, query: &str) -> Vec<Choice> {
        // The folder and branch marks: Nerd Font glyphs with file icons on, else the plain marks Lenz uses elsewhere
        // (`⎇` as in the branch selector).
        let (folder, branch) = if self.nerd_icons() { ("\u{f07b}", "\u{e725}") } else { ("⌂", "⎇") };
        let home = code_core::start::home();
        self.session.recent_projects(query)
            .into_iter()
            .map(|r| {
                let path = code_core::start::tilde(&r.path, home.as_deref());
                let detail = match r.branch { Some(b) => format!("{folder} {path}  {branch} {b}"), None => format!("{folder} {path}") };
                Choice { label: r.name, detail: Some(detail), disabled: None, section: None, target: ChoiceTarget::Path(r.path) }
            })
            .collect()
    }

    /// The folders the Open Folder prompt suggests for `input`, read once per input (the prompt redraws often).
    fn folder_suggestions(&self, input: &str) -> Vec<PathBuf> {
        let mut cache = self.folder_suggestions.borrow_mut();
        if let Some((typed, found)) = cache.as_ref() && typed == input { return found.clone(); }
        let found = code_core::start::folder_suggestions(input, |typed| self.resolve_path(typed));
        *cache = Some((input.to_owned(), found.clone()));
        found
    }

    /// Run welcome-screen row `i`: its command, or its recent project or file opened.
    fn run_start_item(&mut self, i: usize) {
        match self.session.state().start_items().into_iter().nth(i) {
            Some(StartItem::Command(id)) => self.run(id),
            Some(StartItem::RecentFolder(root)) => self.open_root(root),
            Some(StartItem::RecentFile(path)) => self.dispatch(Command::Open(path)),
            None => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc && key.modifiers.is_empty() && self.session.workspace_busy() {
            self.dispatch(Command::CancelWorkspaceEdit); return;
        }
        // The debug view's evaluate line and variables take their keys before the keymap's (Alt+Enter watches).
        if self.modal.is_none() && !self.log_focus && self.focus == Focus::Results && self.debug_focus != crate::debug_panel::DebugFocus::List
            && self.debug_panel_key(key) {
            return;
        }
        // The welcome screen: Up/Down choose a row, Enter runs it.
        if self.modal.is_none() && !self.log_focus && self.focus == Focus::Text && !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::Enter) && !self.session.state().start_items().is_empty()
        {
            if key.code == KeyCode::Enter { return self.run_start_item(self.session.state().start_selected()); }
            return self.dispatch(Command::StepStart { forward: key.code == KeyCode::Down });
        }
        if self.log_focus && self.session.state().activity_log_shown() {
            if key_press(key).and_then(|press| self.session.key_command(&press)) == Some(CommandId::FindAction) { self.log_focus = false; return self.key(key); }
            let page = self.layout.activity.height.saturating_sub(1) as usize;
            let maximum = self.session.state().activity_log_rows(self.layout.activity.width.saturating_sub(2) as usize).len().saturating_sub(page);
            match key.code {
                KeyCode::Esc => self.run(CommandId::ToggleActivityLog),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => self.run(CommandId::CopyActivityLog),
                KeyCode::Up => self.log_scroll = self.log_scroll.saturating_add(1).min(maximum),
                KeyCode::PageUp => self.log_scroll = self.log_scroll.saturating_add(page).min(maximum),
                KeyCode::Down => self.log_scroll = self.log_scroll.saturating_sub(1),
                KeyCode::PageDown => self.log_scroll = self.log_scroll.saturating_sub(page),
                KeyCode::Home => self.log_scroll = maximum,
                KeyCode::End => self.log_scroll = 0,
                KeyCode::Tab | KeyCode::BackTab | KeyCode::F(10) => { self.log_focus = false; return self.key(key); }
                _ => {}
            }
            return;
        }
        #[cfg(feature = "ai")]
        if self.result_key(key) { return; }
        // The Walkthrough's note at the pane's foot is closed first.
        if self.modal.is_none() && key.code == KeyCode::Esc && key.modifiers.is_empty() && self.walk_escape() { return; }
        if self.modal.is_none() && self.focus == Focus::Text {
            let press = key_press(key).map(|mut press| {
                if let KeyCode::Char(c) = key.code { press.key = c.to_string(); press.shift = false; }
                press
            });
            if let Some(press) = press.filter(|press| self.session.vim_handles(press)) {
                self.dispatch(Command::VimKey(press));
                return;
            }
        }
        if self.focus == Focus::Tree && key.code == KeyCode::Delete && key.modifiers.is_empty() {
            return self.run(CommandId::DeleteExplorerEntry);
        }
        // Alt+Left / Alt+Right in the results panel go through its earlier and later lists, before the keymap's Back.
        if self.focus == Focus::Results && key.modifiers == KeyModifiers::ALT && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            return self.run(if key.code == KeyCode::Left { CommandId::PreviousResults } else { CommandId::NextResults });
        }
        if self.explorer_search_key(key) { return; }
        if self.csv_key(key) { return; }
        if self.completion_key(key) { return; }
        if self.draft_key(key) { return; }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if alt && let KeyCode::Char(c @ '0'..='9') = key.code {
            self.dispatch(Command::JumpMnemonic(c));
            return;
        }
        if ctrl
            && shift
            && let KeyCode::Char(c @ '0'..='9') = key.code
        {
            self.dispatch(Command::SetMnemonic(c));
            return;
        }
        if self.focus == Focus::Tree && ctrl && !alt && !shift {
            let action = match key.code { KeyCode::Char('c') => Some(CommandId::CopyExplorerEntry), KeyCode::Char('v') => Some(CommandId::PasteExplorerEntry), _ => None };
            if let Some(action) = action { return self.run(action); }
        }
        // IntelliJ's Stretch keys in a focused panel, before the keymap's (Ctrl+Shift+Up/Down move lines in the text).
        if ctrl && shift && !alt {
            let stretch = match (self.focus, key.code) {
                (Focus::Tree, KeyCode::Left) => Some(CommandId::NarrowExplorer),
                (Focus::Tree, KeyCode::Right) => Some(CommandId::WidenExplorer),
                (Focus::Results, KeyCode::Up) => Some(CommandId::TallerResults),
                (Focus::Results, KeyCode::Down) => Some(CommandId::ShorterResults),
                _ => None,
            };
            if let Some(id) = stretch { return self.run(id); }
        }
        // Semantic commands take their keys from the session's keymap: a preset or an override changes what runs, and
        // an unavailable command says why instead of vanishing. Typing keys are never bound there.
        if let Some(id) = key_press(key).and_then(|press| self.session.key_command(&press)) {
            // A held search key must not reopen its list over and over.
            let opener = matches!(id, CommandId::SearchEverywhere | CommandId::FindFile | CommandId::FindSymbol | CommandId::FindAction | CommandId::RecentFiles);
            if key.kind != KeyEventKind::Repeat || !opener {
                self.run(id);
            }
            return;
        }
        if alt && shift && !ctrl && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            let target = {
                let state = self.session.state();
                state.active().and_then(|tab| {
                    let pane = state.focused_pane();
                    state
                        .pane_tabs(pane)
                        .position(|t| t.id() == tab.id())
                        .map(|index| (tab.id(), pane, index))
                })
            };
            if let Some((tab, pane, index)) = target {
                let index = if key.code == KeyCode::Left {
                    index.saturating_sub(1)
                } else {
                    index.saturating_add(1)
                };
                self.dispatch(Command::MoveTab { tab, pane, index });
            }
            return;
        }
        // macOS Word Motion: Option+Left/Right move by word in the text, as in the desktop app; Back and Forward stay in
        // the menus then. A terminal sending Option+arrows as Esc b / Esc f (Terminal.app's default) reaches Lenz as
        // Alt+B / Alt+F. Off (the default), Alt+Left/Right stay Back/Forward.
        if self.mac_keys && self.session.state().mac_word_motion() && alt && !ctrl && !shift && self.focus == Focus::Text && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            self.dispatch(Command::MoveCaret(if key.code == KeyCode::Left { Motion::WordLeft } else { Motion::WordRight }));
            return;
        }
        let action = match (key.code, ctrl, shift, alt) {
            (KeyCode::F(10), _, _, _) | (KeyCode::Char(':'), false, _, _) => {
                self.open_navigation(Scope::Actions);
                return;
            }
            (KeyCode::F(1), _, _, _) | (KeyCode::Char('?'), false, _, _) => {
                self.prompt(Prompt::Help);
                return;
            }
            (KeyCode::Char('v' | 'V'), true, true, _) => Some(CommandId::MarkdownSource),
            (KeyCode::Char('/'), false, _, _) => Some(CommandId::FindInFile),
            (KeyCode::Char('a'), true, _, _) => Some(CommandId::SelectAll),
            (KeyCode::Char('c'), true, _, _) => Some(CommandId::Copy),
            (KeyCode::Char('t'), true, _, _) => Some(CommandId::FindDeclarations),
            (KeyCode::Char('e' | 'E'), true, true, _) => {
                self.tree_shown = true;
                self.focus = Focus::Tree;
                return;
            }
            (KeyCode::Char('b'), true, false, false) => Some(CommandId::ToggleExplorer),
            (KeyCode::Char('`'), true, false, _) => Some(CommandId::GitBranches),
            (KeyCode::Char('k' | 'K'), true, true, _) => Some(CommandId::PinTab),
            (KeyCode::Char('1'), true, _, _) => {
                self.dispatch(Command::FocusPane(0));
                return;
            }
            (KeyCode::Char('2'), true, _, _) => {
                self.dispatch(Command::FocusPane(1));
                return;
            }
            (KeyCode::Tab, true, true, _) | (KeyCode::BackTab, true, _, _) => {
                Some(CommandId::PreviousTab)
            }
            (KeyCode::Tab, true, false, _) => Some(CommandId::NextTab),
            (KeyCode::Left, true, _, true) => {
                self.dispatch(Command::ScrollColumn(
                    self.session.state().column().saturating_sub(4),
                ));
                return;
            }
            (KeyCode::Right, true, _, true) => {
                self.dispatch(Command::ScrollColumn(
                    self.session.state().column().saturating_add(4),
                ));
                return;
            }
            (KeyCode::Left, _, _, true) => Some(CommandId::Back),
            (KeyCode::Right, _, _, true) => Some(CommandId::Forward),
            _ => None,
        };
        if let Some(id) = action {
            if key.kind != KeyEventKind::Repeat
                || !matches!(
                    id,
                    CommandId::SearchEverywhere
                        | CommandId::FindFile
                        | CommandId::FindSymbol
                        | CommandId::FindAction
                        | CommandId::RecentFiles
                )
            {
                self.run(id);
            }
            return;
        }
        if key.code == KeyCode::Esc {
            let archive_parent = if self.focus == Focus::Tree && self.session.state().active().is_none() {
                self.session.state().tree_rows().nth(self.tree_at)
                    .filter(|row| self.session.state().archive_tree().is_virtual(&row.path)).map(|row| row.path.clone())
            } else { None };
            if self.session.state().documentation().is_some() {
                self.dispatch(Command::CloseDocumentation);
            } else if self.session.state().asking().is_some() {
                self.dispatch(Command::CancelSemantic);
            } else if self.focus == Focus::Results && self.session.state().results().is_some() {
                // A running search is stopped first, keeping what it found; then hidden, not closed: Show / Hide
                // Results brings them back.
                self.dispatch(if self.session.disabled(CommandId::StopSearch).is_none() { Command::StopSearch } else { Command::ToggleResults });
            } else if self.focus == Focus::Tree && !self.session.state().tree_marks().is_empty() {
                // First the explorer's marks, as in the GUI; the next Esc leaves the explorer.
                self.dispatch(Command::ClearTreeMarks);
            } else if let Some(path) = archive_parent {
                self.dispatch(Command::ArchiveTreeParent { path });
            } else if self.focus == Focus::Text && self.session.disabled(CommandId::CollapseSelections).is_none() {
                // Several cursors go back to one before Esc means leaving the text.
                self.run(CommandId::CollapseSelections);
            } else if self.focus == Focus::Text && self.session.state().active().is_some_and(|t| t.find().is_some()) {
                // A find kept after F6 or a click in the text closes next, as from its prompt.
                self.dispatch(Command::CloseFind);
            } else {
                self.focus = Focus::Text;
            }
            return;
        }
        // In the results panel Tab turns an outline into the server's symbols and back, and a hierarchy around, as
        // in the desktop; elsewhere it moves the keys between panels.
        if self.focus == Focus::Results && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) && self.debug_panel_key(key) {
            return;
        }
        if key.code == KeyCode::Tab && !shift && self.focus == Focus::Results && let Some(id) = self.results_tab_command() {
            self.run(id);
            return;
        }
        if key.code == KeyCode::Tab || key.code == KeyCode::BackTab {
            let browser_only = self.tree_shown && self.session.state().active().is_none() && !self.session.state().archive_tree().rows().is_empty();
            let mut available = if browser_only { Vec::new() } else { vec![Focus::Text] };
            if self.tree_shown && self.session.state().shows_explorer() {
                available.push(Focus::Tree);
            }
            if self.session.state().results().is_some() {
                available.push(Focus::Results);
            }
            let at = available.iter().position(|f| *f == self.focus).unwrap_or(0);
            let delta = if shift || key.code == KeyCode::BackTab {
                available.len() - 1
            } else {
                1
            };
            self.focus = available[(at + delta) % available.len()];
            return;
        }
        // Ctrl reaches the text only with the caret keys (word and document motions, a row's scroll).
        let caret_key = matches!(key.code, KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End);
        if ctrl && !(self.focus == Focus::Text && !alt && caret_key) {
            return;
        }
        if self.focus == Focus::Results && self.debug_panel_key(key) {
            return;
        }
        match self.focus {
            Focus::Tree => {
                // Space selects the entry with the others, or takes it out; Shift+arrows select a range; Esc ends it.
                if key.code == KeyCode::Char(' ') {
                    let path = self.session.state().tree_rows().nth(self.tree_at).map(|r| r.path.clone());
                    if let Some(path) = path {
                        self.dispatch(Command::MarkTreeRow { path, selected: None });
                    }
                // j/k step too (plain letters go to speed search; held with Alt they reach here)
                } else if let Some(key) = lenz_terminal_ui::tree::key(match key.code { KeyCode::Char('j') => KeyCode::Down, KeyCode::Char('k') => KeyCode::Up, code => code }) {
                    self.tree_key(key, shift);
                }
            }
            Focus::Results => {
                let len = self.session.state().results().map_or(0, |r| r.rows().len());
                if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) {
                    self.result_activate(key.code == KeyCode::Enter);
                } else if matches!(key.code, KeyCode::Right | KeyCode::Left) {
                    self.result_fold(key.code == KeyCode::Right);
                } else {
                    self.results_at = stepped(
                        self.results_at,
                        len,
                        key.code,
                        self.layout.results.height.max(1) as usize,
                    );
                    if let Some(Row::Hit(index)) = self
                        .session
                        .state()
                        .results()
                        .and_then(|r| r.rows().get(self.results_at))
                    {
                        self.dispatch(Command::SelectResult(*index));
                    }
                }
            }
            Focus::Breadcrumbs => {
                #[cfg(feature = "ai")]
                if self.walk_page(key.code) { return; }
                let pane = self.session.state().focused_pane();
                let len = self
                    .session
                    .state()
                    .breadcrumbs_for(pane)
                    .map_or(0, |b| b.crumbs.len());
                match key.code {
                    KeyCode::Left => self.crumb_at = self.crumb_at.saturating_sub(1),
                    KeyCode::Right => {
                        self.crumb_at = (self.crumb_at + 1).min(len.saturating_sub(1))
                    }
                    KeyCode::Enter | KeyCode::Down | KeyCode::Char(' ') => {
                        self.prompt(Prompt::Siblings {
                            pane,
                            crumb: self.crumb_at,
                        })
                    }
                    _ => {}
                }
            }
            Focus::Text => {
                // IntelliJ's word and document motions: Ctrl+arrows by word, Shift to select; Ctrl+Up/Down scroll a row.
                if ctrl && !alt && !shift && matches!(key.code, KeyCode::Up | KeyCode::Down) {
                    self.dispatch(Command::ScrollRows(if key.code == KeyCode::Up { -1 } else { 1 }));
                    return;
                }
                let motion = match key.code {
                    KeyCode::Left if ctrl => Some(Motion::WordLeft),
                    KeyCode::Right if ctrl => Some(Motion::WordRight),
                    KeyCode::Home if ctrl => Some(Motion::DocumentStart),
                    KeyCode::End if ctrl => Some(Motion::DocumentEnd),
                    KeyCode::Left => Some(Motion::Left),
                    KeyCode::Right => Some(Motion::Right),
                    KeyCode::Up => Some(Motion::Up),
                    KeyCode::Down => Some(Motion::Down),
                    KeyCode::Home => Some(Motion::LineStart),
                    KeyCode::End => Some(Motion::LineEnd),
                    _ => None,
                };
                if shift && let Some(motion) = motion {
                    self.dispatch(Command::Extend(motion));
                    return;
                }
                if matches!(
                    key.code,
                    KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                ) && self.session.state().active().is_some_and(|tab| {
                    self.session.state().view(tab.id()).is_some()
                        && !matches!(
                            self.session.state().view(tab.id()).and_then(|v| v.rendering()),
                            Some(Rendering::Preview(_) | Rendering::Pending)
                        )
                }) && let Some(motion) = motion
                {
                    self.dispatch(Command::MoveCaret(motion));
                    return;
                }
                let page = self
                    .layout
                    .panes
                    .iter()
                    .find(|p| p.pane == self.session.state().focused_pane())
                    .map_or(20, |p| p.text.height.max(1) as isize);
                match key.code {
                    KeyCode::Down | KeyCode::Char('j') => self.dispatch(Command::ScrollRows(1)),
                    KeyCode::Up | KeyCode::Char('k') => self.dispatch(Command::ScrollRows(-1)),
                    KeyCode::PageDown | KeyCode::Char(' ') => {
                        self.dispatch(Command::ScrollRows(page))
                    }
                    KeyCode::PageUp => self.dispatch(Command::ScrollRows(-page)),
                    KeyCode::Home => {
                        self.dispatch(Command::ScrollColumn(0));
                        self.dispatch(Command::Scroll(0));
                    }
                    KeyCode::End => self.dispatch(Command::Scroll(usize::MAX)),
                    KeyCode::Left => self.dispatch(Command::ScrollColumn(
                        self.session.state().column().saturating_sub(4),
                    )),
                    KeyCode::Right => self.dispatch(Command::ScrollColumn(
                        self.session.state().column().saturating_add(4),
                    )),
                    KeyCode::Char('q') => self.quit = true,
                    _ => {}
                }
            }
        }
        self.clamp();
    }
    /// A tree key: moves, folds and opens as the shared tree has them, an archive's virtual rows climbing to their
    /// listing.
    fn tree_key(&mut self, key: lenz_content::tree::Key, extend: bool) {
        use lenz_content::tree::{Action, Key};
        let state = self.session.state();
        let row = state.tree_rows().nth(self.tree_at).cloned();
        let virtual_row = row.as_ref().is_some_and(|row| state.archive_tree().is_virtual(&row.path));
        if key == Key::Left && virtual_row && let Some(row) = row.as_ref().filter(|row| row.dir != Some(true)) {
            self.dispatch(Command::ArchiveTreeParent { path: row.path.clone() });
            return;
        }
        let page = self.layout.tree.height.max(1) as usize;
        let path = |state: &code_core::session::State, i: usize| state.tree_rows().nth(i).map(|r| r.path.clone());
        match lenz_content::tree::action(state.tree_rows(), self.tree_at, key, page) {
            Action::Select(i) if extend => self.tree_extend(i),
            Action::Select(i) => self.tree_at = i,
            Action::Toggle(i) => if let Some(path) = path(state, i) { self.dispatch(Command::ToggleDir(path.to_string())) },
            // a file or a closed folder: its enclosing folder closes and takes the selection
            Action::Parent(i) => {
                self.tree_at = i;
                if let Some(path) = path(state, i) { self.dispatch(Command::ToggleDir(path.to_string())); }
            }
            Action::Open(_) => self.tree_open(row, virtual_row),
            // Right opens a file here too (the desktop's explorer leaves it be).
            Action::Nothing if key == Key::Right && row.as_ref().is_some_and(|row| row.dir.is_none()) => self.tree_open(row, virtual_row),
            Action::Nothing => {}
        }
    }
    /// Selects the rows from the highlighted one (or where the last range began) to row `to`, which takes the highlight.
    fn tree_extend(&mut self, to: usize) {
        let path = |i: usize| self.session.state().tree_rows().nth(i).map(|r| r.path.clone());
        let (selected, Some(end)) = (path(self.tree_at), path(to)) else { return };
        self.dispatch(Command::MarkTreeRange { selected, to: end });
        self.tree_at = to;
    }
    fn tree_open(&mut self, row: Option<code_core::project::TreeRow>, virtual_row: bool) {
        let Some(row) = row else { return };
        // Opening an ordinary file leaves the keys in the explorer, as IntelliJ's Project view does (Esc gives them to
        // the text), unless the window is too narrow to show the explorer beside the text. An archive member gives
        // them to its text; browse/retry/up rows keep them.
        let beside = self.layout.tree.width > 0 && self.layout.reading.width > 0;
        if !virtual_row && !beside || self.session.state().archive_tree().is_member(&row.path) { self.focus = Focus::Text; }
        self.dispatch(Command::ActivateTree { path: row.path, retain: false });
    }
    /// What Tab does in the results panel: the outline's other view, or the hierarchy's other direction.
    fn results_tab_command(&self) -> Option<CommandId> {
        use code_core::search::ResultsKind;
        use code_core::semantics::hierarchy::Direction;
        let r = self.session.state().results()?;
        let id = match r.results_kind() {
            ResultsKind::Outline => CommandId::FileSymbols,
            ResultsKind::FileSymbols => CommandId::Outline,
            ResultsKind::Hierarchy => match r.hierarchy_direction().map(Direction::other) {
                Some(Direction::Callers) => CommandId::CallHierarchyCallers,
                Some(Direction::Supertypes) => CommandId::TypeHierarchySupertypes,
                Some(Direction::Subtypes) => CommandId::TypeHierarchySubtypes,
                Some(Direction::Callees) | None => CommandId::CallHierarchyCallees,
            },
            _ => return None,
        };
        self.session.disabled(id).is_none().then_some(id)
    }
    /// Right unfolds (or steps into a call's level), Left folds (or steps out to the group or caller holding the
    /// row), as in the desktop; neither ever does the other.
    fn result_fold(&mut self, unfold: bool) {
        use code_core::search::Fold;
        let Some(r) = self.session.state().results() else { return };
        let Some(row) = r.rows().get(self.results_at).cloned() else { return };
        match row {
            Row::Dir { dir, open, .. } if open != unfold => self.dispatch(Command::ToggleResultGroup(Group::Dir(dir))),
            Row::File { path, open, .. } if open != unfold => self.dispatch(Command::ToggleResultGroup(Group::File(path))),
            // A folded folder or file: Left steps out to the folder holding it.
            Row::Dir { .. } | Row::File { .. } if !unfold => {
                let depth = r.row_depth(self.results_at);
                if let Some(parent) = (0..self.results_at).rev().find(|&p| r.row_depth(p) < depth) { self.results_at = parent; }
            }
            Row::Hit(i) => match r.call(i) {
                Some(call) if unfold && matches!(call.fold, Fold::Closed | Fold::Failed(_)) => self.dispatch(Command::ToggleCall(i)),
                Some(call) if unfold && call.fold == Fold::Open => self.results_at = (self.results_at + 1).min(r.rows().len().saturating_sub(1)),
                Some(call) if !unfold && call.fold == Fold::Open => self.dispatch(Command::ToggleCall(i)),
                Some(call) => if !unfold && let Some(parent) = (0..i).rev().find(|&p| r.call(p).is_some_and(|c| c.depth < call.depth)) {
                    self.results_at = r.row_of_hit(parent).unwrap_or(self.results_at);
                },
                // A match folds the file holding it, then each folder out, and the highlight moves to that row.
                None if !unfold && r.grouped() => if let Some(group) = r.groups_of(i).into_iter().rev().find(|g| !r.is_folded(g)) {
                    self.dispatch(Command::ToggleResultGroup(group.clone()));
                    if let Some(r) = self.session.state().results() {
                        let folded = match group { Group::Dir(dir) => r.rows().iter().position(|x| matches!(x, Row::Dir { dir: d, .. } if *d == dir)), Group::File(path) => r.rows().iter().position(|x| matches!(x, Row::File { path: p, .. } if *p == path)) };
                        self.results_at = folded.unwrap_or(self.results_at);
                    }
                },
                None => {}
            },
            _ => {}
        }
    }
    fn result_activate(&mut self, open: bool) {
        let Some(row) = self
            .session
            .state()
            .results()
            .and_then(|r| r.rows().get(self.results_at))
            .cloned()
        else {
            return;
        };
        match row {
            Row::Dir { dir, .. } => self.dispatch(Command::ToggleResultGroup(Group::Dir(dir))),
            Row::File { path, .. } => self.dispatch(Command::ToggleResultGroup(Group::File(path))),
            Row::Hit(index) if self.session.state().debug_hit_acts(index) => self.dispatch(Command::OpenResult(index)),
            Row::Hit(index) if open => {
                self.dispatch(Command::OpenResult(index));
                self.focus = Focus::Text;
            }
            Row::Hit(index) => {
                let hierarchy = self.session.state().results().is_some_and(|r| {
                    r.results_kind() == code_core::search::ResultsKind::Hierarchy
                });
                self.dispatch(if hierarchy {
                    Command::ToggleCall(index)
                } else {
                    Command::SelectResult(index)
                });
            }
        }
    }
    /// The line whose breakpoint a click at (`x`, `y`) adds or removes: on its number or the breakpoints' column.
    fn breakpoint_target(&self, x: u16, y: u16) -> Option<(u8, usize)> {
        self.layout.panes.iter().filter(|p| !p.preview).find_map(|pane| {
            let over = pane.debug_x == Some(x) || pane.debug_numbers.as_ref().is_some_and(|r| r.contains(&x));
            over.then(|| pane.debug_rows.iter().find(|(row, _)| *row == y).map(|&(_, line)| (pane.pane, line))).flatten()
        })
    }

    fn hover_at(&mut self, x: u16, y: u16) {
        let target = if self.session.state().hover_asks() && self.modal.is_none() {
            self.layout
                .panes
                .iter()
                .filter(|p| !p.preview)
                .find_map(|pane| {
                    let at = ratatui::layout::Position::new(x, y);
                    if !pane.text.contains(at) || self.over_walk(at) {
                        return None;
                    }
                    let hit = pane
                        .hits
                        .iter()
                        .find(|h| h.y == y && h.x <= x && x < h.x.saturating_add(h.width.max(1)))?;
                    let view = pane.source_view(self)?;
                    let tab = view.tab();
                    let snapshot = view.snapshot();
                    if hit.line >= snapshot.line_count() || view.linkable(hit.line, hit.byte).is_none() {
                        return None;
                    }
                    Some((
                        tab.id(),
                        snapshot.key().version,
                        snapshot.line_range(hit.line)?.start + hit.byte,
                        tab.top_line(),
                    ))
                })
        } else {
            None
        };
        self.hover = target.map(|(tab, version, offset, top)| {
            let due = self
                .hover
                .filter(|h| {
                    h.tab == tab && h.version == version && h.offset == offset && h.top == top
                })
                .map_or_else(|| Instant::now() + Duration::from_millis(600), |h| h.due);
            Hover {
                tab,
                version,
                offset,
                top,
                due,
            }
        });
    }
    #[cfg(not(feature = "ai"))]
    fn over_walk(&self, _: ratatui::layout::Position) -> bool { false }
    #[cfg(not(feature = "ai"))]
    fn walk_escape(&mut self) -> bool { false }

    /// Whether a cell is on the split panes' boundary: the first pane's last column (the next one is the second
    /// pane's gutter), or the lower pane's tab bar; tabs and pane buttons keep their clicks.
    fn on_split_boundary(&self, x: u16, y: u16) -> bool {
        let Some(second) = self.layout.panes.iter().find(|g| g.pane == 1) else { return false };
        let r = self.layout.reading;
        let (b, at) = (second.tab_bar, ratatui::layout::Position::new(x, y));
        let free = self.layout.panes.iter().all(|g| !g.tabs.iter().any(|(_, t)| t.contains(at)) && !g.controls.iter().any(|(_, c)| c.contains(at)));
        free && match self.session.state().split() {
            Some(code_core::session::Split::Columns) => x + 1 == b.x && y >= r.y && y < r.bottom(),
            Some(code_core::session::Split::Rows) => y == b.y && x >= b.x && x < b.right(),
            None => false,
        }
    }

    fn mouse(&mut self, event: MouseEvent) {
        let tree_click = matches!(event.kind, MouseEventKind::Down(_)).then(|| self.tree_click.take()).flatten();
        let (x, y) = (event.column, event.row);
        let point = ratatui::layout::Position::new(x, y);
        let state = self.session.state();
        self.pointer_text = self.modal.is_none() && !self.over_walk(point) && self.layout.panes.iter().any(|g| g.text.contains(point)
            && state.shown(g.pane).is_some_and(|tab| state.csv(tab.id()).is_none()));
        if self.modal.is_some() || matches!(event.kind, MouseEventKind::Down(_)) { self.annotation_drag = None; }
        if let Some((pane, tab, key)) = self.annotation_drag {
            let current = self.session.state().shown(pane).is_some_and(|t| t.id() == tab && t.annotation_cols() != 0)
                && self.session.state().view(tab).is_some_and(|v| v.snapshot().key() == key);
            if !current { self.annotation_drag = None; return; }
            if event.kind == MouseEventKind::Drag(MouseButton::Left) {
                if let Some(g) = self.layout.panes.iter().find(|g| g.pane == pane) {
                    let max = (usize::from(g.ann.saturating_sub(1)) + usize::from(g.text.width.saturating_sub(8))).max(12);
                    let width = usize::from(x.saturating_sub(g.gutter_x).saturating_sub(1)).clamp(12, max);
                    self.dispatch(Command::ResizeAnnotations { width, commit: false });
                }
                return;
            }
            if event.kind == MouseEventKind::Up(MouseButton::Left) {
                self.annotation_drag = None;
                self.dispatch(Command::ResizeAnnotations { width: self.session.state().layout().annotation_cols(), commit: true });
                return;
            }
        }
        // The explorer's right edge drags its width.
        if let Some(width) = self.explorer_drag {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.explorer_drag = Some(x.saturating_sub(self.layout.tree.x).saturating_add(1));
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    self.explorer_drag = None;
                    if u32::from(width) != self.divider_from {
                        self.dispatch(Command::SetLayout(code_core::session::Layout { explorer_columns: Some(u32::from(width)), ..self.session.state().layout() }));
                    }
                    return;
                }
                _ => self.explorer_drag = None,
            }
        }
        // A dialog opened mid-drag ends it, keeping the size from before.
        if self.modal.is_some() { self.explorer_drag = None; self.split_drag = None; self.results_drag = None; self.results_list_drag = None; self.terminal_resize = None; self.agent_drag = None; self.scrollbar_drag = None; }
        // The results heading drags the panel's share of the height.
        if self.results_drag.is_some() {
            let main = self.layout.reading.union(self.layout.results);
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.results_drag = Some((u32::from(main.bottom().saturating_sub(y)) * 1000 / u32::from(main.height.max(1))).clamp(50, 950));
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    let share = self.results_drag.take();
                    if share != Some(self.divider_from) {
                        self.dispatch(Command::SetLayout(code_core::session::Layout { results_permille: share, ..self.session.state().layout() }));
                    }
                    return;
                }
                _ => self.results_drag = None,
            }
        }
        // The terminal's heading drags its share of the height.
        if self.terminal_resize.is_some() {
            let room = self.bottom_panel().map(|t| t.room).unwrap_or_default();
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) if !room.is_empty() => {
                    self.terminal_resize = Some((u32::from(room.bottom().saturating_sub(y)) * 1000 / u32::from(room.height.max(1))).clamp(50, 950));
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    let share = self.terminal_resize.take();
                    if share != Some(self.divider_from) && !room.is_empty() {
                        self.dispatch(Command::SetLayout(code_core::session::Layout { terminal_permille: share, ..self.session.state().layout() }));
                    }
                    return;
                }
                _ => self.terminal_resize = None,
            }
        }
        // The line beside the agents' panel drags its width, for as long as the panel stands at a side.
        if self.agent_drag.is_some() {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) if let Some((side, _)) = self.session.state().agent_dock() => {
                    let area = self.layout.agents.area;
                    self.agent_drag = Some(if side == code_core::terminal::Side::Left { x.saturating_sub(area.x) } else { area.right().saturating_sub(x + 1) });
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    let width = self.agent_drag.take().map_or(0, u32::from);
                    if width != self.divider_from && self.session.state().agent_dock().is_some() {
                        let agent_permille = self.session.state().agent_share(width as usize);
                        self.dispatch(Command::SetLayout(code_core::session::Layout { agent_permille, ..self.session.state().layout() }));
                    }
                    return;
                }
                _ => self.agent_drag = None,
            }
        }
        // The boundary between split panes drags the first pane's share.
        if self.split_drag.is_some() {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let r = self.layout.reading;
                    let (at, len) = if self.session.state().split() == Some(code_core::session::Split::Rows) { (y.saturating_sub(r.y), r.height) } else { (x.saturating_add(1).saturating_sub(r.x), r.width) };
                    self.split_drag = Some((u32::from(at) * 1000 / u32::from(len.max(1))).clamp(100, 900));
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    let share = self.split_drag.take();
                    if share != Some(self.divider_from) {
                        self.dispatch(Command::SetLayout(code_core::session::Layout { split_permille: share, ..self.session.state().layout() }));
                    }
                    return;
                }
                _ => self.split_drag = None,
            }
        }
        // The line between the results list and its preview drags the list's share of the width.
        if self.results_list_drag.is_some() {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let (left, width) = self.results_list_room;
                    self.results_list_drag = Some((u32::from(x.saturating_sub(left)) * 1000 / u32::from(width.max(1))).clamp(150, 850));
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    let share = self.results_list_drag.take();
                    if share != Some(self.divider_from) {
                        self.dispatch(Command::SetLayout(code_core::session::Layout { results_list_permille: share, ..self.session.state().layout() }));
                    }
                    return;
                }
                _ => self.results_list_drag = None,
            }
        }
        // A held scrollbar thumb follows the pointer, until its pane shows another tab or file.
        if let Some(held) = self.scrollbar_drag
            && matches!(event.kind, MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left))
        {
            let current = self.shown_buffer(held.pane) == Some(held.shown);
            let up = event.kind == MouseEventKind::Up(MouseButton::Left);
            self.scrollbar_drag = (current && !up).then_some(ScrollbarDrag { moved: held.moved || y != held.row, ..held });
            if current { self.scrollbar_moved(held, y, up); }
            return;
        }
        self.scrollbar_drag = None;
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && !self.layout.tree.is_empty()
            && x + 1 == self.layout.tree.right() && y >= self.layout.tree.y && y < self.layout.tree.bottom()
        {
            self.explorer_drag = Some(self.layout.tree.width);
            self.divider_from = u32::from(self.layout.tree.width);
            self.drag = None;
            return;
        }
        // The results panel's heading (above the Debug window's tabs too) drags its height.
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && y == self.layout.results_panel.y && self.layout.results_panel.height > 0
            && x >= self.layout.reading.x && x < self.layout.reading.right() && !self.layout.controls.iter().any(|(_, c)| c.contains(point))
        {
            let main = self.layout.reading.union(self.layout.results);
            let now = u32::from(self.layout.results.height) * 1000 / u32::from(main.height.max(1));
            self.results_drag = Some(self.session.state().layout().results_permille.unwrap_or(now));
            self.divider_from = self.results_drag.unwrap_or(now);
            self.focus = Focus::Results;
            self.drag = None;
            return;
        }
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && Some(x) == self.layout.results_divider
            && y >= self.layout.results.y && y < self.layout.results.bottom()
        {
            let r = self.layout.results_panel;
            let now = u32::from(self.layout.results.width) * 1000 / u32::from(r.width.max(1));
            self.results_list_room = (r.x, r.width);
            self.results_list_drag = Some(self.session.state().layout().results_list_permille.unwrap_or(now));
            self.divider_from = self.results_list_drag.unwrap_or(now);
            self.drag = None;
            return;
        }
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && self.on_split_boundary(x, y) {
            self.split_drag = Some(self.session.state().layout().split_permille.unwrap_or(500));
            self.divider_from = self.split_drag.unwrap_or(500);
            self.drag = None;
            return;
        }
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && self.layout.agent_edge.contains(point) {
            self.agent_drag = Some(self.layout.agents.area.width);
            self.divider_from = u32::from(self.layout.agents.area.width);
            self.drag = None;
            return;
        }
        // The free space of a terminal panel's heading (not a tab or a button) drags the height of both.
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && self.session.state().terminal().any_shown()
            && let Some(terminal) = [&self.layout.terminal, &self.layout.agents].into_iter().find(|t| t.area.contains(point))
            && y == terminal.area.y && terminal.room.height >= 6
            && !terminal.tabs.iter().any(|(_, r)| r.contains(point)) && !self.layout.controls.iter().any(|(_, r)| r.contains(point))
        {
            let share = self.terminal_share();
            self.terminal_resize = Some(share);
            self.divider_from = share;
            self.drag = None;
            return;
        }
        // A selection dragged in a program's text stays its own over a run's tests.
        let tests = self.modal.is_none() && self.terminal_drag.is_none() && self.layout.test_panel.area.contains(point);
        if tests && self.test_panel_mouse(event) { return; }
        if self.modal.is_none() && !tests && self.terminal_mouse(event) { return; }
        if event.kind == MouseEventKind::Moved {
            if matches!(
                self.modal.as_ref().map(|m| &m.kind),
                Some(Prompt::Context { .. } | Prompt::Menu(_))
            ) {
                if self.layout.modal_rows.contains(point)
                    && let Some(&at) = self
                        .layout
                        .modal_items
                        .get(usize::from(y - self.layout.modal_rows.y))
                    && at < self.choices().len()
                    && let Some(modal) = &mut self.modal
                {
                    modal.at = at;
                }
                return;
            }
            // The find box's mark under the pointer: the footer shows its tooltip.
            let find_hover = self.modal.as_ref().filter(|m| m.kind == Prompt::Find)
                .and_then(|_| self.layout.find_marks.iter().find(|(_, r)| r.contains(point)).map(|(id, _)| *id));
            self.find_hover = find_hover;
            self.breakpoint_hover = if self.modal.is_none() { self.breakpoint_target(x, y) } else { None };
            self.tool_hover = if self.modal.is_none() {
                self.layout.controls.iter().find(|(id, r)| r.contains(point) && (*id == CommandId::ChooseDebugSession || code_core::session::DebugTool::of(*id).is_some())).map(|(id, _)| *id)
                    .or_else(|| self.layout.stripe.iter().find(|(_, r)| r.contains(point)).map(|(id, _)| *id))
            } else { None };
            self.hover_at(x, y);
            return;
        }
        self.hover = None;
        if self.modal.is_some() {
            if let Some(Modal { kind: Prompt::Details { kind: Details::Terminal(ticket), .. }, .. }) = self.modal.as_ref()
                && event.kind == MouseEventKind::Down(MouseButton::Left)
                && let Some(index) = self.layout.details_choices.iter().position(|r| r.contains(point)) {
                let ticket = *ticket;
                self.modal = None;
                self.terminal_command(code_core::terminal::Command::Confirm { ticket, accept: index == 0 });
                return;
            }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) && (self.run_dialog_click(point.x, point.y) || self.tools_click(point.x, point.y)) { return; }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) && self.evaluate_click(point.x, point.y, false) { return; }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Right)) && self.evaluate_right_click(point.x, point.y) { return; }
            if matches!(event.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) && (self.run_dialog_wheel(event.kind == MouseEventKind::ScrollDown) || self.tools_wheel(point.x, point.y, event.kind == MouseEventKind::ScrollDown)) { return; }
            // The wheel in the Evaluate window scrolls its answer; drawing keeps it in range.
            if matches!(event.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) && matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { .. })) {
                self.evaluate_top.0 = if event.kind == MouseEventKind::ScrollDown { self.evaluate_top.0.saturating_add(3) } else { self.evaluate_top.0.saturating_sub(3) };
                return;
            }
            if self.form_text().is_some() && matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) {
                if let Some(buttons) = self.layout.form_buttons {
                    if buttons[1].contains(point) || !self.layout.modal.contains(point) { self.close_modal(); }
                    else if buttons[0].contains(point) { self.accept(); }
                    else if self.layout.form_checkbox.contains(point) && let Some(Modal { kind: Prompt::NewBranch { checkout, .. }, .. }) = &mut self.modal { *checkout = !*checkout; }
                }
                return;
            }
            // The find box: a mark runs its command and a field takes the keys. The chevron shows or hides the replace
            // row; a click outside leaves the prompt and keeps the find (as the GUI's box gives the text the keys), then
            // lands where it was made: in the text it places the caret, and F3 / Shift+F3 still step the matches.
            if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Find)
                && matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            {
                if let Some(&(id, _)) = self.layout.find_marks.iter().find(|(_, r)| r.contains(point)) {
                    if id == CommandId::ToggleReplace {
                        let open = !self.session.replace_open();
                        self.dispatch(Command::SetReplaceOpen(open));
                        if let Some(m) = self.modal.as_mut() { m.secondary_focus = open; }
                    } else {
                        self.find_command(id);
                    }
                } else if let Some(i) = self.layout.find_fields.iter().position(|r| r.contains(point))
                    && let Some(m) = &mut self.modal
                {
                    if m.secondary_focus != (i == 1) { m.caret = None; m.selected = false; }
                    m.secondary_focus = i == 1;
                } else if !self.layout.modal.contains(point) {
                    self.close_modal();
                    return self.mouse(event);
                }
                return;
            }
            // Project search: a toggle flips its option and a field takes the keys; a click outside closes it.
            if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Search)
                && matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            {
                if let Some(&(id, _)) = self
                    .layout
                    .search_toggles
                    .iter()
                    .find(|(_, r)| r.contains(point))
                {
                    self.run(id);
                } else if let Some(i) = self
                    .layout
                    .search_fields
                    .iter()
                    .position(|r| r.contains(point))
                    && let Some(modal) = &mut self.modal
                {
                    if modal.secondary_focus != (i == 1) { modal.caret = None; }
                    modal.secondary_focus = i == 1;
                    modal.selected = false;
                } else if !self.layout.modal.contains(point) {
                    self.close_modal();
                }
                return;
            }
            if self
                .modal
                .as_ref()
                .is_some_and(|m| m.kind == Prompt::Navigation)
                && matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            {
                if let Some((scope, _)) = self
                    .layout
                    .navigation_scopes
                    .iter()
                    .find(|(_, r)| r.contains(point))
                {
                    self.navigation_scope(*scope);
                    return;
                }
                if let Some((at, _)) = self.layout.navigation_stops.iter().find(|(_, r)| r.contains(point)).copied() {
                    if let Some(modal) = &mut self.modal { modal.at = at; }
                    self.navigation_stop(at);
                    return;
                }
                if self.layout.modal_rows.contains(point) {
                    if let (Some(revision), Some(&index)) = (
                        self.layout.navigation_revision,
                        self.layout
                            .modal_items
                            .get(usize::from(y - self.layout.modal_rows.y)),
                    ) {
                        self.accept_navigation(revision, index);
                    }
                    return;
                }
            }
            if matches!(event.kind,MouseEventKind::Down(MouseButton::Left)) && self.modal.as_ref().is_some_and(|m|matches!(m.kind,Prompt::Details {kind:Details::External,..})) {
                if let Some(i)=self.layout.details_choices.iter().position(|b|b.contains(point)) && let Some(choice)=code_core::external::Choice::ALL.get(i) { self.choose_external(*choice); }
                return;
            }
            if matches!(event.kind,MouseEventKind::Down(MouseButton::Left)) && self.modal.as_ref().is_some_and(|m|matches!(m.kind,Prompt::Details {kind:Details::Reconcile,..})) {
                if let Some(i)=self.layout.details_choices.iter().position(|b|b.contains(point)) && let Some(choice)=code_core::reconcile::Choice::ALL.get(i) { self.choose_reconcile(*choice); }
                return;
            }
            if matches!(event.kind,MouseEventKind::Down(MouseButton::Left)) && self.modal.as_ref().is_some_and(|m|matches!(m.kind,Prompt::Details {kind:Details::OpenProject,..})) {
                if let Some(i)=self.layout.details_choices.iter().position(|b|b.contains(point)) && let Some(choice)=code_core::projects::OpenChoice::ALL.get(i) { self.choose_open_project(*choice); }
                return;
            }
            if matches!(event.kind,MouseEventKind::Down(MouseButton::Left)) && self.modal.as_ref().is_some_and(|m|matches!(m.kind,Prompt::Details {kind:Details::Replace,..})) {
                if let Some(i)=self.layout.details_choices.iter().position(|b|b.contains(point)) && let Some(choice)=code_core::save::ReplaceChoice::ALL.get(i) { self.choose_replace(*choice); }
                return;
            }
            if matches!(event.kind,MouseEventKind::Down(MouseButton::Left)) && self.modal.as_ref().is_some_and(|m|matches!(m.kind,Prompt::Details {kind:Details::Close,..})) {
                if let Some(i)=self.layout.details_choices.iter().position(|b|b.contains(point)) && let Some(choice)=[code_core::close::Choice::Save,code_core::close::Choice::Discard,code_core::close::Choice::Cancel].get(i) { self.choose_close(*choice); }
                return;
            }
            if matches!(event.kind,MouseEventKind::Down(MouseButton::Left)) && self.modal.as_ref().is_some_and(|m|matches!(m.kind,Prompt::Details {kind:Details::Recovered,..})) {
                if let Some(i)=self.layout.details_choices.iter().position(|b|b.contains(point)) && let Some(choice)=code_core::recovery::Choice::ALL.get(i) { self.choose_recovery(*choice); }
                return;
            }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(Modal { kind: Prompt::Details { kind: Details::Trust, .. }, .. }) = &self.modal
            {
                if let Some(i) = self.layout.details_choices.iter().position(|b| b.contains(point))
                    && let Some(&(_, c)) = self.session.trust_choices().get(i)
                {
                    self.modal = None;
                    self.dispatch(Command::TrustChoice(c));
                }
                return;
            }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(Modal { kind: Prompt::Details { kind: Details::Checkout, .. }, .. }) = &self.modal
            {
                if let Some(i) = self.layout.details_choices.iter().position(|b| b.contains(point))
                    && let Some(&(_, c)) = self.session.checkout_choices().get(i)
                {
                    self.dispatch(Command::CheckoutChoice(c));
                }
                return;
            }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(Modal { kind: Prompt::Details { body, kind, .. }, .. }) = &self.modal
            {
                if *kind == Details::Workspace {
                    if let Some(i) = self.layout.details_choices.iter().position(|r|r.contains(point)) {
                        if i < 2 && let Some(m) = &mut self.modal { m.top = 0; }
                        self.dispatch(match i { 0 => Command::MoveWorkspaceFile(-1), 1 => Command::MoveWorkspaceFile(1), 2 => Command::ToggleCurrentWorkspaceFile, 3 => Command::ApplyWorkspaceEdit, _ => Command::CancelWorkspaceEdit });
                    }
                    return;
                }
                if *kind == Details::Install {
                    if let Some(i) = self.layout.details_choices.iter().position(|rect| rect.contains(point)) {
                        if let Some(id) = self.session.server_install_actions().get(i).copied() { return self.run(id); }
                        return self.close_modal();
                    }
                    return;
                }
                if *kind == Details::Change {
                    if self.layout.details_diff.contains(point) { return self.run(CommandId::ShowChangeDiff); }
                    if self.layout.details_copy.contains(point) { return self.run(CommandId::RevertChange); }
                }
                if *kind == Details::Sql && self.layout.details_diff.contains(point) {
                    return self.open_menu(Some(CommandGroup::Sql), 1);
                }
                if *kind == Details::Commit {
                    if self.layout.details_diff.contains(point) {
                        return self.run(CommandId::ShowCommitDiff);
                    }
                    if self.layout.details_copy.contains(point) {
                        return self.run(CommandId::CopyRevision);
                    }
                }
                if self.layout.details_copy.contains(point) {
                    self.dispatch(Command::CopyText(body.clone()));
                    self.copied = true;
                    return;
                }
                if self.layout.details_close.contains(point) {
                    self.close_modal();
                    return;
                }
            }
            // A Git Branches row: a right click shows its actions.
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Right))
                && self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Branches)
                && self.layout.modal_rows.contains(point)
            {
                let screen_row = y.saturating_sub(self.layout.modal_rows.y) as usize;
                if let Some(&row) = self.layout.modal_items.get(screen_row) {
                    self.open_branch_menu(row);
                }
                return;
            }
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                && self.layout.modal_rows.contains(point)
            {
                let screen_row = y.saturating_sub(self.layout.modal_rows.y) as usize;
                let Some(&row) = self.layout.modal_items.get(screen_row) else {
                    return;
                };
                if row < self.choices().len() {
                    self.modal.as_mut().unwrap().at = row;
                    self.accept();
                }
            } else if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                && !self.layout.modal.contains(point)
            {
                self.close_modal();
            } else if matches!(
                event.kind,
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
            ) {
                let visible = self.modal_visible_rows();
                let count = self.layout.modal_content_rows;
                if let Some(modal) = &mut self.modal {
                    modal.reveal_selection = false;
                    modal.top = if event.kind == MouseEventKind::ScrollDown {
                        modal.top.saturating_add(1)
                    } else {
                        modal.top.saturating_sub(1)
                    }
                    .min(count.saturating_sub(visible));
                }
            }
            return;
        }
        #[cfg(feature = "ai")]
        if self.walk_mouse(event) { return; }
        if matches!(event.kind, MouseEventKind::Down(_)) && self.session.state().terminal().focused() {
            self.terminal_command(code_core::terminal::Command::Focus(false));
        }
        if self.csv_mouse(event) { return; }
        // A click on a quick fix applies it.
        if event.kind == MouseEventKind::Down(MouseButton::Left) && self.layout.code_actions.contains(point) && self.session.state().code_actions().is_some() {
            self.dispatch(Command::SelectCodeAction(self.layout.code_actions_first + usize::from(y - self.layout.code_actions.y)));
            self.dispatch(Command::ApplyCodeAction);
            return;
        }
        #[cfg(feature = "ai")]
        if self.canvas_mouse(event) { return; }
        // The wheel over the variables (the console, the breakpoints) scrolls them; drawing keeps it in range.
        if matches!(event.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) && self.debug_shown() && self.layout.debug_pane.area.contains(point) {
            self.debug_pane_top = if event.kind == MouseEventKind::ScrollDown { self.debug_pane_top.saturating_add(3) } else { self.debug_pane_top.saturating_sub(3) };
            return;
        }
        if self.layout.activity.contains(point) && self.session.state().activity_log_shown() {
            let maximum = self.session.state().activity_log_rows(self.layout.activity.width.saturating_sub(2) as usize).len().saturating_sub(self.layout.activity.height.saturating_sub(1) as usize);
            match event.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    self.log_focus = true;
                    self.terminal_command(code_core::terminal::Command::Focus(false));
                    if let Some((id, _)) = self.layout.controls.iter().find(|(_, rect)| rect.contains(point)) { self.run(*id); }
                }
                MouseEventKind::ScrollUp => self.log_scroll = self.log_scroll.saturating_add(3).min(maximum),
                MouseEventKind::ScrollDown => self.log_scroll = self.log_scroll.saturating_sub(3),
                _ => {}
            }
            return;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left) {
            self.log_focus = false;
            if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
        }
        if self.session.state().completion().is_some() && self.layout.completion_doc.contains(point) {
            let maximum=self.layout.completion_doc_rows.saturating_sub(self.layout.completion_doc.height as usize);
            match event.kind {
                MouseEventKind::ScrollDown => self.layout.completion_doc_top=self.layout.completion_doc_top.saturating_add(3).min(maximum),
                MouseEventKind::ScrollUp => self.layout.completion_doc_top=self.layout.completion_doc_top.saturating_sub(3).min(maximum),
                _ => {}
            }
            return;
        }
        // A click on a suggestion accepts it.
        if event.kind == MouseEventKind::Down(MouseButton::Left) && self.layout.completion.contains(point) && self.session.state().completion().is_some() {
            self.dispatch(Command::SelectCompletion(self.layout.completion_first + usize::from(y - self.layout.completion.y)));
            self.dispatch(Command::AcceptCompletion);
            return;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(g) = self.layout.panes.iter().find(|g| g.ann > 0 && y >= g.text.y && y < g.text.bottom() && x.abs_diff(g.gutter_x + g.ann) <= 1)
            && let Some(view) = g.source_view(self)
        {
            self.annotation_drag = Some((g.pane, view.tab().id(), view.snapshot().key()));
            self.drag = None;
            return;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left) && self.layout.app_menu.contains(point) {
            self.open_menu(None, 0);
            return;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left) && self.layout.help.contains(point) {
            self.prompt(Prompt::Help);
            return;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && self.layout.command_menus.iter().any(|rect| rect.contains(point))
        {
            self.open_navigation(Scope::Actions);
            return;
        }
        if matches!(event.kind, MouseEventKind::Down(MouseButton::Right)) {
            self.context_menu(x, y);
            return;
        }
        if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            && let Some((id, _)) = self
                .layout
                .controls
                .iter()
                .find(|(_, rect)| rect.contains(point))
                .copied()
        {
            if let Some(pane) = self.layout.panes.iter().find(|p| p.controls.iter().any(|(_, r)| r.contains(point))).map(|p| p.pane) {
                self.focus = Focus::Text;
                self.dispatch(Command::FocusPane(pane));
            }
            // The run widget's Rerun and Stop are its own program's.
            // The debug toolbar's are the shown program's.
            let on = if self.layout.run_widget.contains(point) { Some(On::Chosen) } else { (self.debug_shown() && code_core::session::DebugTool::of(id).is_some()).then_some(On::Session) };
            match on.and_then(|on| id.on(on)) {
                Some(command) => self.dispatch(command),
                None => self.run(id),
            }
            return;
        }
        // A code block's Copy in a preview: the press chooses that block, then the shared command copies it.
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((pane, version, rendered)) = self.layout.panes.iter().find_map(|g| g.copies.iter().find(|(r, ..)| r.contains(point)).map(|(_, v, at)| (g.pane, *v, *at)))
        {
            self.focus = Focus::Text;
            self.dispatch(Command::FocusPane(pane));
            if let Some(tab) = self.session.state().shown(pane).map(|t| t.id()) {
                self.dispatch(Command::PointPreview(code_core::session::PreviewPoint { tab, version, rendered }));
                self.dispatch(Command::CopyCodeBlock);
            }
            return;
        }
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(pane) = self.layout.panes.iter().find(|g| g.strip.contains(point)).map(|g| g.pane)
        {
            self.drag = None;
            self.scrollbar_press(pane, y);
            return;
        }
        if matches!(event.kind, MouseEventKind::Up(MouseButton::Left)) {
            self.drag = None;
            return;
        }
        if matches!(
            event.kind,
            MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left)
        ) {
            let drag = matches!(event.kind, MouseEventKind::Drag(_));
            // A drag selection past its text's top or bottom scrolls it: the selection goes to the edge row first,
            // then the text moves, so each further drag event takes in the rows that came into view.
            let (x, y, edge) = match self.drag.and_then(|(pane, ..)| self.layout.panes.iter().find(|g| g.pane == pane)).map(|g| g.text).filter(|text| drag && text.height > 0 && text.width > 0) {
                Some(text) if y < text.y => (x.clamp(text.x, text.right() - 1), text.y, Some(-2)),
                Some(text) if y >= text.bottom() => (x.clamp(text.x, text.right() - 1), text.bottom() - 1, Some(2)),
                _ => (x, y, None),
            };
            let point = ratatui::layout::Position::new(x, y);
            if !drag && self.layout.tree.contains(point) {
                let row = self.tree_top + y.saturating_sub(self.layout.tree.y) as usize;
                if row < self.session.state().tree_rows().count()
                {
                    let path = self.session.state().tree_rows().nth(row).map(|r| r.path.clone());
                    self.focus = Focus::Tree;
                    // Shift+click (where the terminal passes it on) selects the rows up to it, Ctrl+click this one with
                    // the others; a plain click ends the selection.
                    if event.modifiers.contains(KeyModifiers::SHIFT) { return self.tree_extend(row); }
                    if event.modifiers.contains(KeyModifiers::CONTROL) && let Some(path) = path {
                        let selected = self.session.state().tree_rows().nth(self.tree_at).map(|r| r.path.clone());
                        self.dispatch(Command::MarkTreeRow { path, selected });
                        self.tree_at = row;
                        return;
                    }
                    self.dispatch(Command::ClearTreeMarks);
                    self.tree_at = row;
                    self.remember_explorer();
                    let Some(entry) = self.session.state().tree_rows().nth(row) else { return };
                    let arrow = self.layout.tree.x + 1 + (entry.depth.min(20) * 2) as u16;
                    let path = if self.session.state().archive_tree().is_virtual(&entry.path) { Some(PathBuf::from(entry.path.as_ref())) }
                        else { self.session.state().project().map(|p| p.root().join(&*entry.path)) };
                    let now = Instant::now();
                    let double = tree_click.is_some_and(|(when, prior)| path.as_ref() == Some(&prior) && now.duration_since(when) < Duration::from_millis(400));
                    if entry.dir.is_none() || x == arrow || double {
                        self.tree_key(lenz_content::tree::Key::Enter, false);
                        // As in the desktop, a clicked file opens and the explorer keeps the keys (Enter moves them).
                        self.focus = Focus::Tree;
                    } else if let Some(path) = path { self.tree_click = Some((now, path)); }
                }
                return;
            }
            if !drag && self.debug_pane_click(x, y, false) { return; }
            if !drag && self.layout.results.contains(point) {
                let row = self.results_top + y.saturating_sub(self.layout.results.y) as usize;
                if self
                    .session
                    .state()
                    .results()
                    .is_some_and(|r| row < r.rows().len())
                {
                    self.focus = Focus::Results;
                    self.results_at = row;
                    self.result_activate(false);
                }
                return;
            }
            for pane in &self.layout.panes {
                if !drag && let Some((tab, _)) = pane.tabs.iter().find(|(_, r)| r.contains(point)) {
                    let id = *tab;
                    self.dispatch(Command::FocusPane(pane.pane));
                    self.dispatch(Command::ActivateTab(id));
                    self.focus = Focus::Text;
                    return;
                }
                if !drag
                    && let Some((crumb, _)) = pane.crumbs.iter().find(|(_, r)| r.contains(point))
                {
                    let (pane, crumb) = (pane.pane, *crumb);
                    self.dispatch(Command::FocusPane(pane));
                    self.crumb_at = crumb;
                    self.prompt(Prompt::Siblings { pane, crumb });
                    return;
                }
                // A start screen row: its command, or its recent folder opened.
                if !drag && let Some(&(i, _)) = pane.start.iter().find(|(_, r)| r.contains(point)) {
                    return self.run_start_item(i);
                }
                if pane.source_view(self).is_none() {
                    continue;
                }
                // A click in the breakpoints' column, or on the line number, adds or removes the line's breakpoint.
                if !drag
                    && (pane.debug_x == Some(x) || pane.debug_numbers.as_ref().is_some_and(|r| r.contains(&x)))
                    && let Some(&(_, line)) = pane.debug_rows.iter().find(|(row, _)| *row == y)
                {
                    let pane = pane.pane;
                    self.dispatch(Command::FocusPane(pane));
                    self.dispatch(Command::ToggleBreakpoint { line: Some(line) });
                    self.focus = Focus::Text;
                    return;
                }
                // A click on a test's run control runs that test (the core refuses while a run is in progress or the
                // draft has unsaved edits), checked against the shown tab's controls now, not only the last frame.
                if !drag
                    && pane.run_x == Some(x)
                    && let Some(&(_, line)) = pane.runs.iter().find(|(row, _)| *row == y)
                    && let Some(tab) = self.session.state().shown(pane.pane).map(|t| t.id())
                    && self.session.state().test_control(tab, line).is_some()
                {
                    let pane = pane.pane;
                    self.dispatch(Command::FocusPane(pane));
                    self.dispatch(Command::RunTests(code_core::session::RunScope::Line(line)));
                    self.focus = Focus::Text;
                    return;
                }
                // A click on a hierarchy marker: ↑ goes to the super, ↓ to the subtypes or overrides (checked against the
                // shown tab's markers now, not only the last frame).
                if !drag
                    && let Some(mark_x) = pane.mark_x
                    && (x == mark_x || x == mark_x + 1)
                    && let Some(&(_, mark)) = pane.marks.iter().find(|(row, _)| *row == y)
                    && let Some(tab) = self.session.state().shown(pane.pane).map(|t| t.id())
                {
                    let up = x == mark_x;
                    let line = mark.line as usize;
                    if self.session.state().hierarchy_marks(tab, line..line + 1).first().is_some_and(|m| if up { m.up } else { m.down }) {
                        let pane = pane.pane;
                        self.dispatch(Command::FocusPane(pane));
                        self.dispatch(Command::HierarchyMark { line, up });
                        self.focus = Focus::Text;
                        return;
                    }
                }
                // A press on a value opens all of it.
                #[cfg(feature = "ai")]
                if !drag
                    && let Some(&(_, line)) = pane.values.iter().find(|(at, _)| at.contains(point))
                    && let Some(tab) = self.session.state().shown(pane.pane).map(|t| t.id())
                {
                    let pane = pane.pane;
                    self.dispatch(Command::FocusPane(pane));
                    self.dispatch(Command::ShowValue(Some((tab, line))));
                    self.focus = Focus::Text;
                    return;
                }
                // A click on an annotation opens its commit.
                if !drag
                    && (pane.gutter_x..pane.gutter_x + pane.ann).contains(&x)
                    && let Some(&(_, line, 0)) = pane.rows.iter().find(|(row, _, _)| *row == y)
                    && let Some(tab) = self.session.state().shown(pane.pane).map(|t| t.id())
                {
                    let pane = pane.pane;
                    self.dispatch(Command::FocusPane(pane));
                    self.dispatch(Command::ShowCommitAt { tab, line });
                    self.focus = Focus::Text;
                    return;
                }
                if !drag && (pane.gutter_x+pane.ann..pane.gutter_x+pane.ann+2).contains(&x)
                    && let Some(&(_,line,0))=pane.rows.iter().find(|(row,_,_)|*row==y)
                    && let Some(tab)=self.session.state().shown(pane.pane).map(|t|t.id())
                    && self.session.state().markers(tab).is_some_and(|m|m.change(line).is_some() || m.deleted_above(line)>0)
                { let pane=pane.pane; self.dispatch(Command::FocusPane(pane));self.dispatch(Command::InspectChangeAt {tab,line}); self.focus=Focus::Text;return; }
                if pane.text.contains(point)
                    || (!drag && x + 1 == pane.text.x && y >= pane.text.y && y < pane.text.bottom())
                {
                    let pane_id = pane.pane;
                    let Some((_, line, _)) = pane.rows.iter().find(|(row, _, _)| *row == y) else {
                        return;
                    };
                    let line = *line;
                    if x < pane.text.x {
                        self.dispatch(Command::FocusPane(pane_id));
                        self.dispatch(Command::ToggleFold(line));
                        return;
                    }
                    let hits = || pane.hits.iter().filter(|h| h.y == y && h.line == line);
                    let byte = hits()
                        .find(|h| h.x <= x && x < h.x.saturating_add(h.width.max(1)))
                        .or_else(|| hits().filter(|h| h.x <= x).max_by_key(|h| h.x))
                        .map_or(0, |h| h.byte);
                    if pane.preview {
                        let Some(tab) = self.session.state().shown(pane_id) else {
                            return;
                        };
                        let (Some(view), Some(Rendering::Preview(preview))) =
                            (self.session.state().view(tab.id()), self.session.state().view(tab.id()).and_then(|v| v.rendering()))
                        else {
                            return;
                        };
                        let (id, version, len) = (tab.id(), view.snapshot().key().version, preview.doc.text.len());
                        let point = code_core::session::PreviewPoint { tab: id, version: preview.version, rendered: byte.min(len) };
                        let source = PreviewSource::new(&view);
                        if drag
                            && self
                                .drag
                                .is_none_or(|(p, t, v, _)| p != pane_id || t != id || v != version)
                        {
                            self.drag = None;
                            return;
                        }
                        let head = byte.min(len);
                        let anchor = if drag {
                            self.drag
                                .filter(|(p, t, v, _)| *p == pane_id && *t == id && *v == version)
                                .map(|(_, _, _, a)| a)
                        } else {
                            None
                        }
                        .unwrap_or(head);
                        self.dispatch(Command::FocusPane(pane_id));
                        // The core learns the position (Show in Source, Follow Link); Ctrl+click goes there at once.
                        if !drag && event.modifiers.contains(KeyModifiers::CONTROL) {
                            self.drag = None;
                            self.focus = Focus::Text;
                            self.dispatch(Command::ActivatePreview(point));
                            return;
                        }
                        if !drag { self.dispatch(Command::PointPreview(point)); }
                        self.preview_selection = Some((id, source, Selection { anchor, head }));
                        self.drag = Some((pane_id, id, version, anchor));
                        self.focus = Focus::Text;
                        return;
                    }
                    let Some(view) = pane.source_view(self) else {
                        return;
                    };
                    let (id, version) = (view.tab().id(), view.snapshot().key().version);
                    if drag
                        && self
                            .drag
                            .is_none_or(|(p, t, v, _)| p != pane_id || t != id || v != version)
                    {
                        self.drag = None;
                        return;
                    }
                    let Some(source_line) = view.snapshot().line_range(line) else { return };
                    let offset = (source_line.start + byte).min(view.snapshot().len_bytes());
                    if !drag && !event.modifiers.contains(KeyModifiers::CONTROL) {
                        // Clicks on one cell within 400 ms count up: caret, word, group, then caret again.
                        let count = count_click(&mut self.clicks, (pane_id, id, offset));
                        if count > 1 {
                            self.dispatch(Command::FocusPane(pane_id));
                            self.dispatch(Command::ClickSelect { at: offset, clicks: count });
                            self.focus = Focus::Text;
                            self.drag = None;
                            return;
                        }
                    }
                    let anchor = if drag {
                        self.drag
                            .filter(|(p, t, v, _)| *p == pane_id && *t == id && *v == version)
                            .map(|(_, _, _, a)| a)
                    } else {
                        None
                    }
                    .unwrap_or(offset);
                    self.dispatch(Command::FocusPane(pane_id));
                    self.dispatch(Command::Select(Selection {
                        anchor,
                        head: offset,
                    }));
                    if let Some(rows) = edge { self.dispatch(Command::ScrollRows(rows)); }
                    self.focus = Focus::Text;
                    self.drag = Some((pane_id, id, version, anchor));
                    if !drag && event.modifiers.contains(KeyModifiers::CONTROL) {
                        self.drag = None;
                        self.run(CommandId::Definition);
                    }
                    return;
                }
            }
        }
        if matches!(
            event.kind,
            MouseEventKind::ScrollDown
                | MouseEventKind::ScrollUp
                | MouseEventKind::ScrollLeft
                | MouseEventKind::ScrollRight
        ) {
            let down = matches!(
                event.kind,
                MouseEventKind::ScrollDown | MouseEventKind::ScrollRight
            );
            if let Some(pane) = self.layout.panes.iter().find(|p| p.tab_bar.contains(point)).map(|p| p.pane) {
                let mut strips = self.tab_strips.get();
                if let Some(strip) = strips.get_mut(usize::from(pane)) {
                    let first = if down { strip.first.saturating_add(1).min(strip.last) } else { strip.first.saturating_sub(1) };
                    strip.manual |= first != strip.first;
                    strip.first = first;
                }
                self.tab_strips.set(strips);
            } else if self.layout.tree.contains(point) {
                // The wheel moves the view; the highlighted row stays where it is, as in the desktop.
                self.tree_top = if down { self.tree_top.saturating_add(3) } else { self.tree_top.saturating_sub(3) };
            } else if self.layout.results.contains(point) {
                self.results_top = if down { self.results_top.saturating_add(3) } else { self.results_top.saturating_sub(3) };
            } else {
                if let Some(pane) = self
                    .layout
                    .panes
                    .iter()
                    .find(|p| p.text.contains(point) || p.strip.contains(point) || p.over_walk(point))
                    .map(|p| p.pane)
                {
                    self.dispatch(Command::FocusPane(pane));
                }
                if matches!(
                    event.kind,
                    MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight
                ) {
                    self.dispatch(Command::ScrollColumn(if down {
                        self.session.state().column().saturating_add(4)
                    } else {
                        self.session.state().column().saturating_sub(4)
                    }));
                } else {
                    self.dispatch(Command::ScrollRows(if down { 3 } else { -3 }));
                }
            }
        }
        self.clamp();
    }

    /// A press on pane `pane`'s scrollbar at row `y`, the pane focused first (as the wheel does): the thumb is
    /// grabbed, a mark goes to its line (Back returns), the track pages toward the press.
    fn scrollbar_press(&mut self, pane: u8, y: u16) {
        use lenz_content::scrollbar::{hit, place, Hit};
        if pane != self.session.state().focused_pane() { self.dispatch(Command::FocusPane(pane)); }
        let Some(g) = self.layout.panes.iter().find(|g| g.pane == pane) else { return };
        let Some((bar, marks)) = g.scrollbar(self) else { return };
        let (at, len) = (f32::from(y - g.strip.y) + 0.5, f32::from(g.strip.height));
        let placed = place(&marks, bar.total, usize::from(g.strip.height));
        match hit(&bar, &placed, &marks, at, len, 1.0) {
            Hit::Thumb => {
                let Some(shown) = self.shown_buffer(pane) else { return };
                let grab = at - bar.thumb(len, 1.0).map_or(0.0, |t| t.0);
                self.scrollbar_drag = Some(ScrollbarDrag { pane, shown, grab, row: y, moved: false });
            }
            hit => {
                // the keys act on the text after a mark or a page, as after a click on the text
                self.focus = Focus::Text;
                match hit {
                    Hit::Mark(i) => self.go_to_mark(marks[i].target),
                    Hit::Above => self.scrollbar_to(pane, bar.page(false)),
                    _ => self.scrollbar_to(pane, bar.page(true)),
                }
            }
        }
    }

    /// The held thumb at pointer row `y`: once moved off its row it scrolls proportionally; released where it was
    /// pressed, it is a click on the mark under it, if any.
    fn scrollbar_moved(&mut self, held: ScrollbarDrag, y: u16, up: bool) {
        let Some(g) = self.layout.panes.iter().find(|g| g.pane == held.pane) else { return };
        let Some((bar, marks)) = g.scrollbar(self) else { return };
        let (at, len) = (f32::from(y) - f32::from(g.strip.y) + 0.5, f32::from(g.strip.height));
        if up && !held.moved && y == held.row {
            let placed = lenz_content::scrollbar::place(&marks, bar.total, usize::from(g.strip.height));
            if let Some(i) = lenz_content::scrollbar::mark_at(&placed, &marks, at, len) { self.go_to_mark(marks[i].target); }
        } else if !up && (held.moved || y != held.row) {
            self.scrollbar_to(held.pane, bar.top_at(at - held.grab, len, 1.0));
        }
    }

    /// Scroll pane `pane` so its scrollbar top is `top`: a table's row, a preview's layout row, else a shown line.
    fn scrollbar_to(&mut self, pane: u8, top: f64) {
        let row = top.round().max(0.0) as usize;
        // A preview scrolls in its own rows.
        if self.scroll_preview(pane, None, row) { return; }
        let state = self.session.state();
        let Some(tab) = state.shown(pane) else { return };
        if let Some(table) = state.csv(tab.id()) {
            let rows = row as isize - table.top as isize;
            return self.dispatch(Command::Csv(code_core::csv::Command::Scroll { rows, columns: 0 }));
        }
        let Some(line) = state.view(tab.id()).map(|view| view.visible().line_at_row(row)) else { return };
        self.dispatch(Command::Scroll(line));
    }

    fn shown_buffer(&self, pane: u8) -> Option<(TabId, code_core::text::BufferId)> {
        let state = self.session.state();
        let tab = state.shown(pane)?.id();
        Some((tab, state.view(tab)?.snapshot().key().buffer))
    }

    fn go_to_mark(&mut self, line: usize) {
        self.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: u32::try_from(line + 1).unwrap_or(u32::MAX), column: None }));
    }

    /// Puts the submenu `entry` opens, or the menu it goes back to, in the open menu's place.
    fn step_context(&mut self, entry: MenuEntry, x: u16, y: u16) {
        let Some((entries, row)) = self.session.context_step(entry) else { return };
        let at = entries.iter().take(row).filter(|e| **e != MenuEntry::Separator).count();
        self.prompt(Prompt::Context { x, y, entries });
        if let Some(modal) = &mut self.modal { modal.at = at; }
    }

    fn context_menu(&mut self, x: u16, y: u16) {
        // A variable's row in the debug view: selected, with its menu.
        if self.debug_shown() && let Some(i) = self.layout.debug_pane.rows.iter().find(|(r, ..)| r.contains((x, y).into())).map(|(_, i, _)| *i)
            && matches!(self.session.state().debug_pane().get(i), Some(code_core::session::PaneRow::Variable { .. })) {
            self.focus = Focus::Results;
            self.debug_focus = crate::debug_panel::DebugFocus::Pane;
            self.dispatch(Command::Debug(code_core::session::DebugCommand::PaneSelect(i)));
            let entries = self.session.state().debug_value_menu();
            self.prompt(Prompt::Context { x, y, entries });
            return;
        }
        if let Some((pane, tab)) = self.layout.panes.iter().find_map(|p| p.tabs.iter().find(|(_, r)| r.contains((x, y).into())).map(|(id, _)| (p.pane, *id))) {
            self.dispatch(Command::FocusPane(pane));
            self.dispatch(Command::ActivateTab(tab));
            self.focus = Focus::Text;
            let mut entries = self.session.tab_menu();
            entries.push(MenuEntry::Command(CommandId::PasteTerminalPath));
            self.prompt(Prompt::Context { x, y, entries });
            self.terminal_path_target = Some(self.session.terminal_path_command(None));
            return;
        }
        // The explorer's own menu (creation), on a row or the empty space below the rows.
        if self.session.state().shows_explorer() && self.layout.tree.contains((x, y).into()) {
            let row = self.tree_top + y.saturating_sub(self.layout.tree.y) as usize;
            self.focus = Focus::Tree;
            let path = self.session.state().tree_rows().nth(row).map(|r| r.path.clone());
            if let Some(path) = path {
                // The menu is for the selection when it opens on one of its rows, else for this row alone.
                if !self.session.state().tree_marks().contains(&path) { self.dispatch(Command::ClearTreeMarks); }
                self.tree_at = row;
            }
            self.remember_explorer();
            let target = self.session.state().tree_rows().nth(self.tree_at).map(|r| r.path.to_string());
            let entries = self.session.tree_menu();
            self.prompt(Prompt::Context { x, y, entries });
            self.terminal_path_target = target.map(|path| self.session.terminal_path_command(Some(&path)));
            return;
        }
        let Some(pane) = self
            .layout
            .panes
            .iter()
            .find(|p| p.text.contains((x, y).into()) || ((p.gutter_x..p.text.x).contains(&x) && (p.text.y..p.text.bottom()).contains(&y)))
        else {
            return;
        };
        let pane_id = pane.pane;
        let preview = pane.preview;
        let Some(view) = pane.source_view(self) else { return };
        let offset = (!preview)
            .then(|| {
                let line = pane.rows.iter().find(|(row, _, _)| *row == y)?.1;
                // In the gutter (numbers, folds, blame): the line's start.
                let byte = pane
                    .hits
                    .iter()
                    .filter(|h| h.y == y && h.line == line && h.x <= x && x >= pane.text.x)
                    .max_by_key(|h| h.x)
                    .map_or(0, |h| h.byte);
                Some((view.snapshot().line_range(line)?.start + byte).min(view.snapshot().len_bytes()))
            })
            .flatten();
        if self.session.state().shown(pane_id).is_none() {
            return;
        }
        // In a preview, the menu's Show in Source and Follow Link act where it was opened.
        let point = preview.then(|| {
            let line = pane.rows.iter().find(|(row, _, _)| *row == y)?.1;
            let byte = pane.hits.iter().filter(|h| h.y == y && h.line == line && h.x <= x).max_by_key(|h| h.x)?.byte;
            let tab = self.session.state().shown(pane_id)?;
            let Some(Rendering::Preview(p)) = self.session.state().view(tab.id())?.rendering() else { return None };
            Some(code_core::session::PreviewPoint { tab: tab.id(), version: p.version, rendered: byte.min(p.doc.text.len()) })
        }).flatten();
        let gutter = x < pane.text.x;
        let mark = pane.run_x == Some(x) && pane.runs.iter().any(|(row, _)| *row == y);
        self.dispatch(Command::FocusPane(pane_id));
        if let Some(point) = point { self.dispatch(Command::PointPreview(point)); }
        // In the text, a click inside the selection keeps it; in the gutter the caret goes to that line.
        if let Some(at) = offset
            && (gutter || !self.session.state().selection().is_some_and(|s| s.range().contains(&at)))
        {
            self.dispatch(Command::Select(Selection {
                anchor: at,
                head: at,
            }));
        }
        self.focus = Focus::Text;
        // A test's run control has its own menu.
        let mut entries = if mark { self.session.test_mark_menu() } else { Vec::new() };
        if entries.is_empty() { entries = self.session.context_menu(); }
        self.prompt(Prompt::Context { x, y, entries });
    }
    /// Follow the core's decision prompts. Any core dispatch can open or settle one (each finishes by accounting
    /// completed saves), a draw-time layout command included, so drawing calls this after its own dispatches.
    fn sync_change_inspector(&mut self) {
        match (self.session.inspected_change_text(),self.modal.as_mut()) {
            (Some(text),Some(Modal{kind:Prompt::Details{kind:Details::Change,body,..},..}))=>*body=text,
            (None,Some(Modal{kind:Prompt::Details{kind:Details::Change,..},..}))=>self.modal=None,
            (Some(body),None)=>self.prompt(Prompt::Details{title:"Marked change",body,logo:false,kind:Details::Change}),
            _=>{}
        }
    }
    fn sync_install_prompt(&mut self) {
        let install = self.session.state().server_install().map(|m| (m.title(),m.text()));
        match (install, &mut self.modal) {
            (Some((_,text)),Some(Modal {kind:Prompt::Details {kind:Details::Install,body,..},..})) => *body=text,
            (Some((title,body)),None) => self.prompt(Prompt::Details {title,body,logo:false,kind:Details::Install}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::Install,..},..})) => self.modal=None,
            _=>{}
        }
    }
    pub(crate) fn sync_prompts(&mut self) {
        self.sync_terminal_prompt();
        self.sync_change_inspector();
        self.sync_install_prompt();
        let external=self.session.external_prompt().map(|prompt|prompt.text());
        match (external,&mut self.modal) {
            (Some(text),Some(Modal {kind:Prompt::Details {kind:Details::External,body,..},..})) => *body=text,
            (Some(body),None) => self.prompt(Prompt::Details {title:"Open file externally",body,logo:false,kind:Details::External}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::External,..},..})) => self.modal=None,
            _=>{}
        }
        let open=self.session.open_project_prompt().map(|prompt|prompt.text());
        match (open,&mut self.modal) {
            (Some(text),Some(Modal {kind:Prompt::Details {kind:Details::OpenProject,body,..},..})) => *body=text,
            (Some(body),None) => self.prompt(Prompt::Details {title:"Open Project",body,logo:false,kind:Details::OpenProject}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::OpenProject,..},..})) => self.modal=None,
            _=>{}
        }
        // A project chosen for a new project tab: the runtime opens it.
        if let Some(root)=self.session.take_project_tab_request() { self.new_view=true; self.new_view_root=Some(root); }
        let replace=self.session.save_as_prompt().map(|prompt|prompt.text());
        match (replace,&mut self.modal) {
            (Some(text),Some(Modal {kind:Prompt::Details {kind:Details::Replace,body,..},..})) => *body=text,
            (Some(body),None) => self.prompt(Prompt::Details {title:"Replace existing file?",body,logo:false,kind:Details::Replace}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::Replace,..},..})) => self.modal=None,
            _=>{}
        }
        let recovered=self.session.recovery_prompt().map(|p|p.text());
        match (recovered,&mut self.modal) {
            (Some(text),Some(Modal {kind:Prompt::Details {kind:Details::Recovered,body,..},..})) => *body=text,
            (Some(body),None) => self.prompt(Prompt::Details {title:"Recovered unsaved work",body,logo:false,kind:Details::Recovered}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::Recovered,..},..})) => self.modal=None,
            _=>{}
        }
        let reconcile=self.session.reconcile_prompt().map(|p|p.text());
        match (reconcile,&mut self.modal) {
            (Some(text),Some(Modal {kind:Prompt::Details {kind:Details::Reconcile,body,..},..})) => *body=text,
            (Some(body),None) => self.prompt(Prompt::Details {title:"File changed on disk",body,logo:false,kind:Details::Reconcile}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::Reconcile,..},..})) => self.modal=None,
            _=>{}
        }
        let close=self.session.close_prompt().map(|p|p.text());
        match (close,&mut self.modal) {
            (Some(text),Some(Modal {kind:Prompt::Details {kind:Details::Close,body,..},..})) => *body=text,
            (Some(body),None) => self.prompt(Prompt::Details {title:"Unsaved changes",body,logo:false,kind:Details::Close}),
            (None,Some(Modal {kind:Prompt::Details {kind:Details::Close,..},..})) => self.modal=None,
            _=>{}
        }
    }
    pub(crate) fn clamp(&mut self) {
        self.sync_prompts();

        if self.modal.as_ref().is_some_and(|modal| modal.kind == Prompt::Navigation) && self.session.state().navigation().is_none() {
            self.modal = None;
            self.focus = Focus::Text;
        }
        // A moved highlight comes into view; a wheel-scrolled view keeps it where it is, even off screen. Both lists
        // lose their title row, as drawn.
        let tree = self.session.state().tree_rows().count();
        let reveal = self.tree_at != self.tree_seen;
        self.tree_at = self.tree_at.min(tree.saturating_sub(1));
        self.tree_top = lenz_content::tree::scroll(self.tree_top, self.tree_at, tree, self.layout.tree.height.saturating_sub(1).max(1) as usize, reveal);
        self.tree_seen = self.tree_at;
        let results = self.session.state().results().map_or(0, |r| r.rows().len());
        let reveal = self.results_at != self.results_seen;
        clamp_list(&mut self.results_at, &mut self.results_top, results, self.layout.results.height.saturating_sub(1) as usize, reveal);
        self.results_seen = self.results_at;
        if self.focus == Focus::Results && self.session.state().results().is_none() {
            self.focus = Focus::Text;
        }
        if self.focus == Focus::Tree
            && (!self.tree_shown || !self.session.state().shows_explorer())
        {
            self.focus = Focus::Text;
        }
        let visible = self.modal_visible_rows();
        if let Some(modal) = &mut self.modal {
            modal.top = modal
                .top
                .min(self.layout.modal_content_rows.saturating_sub(visible));
        }
        if let Some(modal) = &self.modal
            && !matches!(modal.kind, Prompt::Help | Prompt::Details { .. })
        {
            let len = self.modal_len();
            if let Some(modal) = &mut self.modal {
                modal.at = modal.at.min(len.saturating_sub(1));
            }
        }
    }
}
/// macOS terminals send Cmd+Backspace as Ctrl+U: there Ctrl+U in the text deletes the line, as Cmd+Backspace does.
pub(crate) const CMD_BACKSPACE_IS_CTRL_U: bool = cfg!(target_os = "macos");

/// A terminal key as the session keymap names it: its key and the modifiers that ran the binding. Terminals report
/// shifted symbols for Shift+- = `_`, Shift+\\ = `|`, Shift+. = `>`; the keymap normalizes those itself.
pub(crate) fn key_press(key: KeyEvent) -> Option<code_core::keymap::KeyPress> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab;
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let name = match key.code {
        KeyCode::Char(c) => c.to_string(),
        KeyCode::F(n) => format!("f{n}"),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => "tab".into(),
        KeyCode::Insert => "insert".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Esc => "escape".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        KeyCode::Null => "null".into(),
        _ => return None,
    };
    code_core::keymap::KeyPress::new(&name, ctrl, shift, alt)
}

fn stepped(at: usize, len: usize, key: KeyCode, page: usize) -> usize {
    let last = len.saturating_sub(1);
    match key {
        KeyCode::Down | KeyCode::Char('j') => at.saturating_add(1).min(last),
        KeyCode::Up | KeyCode::Char('k') => at.saturating_sub(1).min(last),
        KeyCode::PageDown => at.saturating_add(page).min(last),
        KeyCode::PageUp => at.saturating_sub(page).min(last),
        KeyCode::Home => 0,
        KeyCode::End => last,
        _ => at.min(last),
    }
}
/// Keep `at` within the list and the view within its rows; `reveal` also scrolls the view to show `at`.
fn clamp_list(at: &mut usize, top: &mut usize, len: usize, rows: usize, reveal: bool) {
    *at = (*at).min(len.saturating_sub(1));
    *top = (*top).min(len.saturating_sub(rows.max(1)));
    if !reveal {
        return;
    }
    if *at < *top {
        *top = *at;
    }
    if *at >= top.saturating_add(rows.max(1)) {
        *top = at.saturating_add(1).saturating_sub(rows.max(1));
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
pub(crate) mod tests;

impl Drop for App {
    fn drop(&mut self) {
        self.remember_explorer();
    }
}

/// Clicks on one place `at` within 400 ms count up 1, 2, 3, then 1 again: the host terminal reports no click count.
pub(crate) fn count_click<K: PartialEq + Copy>(last: &mut Option<(Instant, K, u8)>, at: K) -> u8 {
    let now = Instant::now();
    let count = last.filter(|(t, a, _)| *a == at && now.duration_since(*t) < Duration::from_millis(400)).map_or(1, |(_, _, n)| n % 3 + 1);
    *last = Some((now, at, count));
    count
}
