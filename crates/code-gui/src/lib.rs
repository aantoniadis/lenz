//! The reader's window: translates input into [`code_core`] commands and paints the session's state through
//! the shared single-pane presentation. It owns pixel geometry only (font, horizontal scroll, modal rows);
//! every semantic change goes through `Session::dispatch`.
#![deny(unsafe_code)]

use std::{path::PathBuf, sync::Arc};

use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, FocusHandle, Font, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Render, ScrollDelta, ScrollEvent, Styled, TitlebarOptions, Window, WindowOptions,
    canvas, div, px, rgb,
};
use gpui::InteractiveElement;
use lenz_content::find::FindOption;
use lenz_content::scrollbar::{self, Hit, Mark, MarkKind, Scrollbar};
use code_core::markers::{match_colors, scrollbar_mark_color, scrollbar_thumb_color};
use lenz_content::{display, theme::{ThemeCommand, ThemeSelection}};
use lenz_gpui::{Metrics, TextRow};
use code_core::{
    actions::{CatalogAction, CommandGroup, InterfaceAction},
    markdown::Preview,
    search::{Fold, Group, Row},
    semantics::hierarchy::Direction,
    chrome::MenuTarget,
    session::{Command, CommandId, Completion, Config, Layout, MenuEntry, Motion, On, PlaceList, Rendering, SearchIn, Selection, Session, Split, StartItem},
    tabs::{Tab, TabId},
};

pub mod icons;
mod preview;
mod completion;
mod csv;
mod menu_icons;
mod navigation;
mod search;
mod dialog;
mod open_path;
mod archive;
mod fields;
mod frame;
mod activity;
#[cfg(feature = "ai")]
mod canvas;
#[cfg(feature = "ai")]
mod result;
mod terminal;
mod test_panel;
mod source;
mod inline_diagnostics;
mod close;
mod input_method;
mod external;
mod save_as;
mod recovery;
mod reconcile;
mod projects;
mod run_dialog;
mod tools_page;
mod debug_panel;
mod evaluate_window;
#[cfg(feature = "ai")]
mod walk;
pub use projects::{ProjectRequest, ProjectsWindow, open_projects_window};
use frame::{crumb_h, status_h, tabs_h, toolbar_h, tree_h, tree_unit, ui_scale, ui_size};

static FONTS: std::sync::OnceLock<lenz_content::appearance::FontPreferences> = std::sync::OnceLock::new();
fn fonts() -> &'static lenz_content::appearance::FontPreferences {
    static DEFAULT: std::sync::OnceLock<lenz_content::appearance::FontPreferences> = std::sync::OnceLock::new();
    #[cfg(all(test, feature = "ai"))]
    if let Some(sized) = walk::sized() { return sized; }
    FONTS.get().unwrap_or_else(|| DEFAULT.get_or_init(Default::default))
}
fn font_size() -> f32 { fonts().font_size }
fn line_h() -> f32 { 20.0 * font_size() / 13.0 }
/// The gutter's fold-mark column, right of the line numbers.
fn fold_w() -> f32 { 12.0 * font_size() / 13.0 }
fn num_w() -> f32 { 56.0 * font_size() / 13.0 + fold_w() }
/// The Ruby test run controls' column, left of the gutter, in a pane whose tab has tests ([`PaneGeom::run`]).
fn run_w() -> f32 { 22.0 * font_size() / 13.0 }
/// The hierarchy markers' column: ↑ in its left half, ↓ in its right.
fn hier_w() -> f32 { 28.0 * font_size() / 13.0 }

/// A test run mark drawn as a shape filling most of a line, larger than the text (font glyphs such as ▶ and ✓ draw
/// small and vary by font): not run a triangle, running a dot, passed a check, failed a cross, skipped a ring;
/// centred on (`x`, `y`).
fn paint_run_mark(window: &mut Window, x: f32, y: f32, line_h: f32, mark: code_core::test_results::Mark, color: u32) {
    use code_core::test_results::{Mark, Outcome};
    let r = (line_h * 0.36).max(3.0);
    let color = lenz_gpui::color(color);
    let at = |dx: f32, dy: f32| gpui::point(px(x + dx * r), px(y + dy * r));
    let stroke = px((line_h / 7.0).max(1.5));
    let circle = |window: &mut Window, d: f32, bg: gpui::Hsla, border: Pixels| {
        let bounds = Bounds { origin: gpui::point(px(x - d / 2.0), px(y - d / 2.0)), size: gpui::size(px(d), px(d)) };
        window.paint_quad(gpui::quad(bounds, px(d / 2.0), bg, border, color, Default::default()));
    };
    let path = match mark {
        Mark::NotRun => { let mut p = gpui::PathBuilder::fill(); p.move_to(at(-0.75, -1.0)); p.line_to(at(1.0, 0.0)); p.line_to(at(-0.75, 1.0)); p.close(); p }
        Mark::Ended(Outcome::Passed) => { let mut p = gpui::PathBuilder::stroke(stroke); p.move_to(at(-0.95, 0.05)); p.line_to(at(-0.3, 0.7)); p.line_to(at(0.95, -0.75)); p }
        Mark::Ended(Outcome::Failed | Outcome::Error) => { let mut p = gpui::PathBuilder::stroke(stroke); p.move_to(at(-0.75, -0.75)); p.line_to(at(0.75, 0.75)); p.move_to(at(0.75, -0.75)); p.line_to(at(-0.75, 0.75)); p }
        Mark::Running => return circle(window, r * 1.5, color, px(0.0)),
        Mark::Ended(Outcome::Skipped | Outcome::Stopped) => return circle(window, r * 1.7, gpui::transparent_black(), stroke),
    };
    if let Ok(path) = path.build() { window.paint_path(path, color); }
}
/// A breakpoint or the execution point drawn as a shape filling most of a line, as the run marks are: a breakpoint a
/// dot (a disabled one a ring, a conditional one a diamond), the execution point a pointer to its line (holding the
/// breakpoint's dot when it is on one, in `under`).
fn paint_debug_mark(window: &mut Window, x: f32, y: f32, line_h: f32, mark: code_core::session::DebugMark, color: u32, under: u32) {
    use code_core::session::DebugMark;
    use code_core::test_results::{Mark, Outcome};
    match mark {
        DebugMark::Breakpoint { enabled: false, .. } => paint_run_mark(window, x, y, line_h, Mark::Ended(Outcome::Skipped), color),
        DebugMark::Breakpoint { conditional: true, .. } => {
            let r = (line_h * 0.36).max(3.0);
            let at = |dx: f32, dy: f32| gpui::point(px(x + dx * r), px(y + dy * r));
            let mut p = gpui::PathBuilder::fill();
            p.move_to(at(0.0, -0.95)); p.line_to(at(0.95, 0.0)); p.line_to(at(0.0, 0.95)); p.line_to(at(-0.95, 0.0)); p.close();
            if let Ok(path) = p.build() { window.paint_path(path, lenz_gpui::color(color)); }
        }
        DebugMark::Breakpoint { .. } => paint_run_mark(window, x, y, line_h, Mark::Running, color),
        DebugMark::Execution { on_breakpoint } => {
            let r = (line_h * 0.36).max(3.0);
            let at = |dx: f32, dy: f32| gpui::point(px(x + dx * r), px(y + dy * r));
            let mut p = gpui::PathBuilder::fill();
            p.move_to(at(-1.15, -0.8)); p.line_to(at(0.3, -0.8)); p.line_to(at(1.15, 0.0)); p.line_to(at(0.3, 0.8)); p.line_to(at(-1.15, 0.8)); p.close();
            if let Ok(path) = p.build() { window.paint_path(path, lenz_gpui::color(color)); }
            if on_breakpoint { paint_run_mark(window, x - r * 0.25, y, line_h * 0.55, Mark::Running, under); }
        }
    }
}
/// A scrollbar's shortest thumb, and its track's mark cells: one per 3 px.
const THUMB_MIN: f32 = 16.0;
fn track_cells(len: f32) -> usize { (len / 3.0).floor().max(0.0) as usize }
/// Drawn after a collapsed region's first line (then its closing line's text, when that line only closes).
const PLACEHOLDER: &str = " … ";
/// The query and status rows above a list modal's results in [`ReaderView::modal_rows`].
const FINDER_HEADER_ROWS: usize = 2;
const THEME_HEADER_ROWS: usize = 2;
/// The AZERTY digit row's keys for 0–9 without Shift, as GPUI on Linux names them (the accented ones by keysym name).
const AZERTY_DIGITS: [&str; 10] = ["agrave", "&", "eacute", "\"", "'", "(", "-", "egrave", "_", "ccedilla"];

/// About's logo, decoded when About opens; its texture leaves the atlas once About is closed.
#[derive(Clone)]
pub struct AboutLogo(pub Arc<gpui::RenderImage>);

impl std::fmt::Debug for AboutLogo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AboutLogo")
    }
}

impl PartialEq for AboutLogo {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

/// A list over the text that takes all input until dismissed.
#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    OpenPath { kind: code_core::open_path::Kind, input: code_core::line_edit::Input, error: Option<String> },
    /// The command menu: catalog rows and the highlighted one.
    Commands { at: usize },
    /// The app menu and its shared command groups.
    AppMenu { at: usize },
    CommandGroup { group: CommandGroup, at: usize },
    /// Shared server management actions, with diagnostics in Server Details.
    LanguageServer { at: usize },
    /// A frozen, read-only diagnostic snapshot (or About, with its logo); Copy preserves the complete text.
    /// `kind`: plain text (Copy / Close), or one of the core's dialogs whose text and buttons follow the core.
    StatusDetails { title: &'static str, text: String, logo: Option<AboutLogo>, kind: Details },
    /// The theme chooser: "system" then each theme ID, and the highlighted one.
    Themes { ids: Vec<(String, String)>, at: usize },
    /// Recent folders, most recent first.
    Recent { query: String, at: usize },
    ScratchFiles { files: Vec<PathBuf>, query: String, at: usize },
    /// An in-window destination prompt; the originating tab stays captured until acceptance.
    SaveAs { tab: code_core::tabs::TabId, dir: PathBuf, input: String, selected: bool, error: Option<String> },
    /// New Scratch File's kinds ([`code_core::scratch::KINDS`]): typing filters, Enter creates `scratch_N.<ext>`.
    NewScratch { query: String, at: usize },
    WorkspaceInput { rename: bool, input: String, selected: bool, error: Option<String> },
    RenameTerminal { id: code_core::terminal::Id, input: String, selected: bool, error: Option<String> },
    /// Create Test's editable path, proposed by the core; Enter sends `Command::CreateTestAt`.
    CreateTest { input: String, selected: bool, error: Option<String> },
    /// Unified file, symbol and command search; result targets stay in the core.
    /// Search Everywhere: the highlighted row, and the query's caret (a byte offset; `None` at the end).
    Navigation { at: usize, caret: Option<usize> },
    /// The search box: the text typed so far, and whether it searches the project (else the active file); for the
    /// project also the file pattern, and whether keys go to it (Tab switches).
    /// `selected`: the focused field's text is selected, so typing replaces it (a reopened search's old query).
    Search { query: String, files: String, in_files: bool, project: bool, selected: bool, caret: Option<usize> },
    /// Declaration search: the name typed so far; results update in the panel as it is typed. `semantic` asks
    /// the language servers for workspace symbols instead of the syntactic index (Tab switches).
    Declarations { query: String, semantic: bool },
    /// The workspace root for the active file's language server: the path typed so far (empty restores the
    /// server's own discovery).
    Root { path: String },
    SqlMetadata { path: String },
    /// Maven Profiles…: the active profiles, typed as a list.
    MavenProfiles { path: String },
    ServerRuntime { path: String, at: usize },
    /// The Language Tools page: the first row and the first line of its text shown, where they were scrolled.
    Tools { top: Option<usize>, line: usize },
    /// The text's context menu, opened at a point: its entries and the highlighted one.
    Context { entries: Vec<MenuEntry>, at: usize, x: f32, y: f32, scroll: f32 },
    /// Go to line: what is typed so far (`line` or `line:column`), and why the last Enter was refused.
    GoTo { input: String, error: Option<String> },
    /// What is inside breadcrumb `crumb` of pane `pane`: the filter typed so far and the highlighted entry.
    Siblings { pane: u8, crumb: usize, query: String, at: usize },
    /// A list of places (bookmarks, recent files, recent locations): the filter typed so far and the highlighted row.
    Places { list: PlaceList, query: String, at: usize },
    /// The bookmark key chooser: the next 0–9 / A–Z key sets it on the caret's line.
    Mnemonic,
    /// The Git Branches popup (the core's lists): the filter typed so far and the highlighted row.
    Branches { query: String, at: usize },
    /// A popup row's actions: the row, its label, the highlighted action, and the popup's filter and row to go back to.
    BranchMenu { target: code_core::branches::BranchTarget, label: String, at: usize, query: String, row: usize },
    /// A new branch: where it starts (`None`: HEAD), its name so far, whether to check it out, and why it was refused.
    NewBranch { from: Option<String>, name: String, checkout: bool, error: Option<String> },
    /// Checkout Tag or Revision: what is typed so far, and why it was refused.
    /// Checkout Tag or Revision….
    Revision { input: String, error: Option<String> },
    /// New File / New Folder: the name typed so far in the explorer's folder (`dir`, project-relative), and why it
    /// was refused.
    Create { kind: code_core::create::Kind, dir: String, name: String, error: Option<String> },
    PasteEntry { request: code_core::session::PasteEntry, name: String, selected: bool, error: Option<String> },
    /// Rename or Move: the new name or folder for explorer entry `from` (project-relative).
    Relocate { kind: code_core::relocate::Kind, from: code_core::relocate::Entries, input: String, error: Option<String> },
    /// Delete: confirm removing explorer entry `from` (project-relative), into the trash or permanently.
    ConfirmDelete { removal: code_core::trash::Removal, from: code_core::relocate::Entries, error: Option<String> },
    /// The keymap: its rows' highlight, and whether the next key becomes a shortcut for the highlighted command.
    Keymap { at: usize, capture: bool },
    /// The Run/Debug Configurations dialog (the core's): which part has the keys, the focused field's caret, the
    /// highlighted kind of +'s menu while open, and the first field shown.
    /// `member` is the highlighted row of a compound's list; `top` its first shown one once the wheel or a click placed
    /// it (`None`: the highlighted one is in view).
    RunDialog { focus: run_dialog::RunFocus, cursor: lenz_content::field_edit::Cursor, adding: Option<usize>, member: usize, top: Option<usize> },
    /// The Evaluate window (the core's): the code's caret, and whether the answer has the keys.
    Evaluate { cursor: lenz_content::field_edit::Cursor, result_focus: bool },
}

/// What a details dialog is: plain text, the core's commit popup, or its checkout-problem dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Details {
    Workspace,
    Terminal { ticket: u64 },
    Text,
    Sql,
    Change,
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
    /// moved the focus just before); Alt+T trusts, Alt+P trusts the parent folder.
    Trust,
}

/// A drawn breadcrumb: its bounds, pane, crumb (`None`: a shrunk "…"), whether it is the `›` after the crumb, and its
/// text.
#[derive(Clone, Debug)]
pub struct CrumbHit {
    pub bounds: Bounds<Pixels>,
    pub pane: u8,
    pub crumb: Option<usize>,
    pub chevron: bool,
    pub label: String,
}

type StatusCell = (Bounds<Pixels>, String);

/// What an open command menu shows: its rows, each row's keys and check mark, and why the highlighted one is disabled.
#[derive(Default)]
struct MenuParts {
    rows: Vec<(String, Option<&'static str>)>,
    shortcuts: Vec<(usize, String)>,
    /// A setting's row, and whether it is on.
    marks: Vec<(usize, bool)>,
    help: Option<&'static str>,
}

/// A list modal as drawn and clicked (context menus and navigation have their own layout): its box, its lines
/// (the [`ReaderView::modal_rows`] row each belongs to, text, disabled), the first line shown, how many show, and the
/// highlighted row.
struct ModalLayout {
    bounds: Bounds<Pixels>,
    lines: Vec<(usize, String, bool)>,
    first: usize,
    visible: usize,
    at: usize,
    footer: Vec<String>,
    heading: Option<String>,
    query: Option<String>,
    body_top: f32,
    row_h: f32,
    shortcuts: Vec<(usize, String)>,
    /// Settings among a command menu's rows, and whether each is on: drawn as a check mark in a column of its own.
    marks: Vec<(usize, bool)>,
}

impl ModalLayout {
    /// Fit buttons in a grid while reserving a readable body row, even for long reconciliation labels.
    fn button_grid(width: f32, char_w: f32, labels: &[&str], available_h: f32) -> (Vec<Bounds<Pixels>>, f32) {
        if labels.is_empty() { return (Vec::new(), 0.0); }
        let pad = 12.0_f32.min(width / 4.0);
        let gap = 8.0;
        let bh = pop_h() + 12.0;
        let room = (width - 2.0 * pad).max(0.0);
        let desired = labels.iter().map(|l| lenz_content::wrap::width(l) as f32 * char_w + 24.0).fold(0.0_f32, f32::max);
        let natural_cols = ((room + gap) / (desired + gap)).floor().max(1.0) as usize;
        let max_rows = ((available_h + gap) / (bh + gap)).floor().max(1.0) as usize;
        let cols = natural_cols.max(labels.len().div_ceil(max_rows)).min(labels.len());
        let rows = labels.len().div_ceil(cols);
        let bw = ((room - gap * cols.saturating_sub(1) as f32) / cols as f32).max(0.0).min(desired);
        let height = rows as f32 * bh + rows.saturating_sub(1) as f32 * gap;
        let buttons = labels.iter().enumerate().map(|(i, _)| {
            let row_len = (labels.len() - i / cols * cols).min(cols);
            let x = (width - pad - row_len as f32 * bw - row_len.saturating_sub(1) as f32 * gap + (i % cols) as f32 * (bw + gap)).clamp(0.0, width);
            Bounds { origin: gpui::point(px(x), px((i / cols) as f32 * (bh + gap))), size: gpui::size(px(bw.min(width - x)), px(bh)) }
        }).collect();
        (buttons, height)
    }

    fn details_buttons(&self, char_w: f32, labels: &[&str]) -> Vec<Bounds<Pixels>> {
        let (w, h) = (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let (buttons, height) = Self::button_grid(w, char_w, labels, (h - self.body_top - pop_h() - 24.0).max(0.0));
        let top = (h - 12.0 - height).max(0.0);
        buttons.into_iter().map(|b| {
            let y = (top + f32::from(b.origin.y)).min(h);
            Bounds { origin: self.bounds.origin + gpui::point(b.origin.x, px(y)), size: gpui::size(b.size.width, px(f32::from(b.size.height).min(h - y))) }
        }).collect()
    }
}

pub struct ReaderView {
    session: Session,
    /// Where a project host placed this view in the window (`None`: the whole window). Layout uses its size; pointer
    /// input arrives in window coordinates and is moved into the view's own by its origin.
    pub(crate) frame: Option<Bounds<Pixels>>,
    /// Set by a host with bars of its own (Lenz SQL): this view draws none, and leaves this much room after its tabs.
    host_tabs: Option<f32>,
    /// The height at the bottom of the host's frame that is the host's, but for the agents' panel at a side.
    under: f32,
    /// The side the agents' panel stood at when this view was last laid out, and its width there. It lies outside `0..width`.
    dock: Option<(code_core::terminal::Side, f32)>,
    /// The tool window stripe's width at the window's left edge (0 when the window is too narrow for it).
    stripe: f32,
    /// The columns its edge is dragged to.
    agent_drag: Option<usize>,
    open_path_request: usize,
    popup_fields: lenz_content::field_edit::Fields,
    find_fields: lenz_content::field_edit::Fields,
    field_native: lenz_content::field_edit::Native,
    field_native_target: Option<fields::Target>,
    field_native_stale: bool,
    field_native_suppress: Option<fields::Target>,
    field_native_notify: u8,
    focus: FocusHandle,
    font: Font,
    /// Rows that fit in the focused pane, and in the explorer, from the last paint.
    rows: usize,
    tree_rows: usize,
    /// The text area's bounds, from the last paint.
    text_bounds: Option<Bounds<Pixels>>,
    /// The sticky lines drawn last frame: bounds, pane and source line (a click goes to the line).
    pub(crate) sticky_hits: Vec<(Bounds<Pixels>, u8, usize)>,
    /// The value chips drawn: where each is, its pane and its line from 0; those of the sticky lines first.
    value_hits: Vec<(Bounds<Pixels>, u8, usize)>,
    /// The start screen's rows as last painted, by their index in the core's start items.
    pub(crate) start_hits: Vec<(Bounds<Pixels>, usize)>,
    /// The welcome-screen row under the pointer.
    start_hover: Option<usize>,
    /// The welcome screen's rows as last laid out.
    #[cfg(all(test, feature = "test-support"))]
    start_drawn: Vec<StartRow>,
    /// The focused pane's underlines and strikethroughs as last drawn (row, display range, colour, modifier bits).
    pub(crate) marks_drawn: Vec<(f32, std::ops::Range<usize>, u32, u8)>,
    /// The focused pane's fold marks as last drawn (row, collapsed): text rows below the sticky band, then the sticky
    /// lines'.
    pub(crate) fold_marks_drawn: Vec<(f32, bool)>,
    /// The breadcrumbs drawn last frame.
    pub(crate) crumb_hits: Vec<CrumbHit>,
    /// The breadcrumb bar has the keys: its pane and highlighted crumb.
    pub(crate) crumb_focus: Option<(u8, usize)>,
    /// When a dialog's or the activity log's Copy last copied: its button says "Copied" for [`COPIED_SHOWN`].
    copied: Option<std::time::Instant>,
    copied_clear: Option<gpui::Task<()>>,
    /// The pointer over a blame column; what it is over is found when drawn (it follows scrolling).
    ann_hover: Option<gpui::Point<Pixels>>,
    /// For tests: worktrees Open in New Window was asked for (a real window is not opened).
    #[cfg(feature = "test-support")]
    pub opened_windows: Vec<PathBuf>,
    /// For tests: where Lenz Code is, so Lenz Diff is found beside it.
    #[cfg(feature = "test-support")]
    pub exe: Option<PathBuf>,
    input_state: input_method::InputState,
    csv_ui: csv::Ui,
    terminal_ui: terminal::Ui,
    #[cfg(test)]
    painted_annotations: Vec<String>,
    /// The dirty marks and Git status letters painted on tabs, then on explorer rows, in order.
    #[cfg(test)]
    painted_badges: Vec<&'static str>,
    /// The change-marker letters painted in the gutters, in order, with the colour each was painted in.
    #[cfg(feature = "test-support")]
    painted_markers: Vec<(char, u32)>,
    /// The test run controls painted in the gutters: pane, 0-based line, glyph and colour, in order.
    #[cfg(feature = "test-support")]
    painted_runs: Vec<(u8, usize, char, u32)>,
    /// Breakpoints and the execution point painted: pane, line, glyph and colour.
    #[cfg(feature = "test-support")]
    painted_debug: Vec<(u8, usize, char, u32)>,
    /// The test run control's tooltip as last painted.
    #[cfg(feature = "test-support")]
    painted_run_tip: Option<String>,
    #[cfg(feature = "test-support")]
    painted_marks: Vec<(u8, code_core::index::Mark)>,
    #[cfg(feature = "test-support")]
    painted_inline: Vec<(u8, inline_diagnostics::Annotation)>,
    /// The file-type icons of the open list dialog's rows as last painted (New Scratch File's kinds).
    #[cfg(feature = "test-support")]
    pub painted_modal_icons: Vec<char>,
    /// Each pane's scrollbar as last painted: its thumb (start, size) and the kinds of its marks, top to bottom.
    #[cfg(feature = "test-support")]
    pub painted_scrollbars: Vec<PaintedScrollbar>,
    #[cfg(feature = "test-support")]
    painted_problem_bounds: inline_diagnostics::PaintedUnderlines,
    /// The browsed suggestion's documentation lines as last painted beside the completion list.
    #[cfg(feature = "test-support")]
    painted_completion_doc: Option<Vec<String>>,
    /// The font's advance, measured at each paint.
    char_w: f32,
    /// Window width, from the last paint, for wrapping.
    width: f32,
    dragging: bool,
    /// A drag selection held past the text's top or bottom: the pointer, the rows to scroll per tick (0 inside the
    /// text), the fraction of a row carried to the next tick, and whether the tick is running.
    drag_scroll: (f32, f32, f32, f32),
    drag_ticking: bool,
    /// The pane whose gutter the pointer is over: its fold marks show at full strength.
    gutter_hover: Option<u8>,
    /// Where the pointer rests over a test run control (its tooltip shows beside it).
    run_hover: Option<gpui::Point<Pixels>>,
    /// The line whose breakpoint a click would add or remove (the pointer on its number):
    /// a faint breakpoint shows there, as RubyMine's.
    breakpoint_hover: Option<(u8, usize)>,
    /// Whether the pointer is over a value chip.
    value_hover: bool,
    /// The pointer is over a pane's text (past its gutter) or a Markdown preview: an I-beam.
    text_hover: bool,
    /// A drag is selecting the focused Markdown preview's text.
    preview_drag: bool,
    themes_started: bool,
    pub modal: Option<Modal>,
    double_shift: code_core::navigation::DoubleShift,
    /// macOS's keys: with macOS Word Motion on, Option+Left/Right move by word in the text (Back/Forward stay on
    /// Cmd+[ / Cmd+]). Tests turn it on elsewhere.
    mac_keys: bool,
    /// The last Always Select Opened File ticket acted on.
    follow_seen: u64,
    navigation_drawn: Option<(u64, usize, usize)>,
    /// The anchor of a selection being dragged in the focused text field.
    field_drag: Option<usize>,
    /// A refreshed branch inventory cannot reuse row coordinates from the preceding frame.
    branch_hits_valid: bool,
    /// Popup viewport and fractional wheel steps, independent of the highlighted option.
    modal_scroll: std::cell::Cell<usize>,
    modal_wheel: std::cell::Cell<f32>,
    tools_lines: std::cell::RefCell<Option<tools_page::CutText>>,
    /// Fractional trackpad movement belongs to its pane and tab.
    wheel: [gpui::Point<f32>; 2],
    wheel_tab: [Option<(TabId, u64)>; 2],
    tab_scroll: [f32; 2],
    tab_scroll_max: [f32; 2],
    tab_scroll_seen: [Option<TabId>; 2],
    tab_scroll_manual: [bool; 2],
    modal_seen: std::cell::Cell<Option<(std::mem::Discriminant<Modal>, usize)>>,
    /// The project tree's highlighted row (by path, so arriving files above it do not move it), its first
    /// visible row, whether the next paint brings the highlight into view, whether keys go to it and whether it
    /// is shown.
    pub tree_sel: Option<std::sync::Arc<str>>,
    tree_scroll: usize,
    /// Fractional wheel rows of the tree and of the results, as the text keeps its own.
    tree_wheel: f32,
    results_wheel: f32,
    tree_reveal: bool,
    /// The last explorer-reveal ticket applied, so a created entry is selected once.
    reveal_seen: u64,
    pub tree_focus: bool,
    tree_shown: bool,
    /// What Open in Editor and Compare With started; tests record here instead of starting anything.
    pub launched: Vec<lenz_content::open::Launch>,
    pending_explorer: Option<code_core::workspace::Explorer>,
    /// The sidebar's width from the last paint (0 when hidden).
    sidebar_w: f32,
    /// Keys go to the results panel; its first visible result; its list's top and row count from the last paint.
    pub results_focus: bool,
    log_focus: bool,
    /// By tab, what the window keeps of the canvas it shows.
    #[cfg(feature = "ai")]
    canvases: std::collections::HashMap<TabId, code_core::agent::canvas::page::Page>,
    /// What letters take in the canvases' fonts, and the canvases' colours in the theme.
    #[cfg(feature = "ai")]
    canvas_widths: canvas::Widths,
    /// Of those with states, how each shows and from where it is on its way there.
    #[cfg(feature = "ai")]
    canvas_motions: std::collections::HashMap<TabId, canvas::motion::Motion>,
    #[cfg(feature = "ai")]
    canvas_inks: Option<std::rc::Rc<code_core::agent::canvas::hues::Inks>>,
    /// What the pointer raises on a canvas or in the Walkthrough.
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    agent_hover: Option<Bounds<Pixels>>,
    /// The Walkthrough as last painted; its button that has the keys, while the breadcrumbs have them; and how far which note's
    /// text is scrolled.
    #[cfg(feature = "ai")]
    walk: Option<std::rc::Rc<walk::WalkLayout>>,
    #[cfg(feature = "ai")]
    walk_focus: Option<code_core::session::WalkCommand>,
    #[cfg(feature = "ai")]
    walk_scroll: (Option<(usize, String)>, f32),
    log_scroll: usize,
    results_scroll: usize,
    panel_list_y: f32,
    /// The results list's width: the preview is beside it in a wide window (`f32::MAX` when it is below).
    panel_list_w: f32,
    /// The debug view: which part has the keys, the evaluate line's caret, the second column's scroll, and that
    /// column as last drawn (for clicks).
    debug_focus: debug_panel::DebugFocus,
    debug_eval_cursor: lenz_content::field_edit::Cursor,
    debug_pane_scroll: usize,
    /// The selected variable row the pane last brought into view (a new one is brought in; the wheel keeps its place).
    debug_pane_revealed: Option<usize>,
    /// The wheel's part of a row not yet scrolled (a trackpad sends pixels).
    debug_pane_wheel: f32,
    /// The Evaluate window's answer: its first row shown, the selection last brought into view, and the wheel's rest.
    evaluate_scroll: (usize, Option<usize>, f32),
    /// Where the Debug window's Output tab shows the program's terminal, as last laid out.
    debug_output_area: Option<Bounds<Pixels>>,
    test_panel: test_panel::TestPanel,
    /// The Evaluate window's caret and focus while a row's right-click menu stands over it.
    evaluate_under: Option<(lenz_content::field_edit::Cursor, bool)>,
    debug_pane_drawn: Option<debug_panel::DebugPaneLayout>,
    /// The core's stops-that-ask-for-attention already answered by bringing the window forward.
    attention_seen: u64,
    /// For tests: how many times a stop brought the window forward.
    #[cfg(feature = "test-support")]
    pub raised_for_test: usize,
    panel_list_rows: usize,
    /// Each tab's x range (in both panes' bars), from the last paint.
    pub tab_hits: Vec<(f32, f32, TabId)>,
    /// Each pane's place, from the last paint.
    pub panes: Vec<PaneGeom>,
    /// Panel sizes: the core's remembered ones, changed here while a divider is dragged.
    layout: Layout,
    /// A divider or tab being dragged, and where a dragged tab would land (pane, position).
    pub drag: Option<Drag>,
    /// Where a dragged tab would land: pane, position among its other tabs, and the mark's x.
    pub tab_drop: Option<(u8, usize, f32)>,
    /// The divider under the pointer (its cursor shows it can be dragged).
    hover_divider: Option<Drag>,
    /// While Ctrl (Cmd on macOS) is held over an identifier in a pane's text: that pane and the identifier's
    /// source bytes, drawn as a link that a click follows.
    pub link: Option<(u8, std::ops::Range<usize>)>,
    /// The documentation popup: its layout (kept while the same documentation shows), scroll, and box when drawn.
    pub doc_popup: Option<DocPopup>,
    completion_doc: Option<DocPopup>,
    completion_doc_building: Option<completion::Building>,
    completion_doc_drawn: Option<Bounds<Pixels>>,
    /// The completion popup as last drawn: its box, first shown row and row count, for clicks and tests.
    completion_drawn: Option<(Bounds<Pixels>, usize, usize)>,
    /// The parameter information box, while one is drawn.
    signature_drawn: Option<Bounds<Pixels>>,
    /// The quick-fix list's box, first shown action and row count, as last drawn.
    code_actions_drawn: Option<(Bounds<Pixels>, usize, usize)>,
    /// The name the pointer rests on (tab and range) and the timer that asks for its documentation; the timer
    /// that closes a pointer's popup once the pointer has left it and its name.
    doc_rest: (Option<NameAt>, Option<gpui::Task<()>>),
    doc_grace: Option<gpui::Task<()>>,
    /// The caret (tab and byte) last seen, and the timer that asks for its name's occurrences once it rests.
    caret_rest: (Option<(TabId, usize)>, Option<gpui::Task<()>>),
    caret_seen: Option<(TabId, code_core::text::SnapshotKey, Selection)>,
    caret_shown: bool,
    caret_blink: Option<gpui::Task<()>>,
    /// The window's height, the results panel's top and the split divider (x for columns, y for rows), from the
    /// last paint.
    height: f32,
    pub panel_top: f32,
    split_at: f32,
    /// The toolbar button under the pointer.
    pub nav_hover: Option<CommandId>,
    /// `nav_hover` is a button of the top bar.
    bar_hover: bool,
    modal_hover: Option<Bounds<Pixels>>,
    /// The pane and segment (0 source, 1 preview or table) of the file switch under the pointer.
    preview_hover: Option<(u8, usize)>,
    /// The pointer is over a preview's Copy or an outline heading.
    preview_widget_hover: bool,
    app_menu_hover: bool,
    commands_hover: bool,
    /// The tab under the pointer (it shows its close mark), and the pointer on the tab's menu button.
    tab_hover: Option<TabId>,
    more_hover: bool,
    /// The icon button under the pointer: its name, and where the pointer came onto it.
    bar_tip: Option<(String, gpui::Point<Pixels>)>,
    /// The interface font, measured once.
    ui: lenz_gpui::ui::Ui,
    /// The installed Nerd Font for file icons (looked up once; `Some(None)`: none, shapes are drawn).
    icon_font: Option<Option<gpui::Font>>,
    /// The tree's and tabs' logos drawn so far, at `logo_px` device pixels, and their uploads.
    logos: Logos,
    logo_px: u32,
    logo_uploads: lenz_gpui::image::Uploads,
    /// About's logo texture while About is open.
    pub about_upload: lenz_gpui::image::Uploads,
    /// How a new window's session is configured (tests use disposable directories).
    make_config: std::rc::Rc<dyn Fn(bool) -> Config>,
    /// The image shown: its pixels (weakly: the document owns them), its texture once made off the UI thread, and
    /// its size. Only its texture stays in GPUI's atlas; switching or closing removes the rest.
    image: [Option<Shown>; 2],
    pub uploads: lenz_gpui::image::Uploads,
    /// The Markdown preview each pane shows, if any.
    markdown: [Option<PreviewView>; 2],
    /// The reading style and the palette it was made for.
    reading: Option<(Arc<lenz_content::theme::Palette>, Arc<lenz_gpui::markdown::ReadingStyle>)>,
    /// The code block whose Copy was last pressed (it reads Copied while `copied` is fresh).
    preview_copied: Option<usize>,
    /// The compact style of documentation popups, and the page style it was made from.
    reading_popup: Option<(Arc<lenz_gpui::markdown::ReadingStyle>, Arc<lenz_gpui::markdown::ReadingStyle>)>,
    /// The pane whose find box has the keys (typing goes to its query).
    pub find_focus: Option<u8>,
    /// The keys go to the find box's replacement row rather than its query.
    pub find_replace: bool,
    /// The find box control under the pointer (its tooltip shows), and the one held down, with their panes.
    find_hover: Option<(u8, FindControl)>,
    find_pressed: Option<(u8, FindControl)>,
    /// Each pane's text size (columns, rows) last reported to the core.
    sent_size: [(usize, usize); 2],
    source: source::Cache,
    source_geometry: [Option<SourceGeometry>; 2],
}

/// Identity of the last painted source viewport; pointers cannot reuse old geometry.
struct SourceGeometry {
    font: Font,
    cursor: code_core::projection::Cursor,
    tab: TabId,
    visible: Arc<code_core::folds::Visible>,
    declarations: Option<Arc<lenz_content::highlight::Declarations>>,
    top: (usize, usize),
    column: usize,
    cols: Option<usize>,
    size: Option<(usize, usize)>,
    breadcrumbs: bool,
    split: Option<Split>,
    explorer: bool,
    results: bool,
    sticky: bool,
    annotation_cols: usize,
    layout: Layout,
    viewport: (u32, u32, u32, u32),
}

impl SourceGeometry {
    fn new(view: &code_core::session::View<'_>, reader: &ReaderView) -> Option<Self> {
        if matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending))
            || wanted_image(view).is_some() { return None; }
        let state = reader.session.state();
        Some(Self {
            font: reader.font.clone(), cursor: view.display_start(0)?, tab: view.tab().id(), visible: view.visible(),
            declarations: view.declarations_handle().cloned(),
            top: (view.tab().top_line(), view.tab().top_row()), column: view.tab().column(),
            cols: state.wrap_cols(view.tab()), size: state.text_size(view.tab().pane()),
            breadcrumbs: state.breadcrumbs(), split: state.split(),
            explorer: reader.tree_shown && state.shows_explorer(), results: state.results().is_some(),
            sticky: state.sticky_scroll(), annotation_cols: state.annotation_cols(view.tab()),
            layout: reader.layout, viewport: (reader.width.to_bits(), reader.height.to_bits(), reader.char_w.to_bits(), reader.body_bottom().to_bits()),
        })
    }

    fn matches(&self, view: &code_core::session::View<'_>, reader: &ReaderView) -> bool {
        let state = reader.session.state();
        let declarations_match = match (self.declarations.as_ref(), view.declarations_handle()) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.font == reader.font && self.tab == view.tab().id() && self.cursor.matches(view.snapshot(), view.inlay_hints())
            && Arc::ptr_eq(&self.visible, &view.visible()) && declarations_match
            && self.top == (view.tab().top_line(), view.tab().top_row()) && self.column == view.tab().column()
            && self.cols == state.wrap_cols(view.tab()) && self.size == state.text_size(view.tab().pane())
            && self.breadcrumbs == state.breadcrumbs() && self.split == state.split()
            && self.explorer == (reader.tree_shown && state.shows_explorer()) && self.results == state.results().is_some()
            && self.sticky == state.sticky_scroll() && self.annotation_cols == state.annotation_cols(view.tab())
            && self.layout == reader.layout && self.viewport == (reader.width.to_bits(), reader.height.to_bits(), reader.char_w.to_bits(), reader.body_bottom().to_bits())
            && !matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending))
            && wanted_image(view).is_none()
    }
}

/// Open a window with its own session (its project tabs start with one project, on `path` when given). A failure goes
/// to stderr, and ends an app left with no window.
pub fn open_window(cx: &mut App, make_config: std::rc::Rc<dyn Fn(bool) -> Config>, path: Option<PathBuf>) {
    let opening = open_projects_window(cx, make_config, path);
    cx.spawn(async move |cx| {
        if let Err(e) = opening.await {
            eprintln!("lenz-code: cannot open a window: {e}");
            cx.update(|cx| if cx.windows().is_empty() { cx.quit() });
        }
    })
    .detach();
}
/// Opening windows is asynchronous; tests wait with these.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub use lenz_gpui::testing;
/// Native acceptance tools use the installed production constructor (a project-tab window holding one project);
/// opening does not opt into editing. Returns the window and its project's view.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn open_acceptance_window_for_test(
    cx: &mut App,
    make_config: std::rc::Rc<dyn Fn(bool) -> Config>,
    path: Option<PathBuf>,
) -> gpui::Task<gpui::Result<(gpui::WindowHandle<ProjectsWindow>, gpui::Entity<ReaderView>)>> {
    let opening = open_projects_window(cx, make_config, path);
    cx.spawn(async move |cx| {
        let handle = opening.await?;
        let view = handle.read_with(cx, |host, _| host.active_view().cloned())?.expect("the window holds a project");
        Ok((handle, view))
    })
}
/// Native text input (typing and input methods through `EntityInputHandler`) on the verified backends: Linux X11 and
/// Wayland, and macOS.
fn text_input_supported(compositor: &str) -> bool { cfg!(target_os = "macos") || cfg!(target_os = "linux") && matches!(compositor, "X11" | "Wayland") }


/// Benchmark markers (the `perf-probe` feature only), milliseconds from launch on stderr: when the first frame
/// built with document content (rows, a preview or a picture) is painted (built, not yet presented), and when every
/// file `READER_PROBE_OPEN` names (`:`-separated, opened as kept tabs under `READER_PROBE_ROOT`) has its tab and
/// the active one is shown (inactive tabs release their content by design).
#[cfg(feature = "perf-probe")]
mod probe {
    use std::sync::{OnceLock, atomic::{AtomicBool, Ordering}};
    pub static START: OnceLock<std::time::Instant> = OnceLock::new();
    static READABLE: AtomicBool = AtomicBool::new(false);
    static TABS: AtomicBool = AtomicBool::new(false);
    fn ms() -> f64 {
        START.get().map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0)
    }
    pub fn painted(readable: bool, tabs_ready: bool) {
        if readable && !READABLE.swap(true, Ordering::Relaxed) {
            eprintln!("lenz-code: readable {:.1} ms", ms());
        }
        if tabs_ready && !TABS.swap(true, Ordering::Relaxed) {
            eprintln!("lenz-code: tabs ready {:.1} ms", ms());
        }
    }
    /// Optional bounded native-font diagnostic; TestPlatform does not reproduce native advances.
    pub fn native_widths(window: &gpui::Window, metrics: lenz_gpui::Metrics<'_>) {
        static CHECKED: AtomicBool = AtomicBool::new(false);
        if CHECKED.swap(true, Ordering::Relaxed) || std::env::var_os("READER_PROBE_NATIVE").is_none() { return; }
        for (name, text) in [("hangul-cho-filler", "\u{115f}\u{200b}"), ("hangul-filler", "\u{3164}\u{200b}"), ("halfwidth-filler", "\u{ffa0}\u{200b}"), ("soft-hyphen", "\u{ad}\u{200b}"), ("family", "👨‍👩‍👧‍👦"), ("marks", "a\u{301}\u{301}")] {
            let run = gpui::TextRun { len: text.len(), font: metrics.font.clone(), color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None };
            let pixels = f32::from(window.text_system().shape_line(text.into(), gpui::px(metrics.font_size), &[run], None).width);
            eprintln!("READER_NATIVE_WIDTH_V1 {name} columns={} pixels={pixels}", lenz_content::wrap::width(text));
        }
    }
    pub fn files() -> Vec<std::path::PathBuf> {
        std::env::var_os("READER_PROBE_OPEN").map_or_else(Vec::new, |v| std::env::split_paths(&v).collect())
    }
    /// `READER_PROBE_SCROLL=<seconds>`: scroll one line per frame once readable, recording frame intervals.
    pub fn scroll_seconds() -> Option<f64> {
        std::env::var("READER_PROBE_SCROLL").ok()?.parse().ok()
    }
    /// `READER_PROBE_FOLD=1`: collapse every fold region once they are ready, before scrolling over them.
    pub fn fold() -> bool {
        std::env::var_os("READER_PROBE_FOLD").is_some()
    }
    pub static FOLDED: AtomicBool = AtomicBool::new(false);
    /// `READER_PROBE_WRAP=1`: turn soft wrap on before scrolling.
    pub fn wrap() -> bool {
        std::env::var_os("READER_PROBE_WRAP").is_some()
    }
    pub static WRAPPED: AtomicBool = AtomicBool::new(false);
    /// `READER_PROBE_DECOR=1`: start scrolling only once the active tab has its inlay hints and tokens.
    pub fn decor() -> bool {
        std::env::var_os("READER_PROBE_DECOR").is_some()
    }
    pub static DECORATED: AtomicBool = AtomicBool::new(false);
    /// `READER_PROBE_FIND=<text>`: once readable, find `text` and report when its matches are drawn, then quit.
    pub fn find() -> Option<String> {
        std::env::var("READER_PROBE_FIND").ok()
    }
    pub static FIND_ASKED: OnceLock<std::time::Instant> = OnceLock::new();
    /// Report the find's time once its matches are drawn; whether to quit.
    pub fn found(count: usize) -> bool {
        let Some(asked) = FIND_ASKED.get() else { return false };
        eprintln!("lenz-code: find drawn {:.1} ms after asking, {count} matches", asked.elapsed().as_secs_f64() * 1000.0);
        true
    }
    pub static FRAMES: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());
    /// Record a frame; once `seconds` of frames are in, report their intervals and say to quit.
    pub fn frame(seconds: f64) -> bool {
        let mut frames = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
        frames.push(std::time::Instant::now());
        if frames.len() < 2 || frames[frames.len() - 1].duration_since(frames[0]).as_secs_f64() < seconds {
            return false;
        }
        let mut gaps: Vec<f64> = frames.windows(2).map(|w| w[1].duration_since(w[0]).as_secs_f64() * 1000.0).collect();
        eprintln!("READER_PERF {{\"name\":\"reader/scroll-frame-interval\",\"unit\":\"ms\",\"samples\":{gaps:?}}}");
        gaps.sort_by(f64::total_cmp);
        let p = |q: f64| gaps[((gaps.len() - 1) as f64 * q).round() as usize];
        let over = gaps.iter().filter(|g| **g > 1000.0 / 60.0 * 1.5).count();
        eprintln!("lenz-code: scrolled {} frames in {seconds} s: interval median {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms; {over} over 25 ms (a missed 60 Hz frame)", gaps.len() + 1, p(0.5), p(0.95), p(0.99), p(1.0));
        true
    }
}

/// A host's font preferences (Lenz SQL's) for the view it opens, before it opens it; the first call wins.
pub fn use_fonts(preferences: lenz_content::appearance::FontPreferences) {
    let _ = FONTS.set(preferences);
}

/// Run the reader, opening `path` when given.
pub fn run(path: Option<PathBuf>) {
    let (preferences, notices) = lenz_content::appearance::load();
    let _ = FONTS.set(preferences);
    for notice in notices { eprintln!("lenz-code: {notice}"); }
    #[cfg(feature = "perf-probe")]
    let _ = probe::START.set(std::time::Instant::now());
    // The argument, else the folder the reader was started in (not home or `/`).
    let path = code_core::session::launch_target(path, std::env::current_dir().ok(), lenz_content::dirs::home().map(PathBuf::from));
    gpui_platform::application().run(move |cx: &mut App| {
        open_window(cx, std::rc::Rc::new(Config::from_env), path);
        // Each window is its own session; the reader ends with the last one.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// The Markdown preview a view shows: its layout (shaped off the UI thread; the last one stands in meanwhile),
/// its scroll in pixels and the textures of its visible images.
struct PreviewView {
    tab: TabId,
    doc: std::sync::Weak<lenz_content::markdown::MarkdownDocument>,
    layout: Option<Arc<preview::Layout>>,
    /// What a layout is being shaped for: the preview, the width and the style.
    building: Option<(std::sync::Weak<Preview>, f32, gpui::Task<()>)>,
    top: f32,
    /// The reading line the view was last placed at or reported; when the core's line differs (history, a
    /// result, a refresh), the view moves there.
    line: usize,
    textures: std::collections::HashMap<usize, (std::sync::Weak<lenz_content::image::Pixels>, Option<Arc<gpui::RenderImage>>)>,
    /// A new width and since when: reshaped once it holds for [`SETTLE`] (a resize drag reshapes once).
    resized: Option<(f32, std::time::Instant)>,
    settle: Option<gpui::Task<()>>,
    /// Selected rendered text: anchor and head, bytes of the preview's text (adapter state: layout coordinates).
    selection: Option<(usize, usize)>,
    /// The outline rail's own scroll, once the wheel or its thumb moved it.
    rail: Option<preview::RailScroll>,
    /// While the rail's thumb is dragged: where on the thumb it was taken.
    rail_grab: Option<f32>,
}

/// How long a new width must hold before the preview is reshaped for it, as in Lenz's Preview.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(100);

/// How long the pointer rests on a name before its documentation is asked for, and how long a popup it opened
/// stays after the pointer leaves it and the name.
pub const DOC_REST: std::time::Duration = std::time::Duration::from_millis(600);
pub const DOC_GRACE: std::time::Duration = std::time::Duration::from_millis(300);

/// A name in a tab's document: the tab and the name's range.
type NameAt = (TabId, std::ops::Range<usize>);

/// The documentation popup's layout for one preview, its scroll, and where it was drawn.
/// The window width from which the results preview sits beside the list rather than below it.
const SIDE_PREVIEW_MIN_W: f32 = 900.0;

/// The most suggestions the completion popup shows at once (Page Up/Down moves by this many).
pub const COMPLETION_ROWS: usize = 8;
/// A drawn suggestion: label, detail, selected, unavailable.
type CompletionRow = (String, String, bool, bool);
/// The completion popup's box and rows, and the browsed suggestion's documentation box and lines.
type HighlightedCompletionRow = (CompletionRow, Vec<std::ops::Range<usize>>, Option<&'static str>, bool);
type CompletionFrame = (Bounds<Pixels>, Vec<HighlightedCompletionRow>, Option<(Bounds<Pixels>, Option<Arc<preview::Layout>>, f32)>);
/// The quick-fix list's box, its rows (as completion rows, without detail) and the selected action's reason it is
/// not applied.
type CodeActionFrame = (Bounds<Pixels>, Vec<CompletionRow>, Option<String>);
/// One line of the parameter information box: its text, the byte range drawn as the active parameter, and whether it
/// is secondary (dimmed).
type SignatureLine = (String, Option<std::ops::Range<usize>>, bool);

/// `text` wrapped to `cols` columns, at spaces where it can; at most `max` lines, the last ending in `…` when cut.
fn wrap_text(text: &str, cols: usize, max: usize) -> Vec<String> {
    let cols = cols.max(8);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let mut word = word.to_string();
            while word.chars().count() > cols {
                let head: String = word.chars().take(cols).collect();
                word = word.chars().skip(cols).collect();
                if !line.is_empty() { lines.push(std::mem::take(&mut line)); }
                lines.push(head);
            }
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > cols { lines.push(std::mem::take(&mut line)); }
            if !line.is_empty() { line.push(' '); }
            line.push_str(&word);
        }
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) { lines.pop(); }
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() { last.push('…'); }
    }
    lines
}

pub struct DocPopup {
    layout: Arc<preview::Layout>,
    top: f32,
    bounds: Bounds<Pixels>,
}

pub use lenz_gpui::find::{Control as FindControl, FindBox};

/// The find box's controls that run a command, with it.
fn find_controls() -> [(FindControl, CommandId); 11] {
    [
        (FindControl::Option(FindOption::Case), CommandId::MatchCase),
        (FindControl::Option(FindOption::Word), CommandId::WholeWord),
        (FindControl::Option(FindOption::Regex), CommandId::RegularExpression),
        (FindControl::Previous, CommandId::PreviousMatch),
        (FindControl::Next, CommandId::NextMatch),
        (FindControl::InSelection, CommandId::FindInSelection),
        (FindControl::Close, CommandId::CloseFind),
        (FindControl::PreserveCase, CommandId::PreserveCase),
        (FindControl::Replace, CommandId::ReplaceMatch),
        (FindControl::ReplaceAll, CommandId::ReplaceAll),
        (FindControl::ToggleReplace, CommandId::ToggleReplace),
    ]
}

/// The command a find box control runs (the counter runs none).
fn find_control_command(control: FindControl) -> Option<CommandId> {
    find_controls().into_iter().find(|(c, _)| *c == control).map(|(_, id)| id)
}

/// One pane's place on screen: its tab bar (x range and top), its text area and the rows that fit there.
#[derive(Clone, Copy, Debug)]
pub struct PaneGeom {
    pub pane: u8,
    pub bar: (f32, f32, f32),
    /// The pane's text and its gutter (right of the annotation column).
    pub text: Bounds<Pixels>,
    pub rows: usize,
    /// The blame annotation column's width, left of `text` (0: none).
    pub ann: f32,
    /// The Ruby test run controls' column width, left of the annotation column (0: none; only a tab with tests).
    pub run: f32,
    /// The hierarchy markers' column width, left of the run controls' (0: none; only a tab with markers).
    pub hier: f32,
    /// Whether a click on a line number sets a breakpoint (Ruby files and files with one).
    pub dbg: bool,
    /// The Walkthrough's rail, between the line numbers and the fold marks, part of the gutter (0: none).
    pub rail: f32,
    /// The Walkthrough's notes' column, right of `text` (0: none; the pane is too narrow, or has no Walkthrough).
    pub notes: f32,
    /// The Walkthrough's header, above `text` (0: none).
    pub head: f32,
    /// The scrollbar at the pane's right edge, right of `text` and the notes (zero-sized: none).
    pub bar_strip: Bounds<Pixels>,
}

impl PaneGeom {
    /// What stands left of the pane's lines, in `text`: their numbers, the rail and the fold marks.
    fn gutter(&self) -> f32 { num_w() + self.rail }

    /// Whether `at` is over the pane's lines, the notes beside them or their scrollbar.
    fn over(&self, at: gpui::Point<Pixels>) -> bool {
        self.text.contains(&at) || self.bar_strip.contains(&at) || Bounds { origin: gpui::point(self.text.right(), self.text.origin.y), size: gpui::size(px(self.notes), self.text.size.height) }.contains(&at)
    }

    /// The pane's text geometry.
    fn metrics<'a>(&self, font: &'a Font) -> Metrics<'a> { Metrics { num_w: self.gutter(), ..metrics(font) } }
}

/// What the pointer is dragging: a divider, or a tab (from where it was pressed; `moved` once it travelled).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Explorer,
    Results,
    /// The line between the results list and the preview beside it.
    ResultsList,
    /// The terminal panel's top edge.
    Terminal,
    /// The edge of the agents' panel at a side, pressed `grab` px inside it.
    Agents { grab: f32 },
    Split,
    Annotations { pane: u8, tab: TabId, key: code_core::text::SnapshotKey },
    Tab { id: TabId, x: f32, y: f32, moved: bool },
    /// A pane's scrollbar thumb, held `grab` px below its top; pressed at window `y`, `moved` once it travelled. It
    /// ends once the pane shows another tab or file than `shown`.
    Scrollbar { pane: u8, shown: (TabId, code_core::text::BufferId), grab: f32, y: f32, moved: bool },
    /// The explorer's scrollbar thumb, held `grab` px below its top.
    Tree { grab: f32 },
}

/// The image a view shows.
struct Shown {
    pixels: std::sync::Weak<lenz_content::image::Pixels>,
    texture: Option<Arc<gpui::RenderImage>>,
    size: (u32, u32),
}

impl ReaderView {
    #[cfg(any(not(test), feature = "test-support"))]
    fn start_updates(&self, cx: &mut Context<Self>) {
        let completions = self.session.completions();
        cx.spawn(async move |this, cx| {
            while let Ok(c) = completions.recv().await {
                if this.update(cx, |v, cx| { v.dispatch(c, cx); v.poll(cx) }).is_err() {
                    break;
                }
            }
        })
        .detach();
        let themes = self.session.theme_updates();
        cx.spawn(async move |this, cx| {
            while let Ok(u) = themes.recv().await {
                if this.update(cx, |v, cx| { v.dispatch(Completion::Theme(Box::new(u)), cx); v.poll(cx) }).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Native acceptance uses the production listeners; TestPlatform continues to poll explicitly.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn start_native_updates_for_test(&self, cx: &mut Context<Self>) { self.start_updates(cx); }

    pub fn new(session: Session, path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let (font, notice) = lenz_gpui::pick_mono(cx, fonts().font_family.as_deref());
        let ui = lenz_gpui::ui::Ui::new(cx);
        let mut view = Self { session, ui, test_panel: Default::default(), bar_hover: false, tab_hover: None, more_hover: false, bar_tip: None, frame: None, host_tabs: None, under: 0.0, dock: None, stripe: 0.0, agent_drag: None, start_hover: None, #[cfg(all(test, feature = "test-support"))] start_drawn: Vec::new(), field_native: Default::default(), field_native_target: None, field_native_stale: false, field_native_suppress: None, field_native_notify: 0, popup_fields: Default::default(), find_fields: Default::default(), open_path_request: 0, focus: cx.focus_handle(), font, rows: 0, tree_rows: 0, results_focus: false, log_focus: false, log_scroll: 0, #[cfg(feature = "ai")] canvases: Default::default(), #[cfg(feature = "ai")] canvas_widths: Default::default(), #[cfg(feature = "ai")] canvas_motions: Default::default(), #[cfg(feature = "ai")] canvas_inks: None, agent_hover: None, #[cfg(feature = "ai")] walk: None, #[cfg(feature = "ai")] walk_focus: None, #[cfg(feature = "ai")] walk_scroll: (None, 0.0), debug_focus: Default::default(), debug_eval_cursor: Default::default(), debug_pane_scroll: 0, debug_pane_revealed: None, debug_pane_wheel: 0.0, evaluate_scroll: (0, None, 0.0), debug_output_area: None, evaluate_under: None, debug_pane_drawn: None, attention_seen: 0, #[cfg(feature = "test-support")] raised_for_test: 0, results_scroll: 0, panel_list_y: f32::MAX, panel_list_w: f32::MAX, panel_list_rows: 0, tab_hits: Vec::new(), nav_hover: None, modal_hover: None, preview_hover: None, preview_widget_hover: false, app_menu_hover: false, commands_hover: false, icon_font: None, logos: Default::default(), logo_px: 0, logo_uploads: Default::default(), about_upload: Default::default(), make_config: std::rc::Rc::new(Config::from_env), text_bounds: None, panes: Vec::new(), layout: Layout::default(), drag: None, tab_drop: None, hover_divider: None, link: None, caret_rest: (None, None), caret_seen: None, caret_shown: true, caret_blink: None, doc_popup: None, completion_doc: None, completion_doc_building: None, completion_doc_drawn: None, completion_drawn: None, signature_drawn: None, code_actions_drawn: None, doc_rest: (None, None), doc_grace: None, height: 600.0, panel_top: f32::MAX, split_at: 0.0, char_w: font_size() * 0.6, width: 800.0, dragging: false, drag_scroll: (0.0, 0.0, 0.0, 0.0), drag_ticking: false, gutter_hover: None, text_hover: false, preview_drag: false, themes_started: false, modal: None, double_shift: Default::default(), mac_keys: cfg!(target_os = "macos"), follow_seen: 0, navigation_drawn: None, field_drag: None, branch_hits_valid: false, modal_scroll: Default::default(), modal_wheel: Default::default(), tools_lines: Default::default(), wheel: Default::default(), wheel_tab: [None; 2], tab_scroll: Default::default(), tab_scroll_max: Default::default(), tab_scroll_seen: [None; 2], tab_scroll_manual: [false; 2], modal_seen: Default::default(), tree_sel: None, tree_scroll: 0, tree_wheel: 0.0, results_wheel: 0.0, tree_reveal: false, reveal_seen: 0, tree_focus: false, tree_shown: true, launched: Vec::new(), pending_explorer: None, sidebar_w: 0.0, image: [None, None], uploads: Default::default(), markdown: [None, None], reading: None, reading_popup: None, preview_copied: None, find_focus: None, find_replace: false, find_hover: None, find_pressed: None, sent_size: [(0, 0); 2], source: source::Cache::default(), source_geometry: [None, None], sticky_hits: Vec::new(), value_hits: Vec::new(), start_hits: Vec::new(), marks_drawn: Vec::new(), fold_marks_drawn: Vec::new(), crumb_hits: Vec::new(), crumb_focus: None, copied: None, copied_clear: None, ann_hover: None, #[cfg(feature = "test-support")] opened_windows: Vec::new(), #[cfg(feature = "test-support")] exe: None, input_state: Default::default(), csv_ui: Default::default(), terminal_ui: Default::default(), #[cfg(test)] painted_annotations: Vec::new(), #[cfg(test)] painted_badges: Vec::new(), #[cfg(feature = "test-support")] painted_markers: Vec::new(), #[cfg(feature = "test-support")] painted_inline: Vec::new(), #[cfg(feature = "test-support")] painted_modal_icons: Vec::new(), #[cfg(feature = "test-support")] painted_scrollbars: Vec::new(), #[cfg(feature = "test-support")] painted_problem_bounds: Default::default(), #[cfg(feature = "test-support")] painted_completion_doc: None, run_hover: None, breakpoint_hover: None, value_hover: false, #[cfg(feature = "test-support")] painted_debug: Vec::new(), #[cfg(feature = "test-support")] painted_runs: Vec::new(), #[cfg(feature = "test-support")] painted_run_tip: None, #[cfg(feature = "test-support")] painted_marks: Vec::new() };
        view.layout = view.session.state().layout();
        // macOS: Command is the primary modifier, so labels read Cmd+Opt+L where they read Ctrl+Alt+L elsewhere.
        view.session.set_mac_shortcuts(cfg!(target_os = "macos"));
        view.session.can_animate();
        cx.on_app_quit(|view, cx| {
            view.remember_explorer();
            view.session.dispatch(Command::SaveWorkspace);
            let saved = view.session.workspace_saved();
            cx.background_executor().spawn(async move { let _ = saved.recv(); })
        }).detach();
        if let Some(notice) = notice {
            eprintln!("lenz-code: {notice}");
        }
        // Background results and theme changes enter the session through the same dispatch as commands. The
        // test platform rejects wakeups from other threads, so tests call `poll` themselves (as Lenz's do).
        #[cfg(not(any(test, feature = "test-support")))]
        view.start_updates(cx);
        // A folder opens as the project; a file opens in a tab.
        match path {
            Some(path) if path.is_dir() => view.dispatch(Command::OpenRoot(path), cx),
            Some(path) => view.open(path, cx),
            None => {}
        }
        #[cfg(feature = "perf-probe")]
        {
            if let Some(root) = std::env::var_os("READER_PROBE_ROOT") {
                view.dispatch(Command::OpenRoot(PathBuf::from(root)), cx);
            }
            for file in probe::files() {
                view.dispatch(Command::OpenRetained(file), cx);
            }
        }
        // Recovered work asks before anything else can replace it.
        view.sync_recovery_prompt();
        view
    }

    pub fn with_config(mut self, make_config: std::rc::Rc<dyn Fn(bool) -> Config>) -> Self {
        self.make_config = make_config;
        self
    }

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.dispatch(Command::Open(path), cx);
    }

    /// Open in Editor, or with the system's default app.
    fn open_externally(&mut self, default_app: bool, cx: &mut Context<Self>) {
        match self.session.external_command(&lenz_content::open::Host::current(), lenz_content::appearance::editor().as_deref(), default_app) {
            Ok(command) => self.dispatch(command, cx),
            Err(why) => self.dispatch(Command::Notice(why.into()), cx),
        }
    }

    /// This program, for the apps installed beside it.
    fn exe(&self) -> PathBuf {
        #[cfg(feature = "test-support")]
        if let Some(exe) = &self.exe {
            return exe.clone();
        }
        std::env::current_exe().and_then(std::fs::canonicalize).unwrap_or_default()
    }

    /// Lenz Diff's window comparing `left` with `right`.
    pub fn compare(&mut self, left: &std::path::Path, right: &std::path::Path, cx: &mut Context<Self>) {
        let exe = self.exe();
        let launch = self.session.compare_launch(left, right, &exe, false);
        self.start(launch, Some(code_core::external::COMPARISON_NOTICE.into()), cx);
    }

    /// Starts `launch` detached; a failure, or else `toast`, shows with the core's messages.
    fn start(&mut self, launch: Result<lenz_content::open::Launch, String>, toast: Option<String>, cx: &mut Context<Self>) {
        let message = match launch {
            Err(e) => Some(e),
            Ok(launch) => {
                #[cfg(feature = "test-support")]
                let started = { self.launched.push(launch.clone()); Ok::<(), std::io::Error>(()) };
                #[cfg(not(feature = "test-support"))]
                let started = lenz_content::open::spawn(&launch);
                match started {
                    Err(e) => Some(format!("Cannot start {}: {e}", launch.program)),
                    Ok(()) => toast,
                }
            }
        };
        if let Some(message) = message {
            self.dispatch(Command::Notice(message), cx);
        }
    }

    /// The active tab's horizontal scroll in pixels.
    fn hscroll(&self) -> f32 {
        self.session.state().column() as f32 * self.char_w
    }

    /// A host's window (Lenz SQL's) holding this view among its own content: the view follows the window's
    /// appearance and activation as a project tab does, and closing the window or Quit asks about its unsaved files
    /// before the window goes.
    pub fn host_in(view: &gpui::Entity<Self>, window: &mut Window, cx: &mut App) {
        view.update(cx, |_, cx| {
            cx.observe_window_appearance(window, |v, window, cx| v.dispatch(Command::Theme(ThemeCommand::NativeAppearance(dark(window))), cx)).detach();
            cx.observe_window_activation(window, |v, window, cx| if window.is_window_active() { v.dispatch(Command::Recheck, cx); }).detach();
        });
        close::register(view, window, cx);
        let view = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| view.update(cx, |v, cx| {
            if v.session.closed() { return true; }
            close::request_window(window.window_handle(), cx);
            false
        }).unwrap_or(true));
    }

    fn scroll_to_x(&mut self, x: f32, cx: &mut Context<Self>) {
        let column = (x / self.char_w).round().clamp(0.0, self.max_column() as f32) as usize;
        self.dispatch(Command::ScrollColumn(column), cx);
    }

    pub fn open_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        // A new root's rows replace the old ones: reset what pointed into them.
        self.close_modal(cx);
        self.dispatch(Command::OpenRoot(root), cx);
    }

    /// Activate an explorer row: a directory toggles, a file opens.
    fn activate_row(&mut self, i: usize, retain: bool, cx: &mut Context<Self>) {
        let Some(row) = self.session.state().tree_rows().nth(i).cloned() else { return };
        self.tree_sel = Some(row.path.clone());
        self.remember_explorer();
        self.tree_reveal = true;
        self.dispatch(Command::ActivateTree { path: row.path.clone(), retain }, cx);
        if retain { self.focus_archive_member(&row.path); }
        cx.notify();
    }

    fn tree_len(&self) -> usize {
        self.session.state().tree_rows().count()
    }

    /// The highlighted tree row's index in the current rows (the first row when none is highlighted yet).
    pub fn tree_at(&self) -> usize {
        self.tree_sel.as_ref().and_then(|sel| self.session.state().tree_rows().position(|r| r.path == *sel)).unwrap_or(0)
    }

    fn tree_move(&mut self, to: usize) {
        self.tree_sel = self.session.state().tree_rows().nth(to.min(self.tree_len().saturating_sub(1))).map(|r| r.path.clone());
        self.tree_reveal = true;
        self.remember_explorer();
    }

    /// Selects the rows from the highlighted one (or where the last range began) to row `to`, which takes the highlight.
    fn tree_extend(&mut self, to: usize, cx: &mut Context<Self>) {
        let path = |i: usize| self.session.state().tree_rows().nth(i).map(|r| r.path.clone());
        let (selected, Some(end)) = (path(self.tree_at()), path(to)) else { return };
        self.dispatch(Command::MarkTreeRange { selected, to: end }, cx);
        self.tree_move(to);
    }

    fn theme_ids(&self) -> Vec<(String, String)> {
        std::iter::once(("system".to_string(), "Follow system".to_string()))
            .chain(self.session.theme_entries().iter().map(|e| (e.id.clone(), e.label.clone())))
            .collect()
    }

    /// Registry updates retain the highlighted ID, including when user themes arrive asynchronously.
    fn refresh_theme_entries(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.modal, Some(Modal::Themes { .. })) { return; }
        let entries = self.theme_ids();
        let Some(Modal::Themes { ids, at }) = &mut self.modal else { return };
        let selected = ids.get(*at).map(|(id, _)| id.as_str());
        let next = selected.and_then(|id| entries.iter().position(|(entry, _)| entry == id));
        *at = next.unwrap_or(0);
        *ids = entries;
        if next.is_none() { self.dispatch(Command::PreviewTheme(None), cx); }
    }

    /// Close the open modal and its core search or runtime dialog.
    fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.copied = None;
        self.cancel_field_native();
        self.popup_fields.clear();
        self.modal_seen.set(None);
        self.terminal_ui.path_context = None;
        match self.modal.take() {
            Some(Modal::StatusDetails { kind: Details::Terminal { ticket }, .. }) => self.dispatch(Command::Terminal(code_core::terminal::Command::Confirm { ticket, accept: false }), cx),
            Some(Modal::Navigation { .. }) => { self.navigation_drawn = None; self.dispatch(Command::CloseSearchEverywhere, cx); },
            Some(Modal::ServerRuntime { .. }) => self.dispatch(Command::CloseServerRuntime, cx),
            Some(Modal::Themes { .. }) => self.dispatch(Command::PreviewTheme(None), cx),
            Some(Modal::RunDialog { .. }) => self.dispatch(Command::RunDialog(code_core::session::DialogCommand::Press(code_core::session::DialogButton::Cancel)), cx),
            Some(Modal::Tools { .. }) => self.dispatch(Command::Tools(code_core::session::ToolsCommand::Close), cx),
            Some(Modal::Evaluate { .. }) => self.dispatch(Command::Debug(code_core::session::DebugCommand::CloseEvaluate), cx),
            Some(Modal::StatusDetails { kind: Details::External, .. }) => self.choose_external(code_core::external::Choice::Cancel,cx),
            Some(Modal::StatusDetails { kind: Details::Reconcile, .. }) => self.choose_reconcile(code_core::reconcile::Choice::KeepDraft,cx),
            Some(Modal::StatusDetails { kind: Details::Replace, .. }) => self.choose_replace(code_core::save::ReplaceChoice::Cancel,cx),
            Some(Modal::StatusDetails { kind: Details::OpenProject, .. }) => self.choose_open_project(code_core::projects::OpenChoice::Cancel,cx),
            Some(Modal::StatusDetails { kind: Details::Close, .. }) => self.choose_close(code_core::close::Choice::Cancel,cx),
            Some(Modal::StatusDetails { kind: Details::Recovered, .. }) => self.choose_recovery(code_core::recovery::Choice::Later,cx),
            Some(Modal::StatusDetails { kind: Details::Workspace, .. }) => self.dispatch(Command::CancelWorkspaceEdit, cx),
            Some(Modal::StatusDetails { kind: Details::Change, .. }) => self.dispatch(Command::CloseChange, cx),
            Some(Modal::StatusDetails { kind: Details::Commit, .. }) => self.dispatch(Command::CloseCommit, cx),
            Some(Modal::Branches { .. } | Modal::BranchMenu { .. }) => self.dispatch(Command::CloseBranches, cx),
            Some(Modal::StatusDetails { kind: Details::Checkout, .. }) => self.dispatch(Command::CheckoutChoice(code_core::branches::CheckoutChoice::Cancel), cx),
            // Dismissed (Escape, Enter, a click outside): the folder stays restricted.
            Some(Modal::StatusDetails { kind: Details::Trust, .. }) => self.dispatch(Command::TrustChoice(code_core::session::TrustChoice::StayRestricted), cx),
            _ => {}
        }
        cx.notify();
    }

    /// Apply every background result and theme update that has arrived.
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        let (completions, themes) = (self.session.completions(), self.session.theme_updates());
        loop {
            if let Ok(c) = completions.try_recv() {
                self.dispatch(c, cx);
            } else if let Ok(u) = themes.try_recv() {
                self.dispatch(Completion::Theme(Box::new(u)), cx);
            } else {
                break;
            }
        }
    }

    /// One key or menu step of a panel's size, within the limits its drag keeps: 20 px of explorer, or a twentieth
    /// of the height (results) or the panel (split). A hidden explorer is shown first.
    fn resize_panel(&mut self, panel: code_core::actions::Panel, grow: bool, cx: &mut Context<Self>) {
        use code_core::actions::Panel;
        let step = |now: u32, lo: u32, hi: u32| Some(if grow { now + 50 } else { now.saturating_sub(50) }.clamp(lo, hi));
        match panel {
            Panel::Explorer if !self.tree_shown => { self.tree_shown = true; self.remember_explorer(); cx.notify(); return; }
            Panel::Explorer if self.sidebar_w <= 0.0 => return,
            Panel::Explorer => self.layout.explorer_width = Some((self.sidebar_w + if grow { 20.0 } else { -20.0 }).clamp(120.0, (self.width - 160.0).max(120.0)).round() as u32),
            Panel::Results => {
                let (top, bottom) = (self.body_y(), self.body_bottom());
                let shown = ((bottom - self.panel_top.min(bottom)) / (bottom - top).max(1.0) * 1000.0).round() as u32;
                self.layout.results_permille = step(self.layout.results_permille.unwrap_or(shown), 50, 950);
            }
            Panel::FirstPane => self.layout.split_permille = step(self.layout.split_permille.unwrap_or(500), 100, 900),
            Panel::Terminal => {
                let available = self.terminal_room().1.max(1.0);
                let shown = (self.terminal_height() / available * 1000.0).round() as u32;
                self.layout.terminal_permille = step(self.layout.terminal_permille.unwrap_or(shown), 50, 950);
            }
            Panel::Agents => match self.session.state().agent_step(grow) {
                Some(share) => self.layout.agent_permille = Some(share),
                None => return,
            },
        }
        self.dispatch(Command::SetLayout(self.layout), cx);
    }

    fn remember_explorer(&mut self) {
        if self.pending_explorer.is_some() || self.session.state().project().is_none() { return; }
        let explorer = code_core::workspace::Explorer { visible: self.tree_shown, selected: self.tree_sel.as_ref().map(ToString::to_string), top: self.session.state().tree_rows().nth(self.tree_scroll).map(|r| r.path.to_string()) };
        if self.session.state().explorer() != &explorer { self.session.dispatch(Command::SetExplorer(explorer)); }
    }

    fn sync_workspace(&mut self, previous: u64) {
        if self.session.state().workspace_revision() != previous {
            let explorer = self.session.state().explorer().clone();
            self.tree_shown = explorer.visible; self.tree_sel = None; self.tree_scroll = 0;
            self.tree_focus &= self.tree_shown;
            self.layout = self.session.state().layout();
            self.pending_explorer = Some(explorer);
            self.results_scroll = 0; self.results_focus = false;
        }
        let (Some(explorer), Some(project)) = (&self.pending_explorer, self.session.state().project()) else { return };
        let at = |path: &Option<String>| path.as_ref().and_then(|path| project.rows().iter().position(|r| r.path.as_ref() == path));
        let selected = at(&explorer.selected); let top = at(&explorer.top);
        let done = matches!(project.coverage(), code_core::project::Coverage::Complete(_) | code_core::project::Coverage::Unavailable(_));
        if (explorer.selected.is_none() || selected.is_some() || done) && (explorer.top.is_none() || top.is_some() || done) {
            self.tree_sel = selected.map(|i| project.rows()[i].path.clone());
            self.tree_scroll = top.unwrap_or(0); self.tree_reveal = false;
            self.pending_explorer = None;
        }
    }

    /// For tests: the session itself, to set up a state no real input reaches (a stopped debug session).
    #[cfg(feature = "test-support")]
    pub fn session_mut_for_tests(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Follow the core's decision prompts. Any core dispatch can open or settle one (each finishes by accounting
    /// completed saves), a render-time layout command included, so rendering calls this after its own dispatches.
    fn sync_prompts(&mut self) {
        self.sync_open_project_prompt();
        self.sync_close_prompt();
        self.sync_external_prompt();
        self.sync_replace_prompt();
        self.sync_recovery_prompt();
        self.sync_reconcile_prompt();
        self.sync_terminal_prompt();
    }

    fn metrics(&self) -> Metrics<'_> {
        metrics(&self.font)
    }

    /// The text geometry of pane `pane`, with the gutter it was last drawn with.
    fn pane_metrics(&self, pane: u8) -> Metrics<'_> {
        self.panes.iter().find(|g| g.pane == pane).map_or_else(|| self.metrics(), |g| g.metrics(&self.font))
    }

    /// Runs one of Lenz Code's commands with the view's own bookkeeping (repaint, clipboard, the view state it
    /// moves): how a host (Lenz SQL) drives the session it handed this view.
    pub fn host_dispatch(&mut self, command: Command, cx: &mut Context<Self>) { self.dispatch(command, cx); }

    /// The part of the window a host gives this view: its layout, painted buttons and pointer use it rather than the
    /// whole window. The host draws the top and the status bar, and its own over the last `under` pixels of the frame:
    /// there an agents' panel at a side goes down to the bottom, beside it. Returns where the rest of the view, and so
    /// what the host draws below it, starts and its width.
    pub fn host_frame(&mut self, frame: Bounds<Pixels>, under: f32, window: &Window) -> (f32, f32) {
        (self.frame, self.under) = (Some(frame), under.clamp(0.0, f32::from(frame.size.height)));
        self.host_tabs.get_or_insert(0.0);
        self.measure(window);
        self.place_agents(f32::from(frame.size.width));
        (f32::from(self.origin().x), self.width)
    }

    /// The host's own buttons stand over the last `tabs` pixels of the top row of tabs.
    pub fn host_tabs(&mut self, tabs: f32) { self.host_tabs = Some(tabs); }

    /// The width of the text's cells.
    fn measure(&mut self, window: &Window) {
        let run = gpui::TextRun { len: 10, font: self.font.clone(), color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None };
        let shaped = window.text_system().shape_line("0123456789".into(), px(font_size()), &[run], None);
        self.char_w = (f32::from(shaped.width) / 10.0).max(1.0);
    }

    /// Opens the menu a host's button stands for, at the top left of this view.
    pub fn host_menu(&mut self, cx: &mut Context<Self>) {
        if self.modal.is_none() { self.modal = Some(Modal::AppMenu { at: 0 }); cx.notify(); }
    }

    /// Where a host's page goes that stands in place of a file's text: `pane` under its tabs, in the window's
    /// coordinates, as this frame lays it out. Read it once this view is laid out.
    pub fn host_page(&self, pane: u8) -> Bounds<Pixels> {
        let Some(g) = self.panes.iter().find(|g| g.pane == pane).or(self.panes.first()) else { return Bounds::default() };
        let (left, right, bar) = g.bar;
        let top = bar + tabs_h();
        let upper = g.pane == 0 && self.panes.len() == 2 && self.session.state().split() == Some(Split::Rows);
        let bottom = if upper { self.split_at } else { self.panel_top.min(self.body_bottom()) };
        Bounds { origin: self.origin() + gpui::point(px(left), px(top)), size: gpui::size(px((right - left).max(0.0)), px((bottom - top).max(0.0))) }
    }

    /// The command a key runs in this view's keymap.
    pub fn host_key(&self, ev: &KeyDownEvent) -> Option<CommandId> { self.key_command(ev) }

    /// What this view's status bar would say: its message, the caret's place and the room that place keeps.
    pub fn host_status(&self) -> (String, String, f32) { (self.session.status_message(), code_core::chrome::position_label(&self.session.status_position()), self.position_room()) }

    fn dispatch(&mut self, input: impl Into<code_core::session::Input>, cx: &mut Context<Self>) {
        let terminal_before = (self.session.state().terminal().focused(), self.session.state().terminal().active().map(|t| t.id()));
        let before = self.session.state().results().map(|r| r.id());
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        let selected = (self.session.state().active().map(|t| t.id()), self.session.state().selection());
        let input: code_core::session::Input = input.into();
        if matches!(&input, code_core::session::Input::Command(Command::OpenBranches | Command::OpenWorktrees | Command::OpenRevisions | Command::CompareBranchWith(_))) { self.branch_hits_valid = false; }
        #[cfg(feature = "perf-probe")]
        let (started, kind) = (std::time::Instant::now(), input.kind());
        let theme_update = matches!(&input, code_core::session::Input::Command(Command::Theme(_)) | code_core::session::Input::Completion(Completion::Theme(_)));
        if matches!(&input, code_core::session::Input::Command(Command::OpenRoot(_))) { self.remember_explorer(); }
        let workspace = self.session.state().workspace_revision();
        let tree_revision = self.session.state().tree_revision();
        let archive_parent = if matches!(&input, code_core::session::Input::Completion(Completion::ArchiveListed(_))) {
            self.tree_sel.as_ref().and_then(|path| self.session.state().archive_tree().parent(path).map(|parent| (path.clone(), parent)))
        } else { None };
        let library_read = matches!(&input, code_core::session::Input::Completion(Completion::LibraryRead { .. }));
        let branch_completion = matches!(&input, code_core::session::Input::Completion(Completion::Branches { .. }));
        let branch_selection = if branch_completion {
            match &self.modal {
                Some(Modal::Branches { query, at }) => self.session.state().branch_rows(query).into_iter().nth(*at).map(|row| (Some(row.section), row.target)),
                Some(Modal::BranchMenu { target, query, row, .. }) => {
                    let section = self.session.state().branch_rows(query).into_iter().nth(*row).filter(|row| &row.target == target).map(|row| row.section);
                    Some((section, target.clone()))
                },
                _ => None,
            }
        } else { None };
        let mut effect = self.session.dispatch(input);
        if branch_completion && effect.repaint { self.branch_hits_valid = false; self.modal_seen.set(None); }
        if let Some((section, target)) = branch_selection.filter(|_| effect.repaint) {
            let query = match &self.modal { Some(Modal::Branches { query, .. } | Modal::BranchMenu { query, .. }) => Some(query), _ => None };
            let selected = query.and_then(|query| {
                let rows = self.session.state().branch_rows(query);
                rows.iter().position(|row| Some(row.section) == section && row.target == target)
                    .or_else(|| rows.iter().position(|row| row.target == target))
            });
            match &mut self.modal {
                Some(Modal::Branches { at, .. }) => *at = selected.unwrap_or(0),
                Some(Modal::BranchMenu { row, .. }) => *row = selected.unwrap_or(0),
                _ => {},
            }
        }
        if terminal_before != (self.session.state().terminal().focused(), self.session.state().terminal().active().map(|t| t.id())) {
            self.cancel_input(true, cx);
            self.terminal_ui.marked = None;
            self.terminal_ui.suppress_commit = None;
            self.terminal_ui.wheel = 0.0;
            self.terminal_ui.mouse_capture = None;
            if self.session.state().terminal().focused() {
                self.tree_focus = false; self.results_focus = false; self.log_focus = false;
                self.find_focus = None; self.crumb_focus = None;
            }
        }
        // What the core changes itself; the next divider's drag must not bring the old one back.
        let layout = self.session.state().layout();
        (self.layout.annotation_width, self.layout.agent_side) = (layout.annotation_width, layout.agent_side);
        if let Some(ticket) = self.session.external_ready() {
            let delivery = self.session.dispatch(Command::TakeExternal { ticket });
            effect.repaint |= delivery.repaint;
            effect.external = delivery.external.or(effect.external);
        }
        if matches!(self.modal, Some(Modal::Navigation { .. })) && self.session.state().navigation().is_none() {
            self.modal = None;
            self.navigation_drawn = None;
            self.modal_seen.set(None);
            self.tree_focus = false;
            self.results_focus = false;
        }
        if theme_update { self.refresh_theme_entries(cx); }
        self.sync_workspace(workspace);
        if self.session.state().tree_revision() != tree_revision {
            self.pending_explorer = None;
            self.tree_shown = true;
            self.tree_sel = self.session.state().active_in_tree();
            self.tree_reveal = true;
            if !self.session.state().shows_explorer() { self.tree_focus = false; }
        } else if library_read && self.tree_sel == self.session.state().active_in_tree() {
            self.tree_reveal = true;
        }
        // Always Select Opened File: the active file's row is selected and scrolled to; a hidden explorer stays hidden.
        if let Some((path, ticket)) = self.session.state().tree_follow()
            && ticket > self.follow_seen {
            self.follow_seen = ticket;
            if let Some(i) = self.session.state().tree_rows().position(|r| r.path == path) {
                self.tree_sel = Some(path);
                self.tree_reveal = true;
                self.tree_scroll = self.tree_scroll.min(i);
            }
        }
        // A completed listing removes its Loading/retry row; keep selection in that archive.
        if let Some((selected, parent)) = archive_parent
            && !self.session.state().tree_rows().any(|row| row.path == selected)
            && self.session.state().tree_rows().any(|row| row.path == parent) {
            self.tree_sel = Some(parent);
            self.tree_reveal = true;
        }
        // The session says which explorer row to show and select.
        if let Some((path, ticket)) = self.session.state().tree_reveal()
            && ticket > self.reveal_seen {
            self.reveal_seen = ticket;
            let index = self.session.state().tree_rows().position(|r| r.path == path);
            if let Some(i) = index {
                self.reveal_archive_browser(&path);
                self.tree_sel = Some(path);
                self.tree_shown = true;
                self.tree_reveal = true;
                self.tree_scroll = self.tree_scroll.min(i);
            }
        }
        #[cfg(feature = "perf-probe")]
        if started.elapsed().as_millis() >= 30 {
            eprintln!("lenz-code: slow dispatch {kind} {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
        }
        // Definition candidates or a peek arrived: keys go to them, as for any result list the user asked for.
        if let Some(r) = self.session.state().results().filter(|r| Some(r.id()) != before)
            && matches!(r.results_kind(), code_core::search::ResultsKind::Definitions | code_core::search::ResultsKind::Implementations | code_core::search::ResultsKind::Supers | code_core::search::ResultsKind::Subclasses | code_core::search::ResultsKind::Overrides | code_core::search::ResultsKind::TypeDefinitions | code_core::search::ResultsKind::Peek | code_core::search::ResultsKind::Hierarchy)
        {
            self.results_focus = true;
            self.tree_focus = false;
            self.results_scroll = 0;
        }
        if let Some(text) = effect.copy {
            if effect.copy_ticket.is_none_or(|ticket| self.session.clipboard_text_current(ticket)) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            if let Some(ticket) = effect.copy_ticket { self.dispatch(Command::ClipboardTextPublished(ticket), cx); }
        }
        if let Some(plan) = effect.external { self.start(Ok(plan.launch),plan.toast,cx); }
        // Open Lenz Diff on Test Value Mismatch: a run asked for its first mismatch.
        if self.session.test_difference_pending() {
            let exe = self.exe();
            if let Some(launch) = self.session.take_test_difference(&exe, false) { self.start(launch, Some(code_core::external::COMPARISON_NOTICE.into()), cx); }
        }
        // Linux: a new text selection becomes the primary selection (pasted elsewhere with the middle button); showing
        // another tab or pane with its own selection is not a new one.
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if self.session.state().active().map(|t| t.id()) == selected.0
            && self.session.state().selection() != selected.1
            && let Some(text) = self.session.state().selected_text()
        {
            cx.write_to_primary(ClipboardItem::new_string(text.to_owned()));
        }
        // The core's commit popup opens, follows and closes its dialog.
        // The core's Run/Debug Configurations dialog opens and closes this one.
        self.sync_run_dialog();
        self.sync_tools_page();
        self.sync_evaluate_window();
        // The core's Git Branches popup opens and closes its list.
        match (self.session.state().branches().is_some(), &self.modal) {
            (true, None) => self.modal = Some(Modal::Branches { query: String::new(), at: 0 }),
            (false, Some(Modal::Branches { .. } | Modal::BranchMenu { .. })) => self.modal = None,
            _ => {}
        }
        // So do the checkout-problem dialog's.
        for (kind, title, now) in [(Details::Workspace, "Edit Preview", self.session.workspace_preview().map(|p| p.text())), (Details::Change, "Marked change", self.session.inspected_change_text()), (Details::Commit, "Commit", self.session.commit_text()), (Details::Checkout, "Checkout", self.session.checkout_text()), (Details::Trust, code_core::session::TRUST_TITLE, self.session.trust_text())] {
            match (now, &mut self.modal) {
                (Some(t), Some(Modal::StatusDetails { kind: k, text, .. })) if *k == kind => *text = t,
                (None, Some(Modal::StatusDetails { kind: k, .. })) if *k == kind => {
                    if kind == Details::Workspace { self.results_focus = false; self.tree_focus = false; }
                    self.modal = None;
                },
                (Some(text), None) => {
                    self.modal_scroll.set(0);
                    self.modal = Some(Modal::StatusDetails { title, text, logo: None, kind });
                }
                _ => {}
            }
        }
        self.sync_prompts();
        // A project chosen for a new project tab: the window's host opens it.
        if let Some(root) = self.session.take_project_tab_request() { cx.emit(ProjectRequest::OpenFolder(root)); }
        self.invalidate_input_source(cx);
        close::schedule(cx);
        if effect.repaint {
            cx.notify();
        }
        self.rest_caret(cx);
    }

    fn reset_caret_blink(&mut self) {
        self.caret_blink = None;
        self.caret_seen = None;
        self.caret_shown = true;
    }

    fn sync_caret_blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        let target = (window.is_window_active() && self.focus.is_focused(window) && self.modal.is_none() && !self.session.state().terminal().focused() && !self.csv_active()
            && !self.log_focus && !self.tree_focus && !self.results_focus && self.find_focus.is_none() && self.crumb_focus.is_none()
            && self.input_state.capture.is_none()).then(|| {
                let state = self.session.state();
                let tab = state.active()?;
                let view = state.presentation_view(tab.id())?;
                if matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return None; }
                Some((tab.id(), view.snapshot().key(), tab.selection()?))
            }).flatten();
        if target.is_none() { self.reset_caret_blink(); return; }
        if target == self.caret_seen && self.caret_blink.is_some() { return; }
        self.reset_caret_blink();
        self.caret_seen = target;
        self.caret_blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                if this.update(cx, |v, cx| { v.caret_shown = !v.caret_shown; cx.notify(); }).is_err() { break; }
            }
        }));
    }

    /// When the caret moved, ask for its name's occurrences once it has rested there.
    fn rest_caret(&mut self, cx: &mut Context<Self>) {
        if self.input_state.capture.is_some() || self.session.state().terminal().focused() { self.caret_rest = (None, None); return; }
        let state = self.session.state();
        let caret = state.active().map(|t| t.id()).zip(state.selection().map(|s| s.head));
        if caret == self.caret_rest.0 {
            return;
        }
        self.caret_rest = (caret, None);
        if caret.is_some() {
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(code_core::session::HIGHLIGHT_REST).await;
                let _ = this.update(cx, |v, cx| v.dispatch(Command::HighlightAt, cx));
            });
            self.caret_rest.1 = Some(task);
        }
    }

    /// Run a catalog command, unless it is disabled now. Every [`CommandId`] is handled here.
    /// Say "Copied" on the Copy button just used, then go back to "Copy".
    pub(crate) fn mark_copied(&mut self, cx: &mut Context<Self>) {
        self.copied = Some(std::time::Instant::now());
        self.copied_clear = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_SHOWN).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
        cx.notify();
    }

    /// `label`, or "Copied" for a Copy button that just copied.
    pub(crate) fn copy_label(&self, label: &'static str) -> &'static str {
        let fresh = self.copied.is_some_and(|t| t.elapsed() < COPIED_SHOWN);
        if fresh && matches!(label, "Copy" | "Copy Revision") { "Copied" } else { label }
    }

    pub fn run(&mut self, id: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        // A command the host hides runs from no button, key or menu either.
        if self.session.state().hidden(id) { return; }
        #[cfg(feature = "ai")]
        self.canvas_rest();
        if matches!(id, CommandId::CopyRevision | CommandId::CopyActivityLog | CommandId::CopyServerDetails) && self.session.disabled(id).is_none() {
            self.run_command(id, window, cx);
            return self.mark_copied(cx);
        }
        self.run_command(id, window, cx);
        // Show Debugger hands the keys to its evaluate line, ready to type.
        if id == CommandId::ShowDebugger && self.debug_panel_shown() { self.focus_debug_evaluate(cx); }
    }

    /// Says whether the Debug window has the keys: Stop and Rerun then mean the program it shows.
    fn say_debug_keys(&mut self) {
        let on = self.results_focus && self.debug_panel_shown();
        self.session.set_debug_keys(on);
    }

    fn run_command(&mut self, id: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        self.say_debug_keys();
        // Copy (its keys, the Edit menu) copies the selected variable's value while a variables list has the keys.
        let id = if id == CommandId::Copy && self.debug_value_has_keys() { CommandId::CopyDebugValue } else { id };
        if id == CommandId::PasteTerminalPath && let Some(command) = self.terminal_ui.path_context.take() {
            if self.session.disabled(id).is_none() {
                match command { Ok(command) => self.dispatch(command, cx), Err(why) => self.dispatch(Command::Notice(why), cx) }
            }
            return;
        }
        self.terminal_ui.path_context = None;
        if id == CommandId::ToggleActivityLog {
            self.log_focus = !self.session.state().activity_log_shown();
            self.log_scroll = 0;
        }
        if id == CommandId::CsvTable && self.session.disabled(id).is_none() {
            self.find_focus = None; self.results_focus = false; self.tree_focus = false; self.crumb_focus = None;
            self.csv_ui.selected = None; self.csv_ui.marked = None;
            self.cancel_input(true, cx);
        }
        // A create acts on the explorer's highlighted row, which only this adapter knows (the first row is drawn
        // highlighted before anything is picked, as in the terminal).
        if id.targets_explorer() {
            if self.tree_sel.is_none() {
                self.tree_sel = self.session.state().tree_rows().nth(self.tree_at()).map(|r| r.path.clone());
            }
            self.remember_explorer();
        }
        match self.session.action(id) {
            CatalogAction::Disabled(_) => {},
            CatalogAction::Command(command) => {
                // Rendered Markdown selection belongs to the pixel layout.
                if id == CommandId::SelectAll && self.focused_markdown().is_some_and(|m| m.layout.is_some()) {
                    let len = self.focused_markdown().and_then(|m| m.layout.as_ref()).map_or(0, |l| l.preview.doc.text.len());
                    self.select_preview(Some((0, len)), cx);
                    return;
                }
                if id == CommandId::Copy && self.focused_markdown().is_some() {
                    self.dispatch(Command::CopyText(self.preview_text().unwrap_or_default()), cx);
                    return;
                }
                if matches!(id, CommandId::Outline | CommandId::FileSymbols | CommandId::RerunSearch | CommandId::ShowProblems | CommandId::CheckProjectSyntax) {
                    self.results_scroll = 0;
                }
                if id == CommandId::CloseResults {
                    self.results_focus = false;
                }
                self.dispatch(command, cx);
                match id {
                    #[cfg(feature = "ai")]
                    CommandId::OpenCanvasCode => self.leave_panels(cx),
                    // Shown results take the keys; hidden ones give them back to the text.
                    CommandId::Outline | CommandId::ShowProblems | CommandId::CheckProjectSyntax | CommandId::ToggleResults => {
                        self.results_focus = self.session.state().results().is_some();
                        self.tree_focus &= !self.results_focus;
                    }
                    // Another list, or another result of this one: its selected row comes into view.
                    CommandId::PreviousResults | CommandId::NextResults | CommandId::NextResult | CommandId::PreviousResult => {
                        if matches!(id, CommandId::PreviousResults | CommandId::NextResults) { self.results_scroll = 0; }
                        if let Some(i) = self.session.state().results().and_then(|r| r.selected()) { self.reveal_result(i); }
                    }
                    CommandId::LocateFile => {
                        self.tree_sel = self.session.state().active_in_tree();
                        self.tree_reveal = true;
                        self.tree_shown = true;
                        self.tree_focus = true;
                        self.results_focus = false;
                        cx.notify();
                    }
                    _ => {},
                }
            }
            CatalogAction::Interface(action) => match action {
                InterfaceAction::Resize { panel, grow } => self.resize_panel(panel, grow, cx),
                InterfaceAction::StartAgent | InterfaceAction::MoveAgentPanel => {
                    let (of, entries) = if action == InterfaceAction::StartAgent { (CommandId::StartAgent, self.session.agent_menu()) } else { (CommandId::MoveAgentPanel, self.session.agent_side_menu()) };
                    let button = self.terminal_layout(code_core::terminal::Panel::Agents).and_then(|l| l.buttons.into_iter().find(|(b, id, _)| *id == of && b.size.width > px(0.0)));
                    let at = button.map_or(gpui::point(px(self.width / 3.0), px(self.height / 3.0)), |(b, ..)| b.bottom_left());
                    self.modal = Some(Modal::Context { entries, at: 0, x: at.x.into(), y: at.y.into(), scroll: 0.0 });
                }
                InterfaceAction::RenameTerminal(id) => {
                    if let Some(tab) = self.session.state().terminal().tabs().iter().find(|tab| tab.id() == id) {
                        self.modal_scroll.set(0);
                        self.modal = Some(Modal::RenameTerminal { id, input: tab.label().into(), selected: true, error: None });
                    }
                }
                InterfaceAction::CreateTest => {
                    let input = self.session.create_test_proposal().map(|(path, _)| path).unwrap_or_default();
                    self.modal_scroll.set(0);
                    self.modal = Some(Modal::CreateTest { input, selected: false, error: None });
                }
                InterfaceAction::PasteTerminalPath => {
                    let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: true, multiple: true, prompt: Some("Insert Path into Terminal".into()) });
                    let terminal = self.session.state().terminal().active().map(|t| t.id());
                    cx.spawn_in(window, async move |this,cx| {
                        if let Ok(Ok(Some(paths))) = answer.await {
                            let _ = this.update(cx, |v,cx| {
                                if terminal == v.session.state().terminal().active().map(|t| t.id()) && v.modal.is_none() {
                                    v.dispatch(Command::Terminal(code_core::terminal::Command::Paths(paths)),cx);
                                }
                            });
                        }
                    }).detach();
                }
                InterfaceAction::SaveAs => self.prompt_save_as(window, cx),
                InterfaceAction::NewScratch => self.prompt_new_scratch(window, cx),
                InterfaceAction::ScratchFiles => self.prompt_scratch_files(window, cx),
                InterfaceAction::Open => self.prompt_open_path(code_core::open_path::Kind::File, window, cx),
                InterfaceAction::OpenFolder => self.prompt_open_path(code_core::open_path::Kind::Folder, window, cx),
                InterfaceAction::Project(project) => match project {
                    code_core::projects::Action::OpenFolder => {
                        let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open Folder in New Project Tab".into()) });
                        cx.spawn_in(window, async move |this, cx| {
                            if let Ok(Ok(Some(paths))) = answer.await
                                && let Some(path) = paths.into_iter().next()
                            {
                                let _ = this.update(cx, |_, cx| cx.emit(ProjectRequest::OpenFolder(path)));
                            }
                        })
                        .detach();
                    }
                    code_core::projects::Action::Close => close::request(self.session.id(), false, cx),
                    code_core::projects::Action::New | code_core::projects::Action::Next | code_core::projects::Action::Previous | code_core::projects::Action::ToggleSideBySide => cx.emit(ProjectRequest::Action(project)),
                },
                InterfaceAction::LanguageServer => {
                    self.dispatch(Command::CloseDocumentation, cx);
                    self.modal = Some(Modal::LanguageServer { at: self.session.language_server_initial_action() });
                    cx.notify();
                }
                InterfaceAction::Keymap => {
                    self.dispatch(Command::CloseDocumentation, cx);
                    self.modal = Some(Modal::Keymap { at: 0, capture: false });
                    cx.notify();
                }
                InterfaceAction::ServerDetails | InterfaceAction::StatusDetails | InterfaceAction::EditingPreferences | InterfaceAction::SqlDialect | InterfaceAction::Problems => {
                    self.dispatch(Command::CloseDocumentation, cx);
                    self.modal_scroll.set(0);
                    let (title, text) = match action {
                        InterfaceAction::ServerDetails => ("Server details", self.session.language_server_details()),
                        InterfaceAction::EditingPreferences => ("Editing preferences", self.session.editing_preferences_details()),
                        InterfaceAction::SqlDialect => ("SQL dialect", self.session.sql_dialect_details()),
                        InterfaceAction::Problems => ("Problems", self.session.problems_details()),
                        _ => ("Status details", self.session.status_details()),
                    };
                    self.modal = Some(Modal::StatusDetails { title, text, logo: None, kind: if action == InterfaceAction::SqlDialect { Details::Sql } else { Details::Text } });
                    cx.notify();
                }
                InterfaceAction::GoToCanvas => {
                    #[cfg(feature = "ai")]
                    self.show_result(cx);
                }
                InterfaceAction::About => {
                    self.dispatch(Command::CloseDocumentation, cx);
                    self.modal_scroll.set(0);
                    // The small checked-in PNG is decoded only now; no filesystem reads.
                    let logo = lenz_content::image::decode(lenz_content::about::LOGO_PNG, lenz_content::image::Format::Png)
                        .ok()
                        .map(|d| AboutLogo(lenz_gpui::image::texture(d.pixels)));
                    self.modal = Some(Modal::StatusDetails { title: code_core::chrome::ABOUT_TITLE, text: code_core::chrome::about(), logo, kind: Details::Text });
                    cx.notify();
                }
                InterfaceAction::OpenInEditor => self.open_externally(false, cx),
                InterfaceAction::OpenWithDefaultApp => self.open_externally(true, cx),
                InterfaceAction::NewBranch => self.modal = Some(Modal::NewBranch { from: None, name: String::new(), checkout: true, error: None }),
                InterfaceAction::Create(kind) => match self.session.create_target() {
                    Some(dir) => self.modal = Some(Modal::Create { kind, dir, name: String::new(), error: None }),
                    None => self.dispatch(Command::Notice("No folder is open".into()), cx),
                },
                InterfaceAction::PasteExplorerEntry => match self.session.paste_entry_request() {
                    Ok(request) if request.several() => self.dispatch(Command::PasteExplorerEntry { request, name: String::new() }, cx),
                    Ok(request) => self.modal = Some(Modal::PasteEntry { name: self.session.paste_entry_start(&request), request, selected: true, error: None }),
                    Err(why) => self.dispatch(Command::Notice(why.into()), cx),
                },
                InterfaceAction::ExplorerHistory => {
                    let launch = self.session.explorer_history_launch(&self.exe(), false);
                    self.start(launch, None, cx);
                },
                InterfaceAction::Relocate(kind) => match Some(self.session.explorer_targets()).filter(|from| !from.is_empty()) {
                    Some(from) => self.modal = Some(Modal::Relocate { kind, input: self.session.relocate_start(kind, &from), from, error: None }),
                    None => self.dispatch(Command::Notice("Highlight a file or folder in the explorer".into()), cx),
                },
                InterfaceAction::ConfirmDelete(removal) => match Some(self.session.explorer_targets()).filter(|from| !from.is_empty()) {
                    Some(from) => self.modal = Some(Modal::ConfirmDelete { error: self.session.delete_refusal(removal, &from), removal, from }),
                    None => self.dispatch(Command::Notice("Highlight a file or folder in the explorer".into()), cx),
                },
                InterfaceAction::CheckoutRevision => self.modal = Some(Modal::Revision { input: String::new(), error: None }),
                InterfaceAction::CompareWithBase => self.git_diff(&code_core::branches::GitDiff::BaseBranch, cx),
                InterfaceAction::CompareSelected => {
                    let exe = self.exe();
                    let launch = self.session.compare_selected_launch(&exe, false);
                    self.start(launch, Some(code_core::external::COMPARISON_NOTICE.into()), cx);
                }
                InterfaceAction::ShowTestDifference => {
                    let exe = self.exe();
                    let launch = self.session.test_difference_launch(&exe, false);
                    self.start(launch, Some(code_core::external::COMPARISON_NOTICE.into()), cx);
                }
                InterfaceAction::ShowLocalChanges => self.git_diff(&code_core::branches::GitDiff::LocalChanges, cx),
                InterfaceAction::ShowBranchChanges => self.git_diff(&code_core::branches::GitDiff::BranchChanges(None), cx),
                InterfaceAction::ResolveConflicts => {
                    let exe = self.exe();
                    let launch = self.session.merge_launch(&exe, false);
                    self.start(launch, None, cx);
                }
                InterfaceAction::ShowCommitDiff => {
                    let exe = self.exe();
                    let launch = self.session.commit_diff_launch(&exe, false);
                    self.dispatch(Command::CloseCommit, cx);
                    self.start(launch, None, cx);
                }
                InterfaceAction::Paste => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) { self.dispatch(Command::Paste(text), cx); }
                }
                InterfaceAction::CompareWith => {
                    let row = self.tree_focus.then(|| self.tree_sel.clone()).flatten();
                    match self.session.compare_source(row.as_deref()) {
                        Err(why) => self.dispatch(Command::Notice(why.into()), cx),
                        Ok(left) => {
                            // A folder compares with a folder, a file with a file.
                            let dir = left.is_dir();
                            let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: !dir, directories: dir, multiple: false, prompt: Some(CommandId::CompareWith.label().into()) });
                            cx.spawn_in(window, async move |this, cx| {
                                if let Ok(Ok(Some(paths))) = answer.await
                                    && let Some(right) = paths.into_iter().next()
                                {
                                    let _ = this.update(cx, |v, cx| v.compare(&left, &right, cx));
                                }
                            })
                            .detach();
                        }
                    }
                }
                InterfaceAction::OpenRecent => {
                    self.modal = Some(Modal::Recent { query: String::new(), at: 0 });
                    // The branches may have moved since they were read.
                    self.dispatch(Command::RefreshRecentBranches, cx);
                    cx.notify();
                }
                InterfaceAction::FindFile => self.open_navigation(code_core::navigation::Scope::Files, cx),
                InterfaceAction::SearchEverywhere => self.open_navigation(code_core::navigation::Scope::All, cx),
                InterfaceAction::FindSymbol => self.open_navigation(code_core::navigation::Scope::Symbols, cx),
                InterfaceAction::FindAction => self.open_navigation(code_core::navigation::Scope::Actions, cx),
                InterfaceAction::FindDeclarations | InterfaceAction::Symbols => {
                    self.modal = Some(Modal::Declarations { query: String::new(), semantic: id == CommandId::Symbols });
                    cx.notify();
                }
                InterfaceAction::ToggleExplorer => {
                    self.tree_shown = !self.tree_shown;
                    self.remember_explorer();
                    self.tree_focus &= self.tree_shown;
                    cx.notify();
                }
                InterfaceAction::FocusBreadcrumbs => {
                    #[cfg(feature = "ai")]
                    { self.walk_focus = None; }
                    self.crumb_focus = self.last_crumb(self.session.state().focused_pane());
                    cx.notify();
                }
                InterfaceAction::GoToLine => {
                    self.modal = Some(Modal::GoTo { input: String::new(), error: None });
                    cx.notify();
                }
                InterfaceAction::WorkspaceInput { rename } => {
                    let input = if rename { self.session.find_seed() } else { self.session.replace_text().to_owned() };
                    self.modal = Some(Modal::WorkspaceInput { rename, selected: !input.is_empty(), input, error: None }); cx.notify();
                }
                InterfaceAction::SearchProject => {
                    let results = self.session.state().results();
                    let (query, files) = (results.map(|r| r.query().to_owned()).unwrap_or_default(), results.map(|r| r.pattern().to_owned()).unwrap_or_default());
                    self.modal = Some(Modal::Search { selected: !query.is_empty(), query, files, in_files: false, project: true, caret: None });
                    cx.notify();
                }
                InterfaceAction::FindInFile => {
                    self.find_focus = Some(self.session.state().focused_pane());
                    self.find_replace = false;
                    self.results_focus = false;
                    self.tree_focus = false;
                    self.dispatch(Command::OpenFind { replace: false }, cx);
                    self.find_query_cursor(true, cx);
                }
                // F6 in the find box: the text takes the keys; the box and its matches stay.
                InterfaceAction::FindToEditor => {
                    self.find_focus = None;
                    self.find_replace = false;
                    cx.notify();
                }
                // Ctrl+H: find with the replace row shown and given the keys; again from that row, the row closes.
                InterfaceAction::ToggleReplace => {
                    let pane = self.session.state().focused_pane();
                    let open = self.session.state().active().and_then(|t| t.find()).is_some();
                    self.results_focus = false;
                    self.tree_focus = false;
                    if open && self.find_focus == Some(pane) && self.find_replace && self.session.replace_open() {
                        self.dispatch(Command::SetReplaceOpen(false), cx);
                        self.find_replace = false;
                    } else {
                        self.find_focus = Some(pane);
                        self.find_replace = false;
                        self.dispatch(Command::OpenFind { replace: true }, cx);
                        self.find_query_cursor(true, cx);
                        self.find_replace = true;
                    }
                    cx.notify();
                }
                InterfaceAction::SetBookmarkMnemonic => {
                    self.modal = Some(Modal::Mnemonic);
                    cx.notify();
                }
                InterfaceAction::RecentFiles => self.open_navigation(code_core::navigation::Scope::Recent, cx),
                InterfaceAction::Choose(scope) => self.open_navigation(scope, cx),
                InterfaceAction::ShowBookmarks | InterfaceAction::RecentLocations => {
                    let list = match id {
                        CommandId::ShowBookmarks => PlaceList::Bookmarks,
                        _ => PlaceList::RecentLocations,
                    };
                    self.modal = Some(Modal::Places { list, query: String::new(), at: 0 });
                    self.dispatch(Command::CheckPlaces, cx);
                    cx.notify();
                }
                // Close Window closes every project tab in the window; Quit All every window.
                InterfaceAction::CloseWindow => close::request_window(window.window_handle(), cx),
                InterfaceAction::QuitAll => close::request(self.session.id(), true, cx),
                InterfaceAction::NewWindow => {
                    let make_config = self.make_config.clone();
                    cx.defer(move |cx| open_window(cx, make_config, None));
                }
                InterfaceAction::ServerRuntime => {
                    self.dispatch(Command::OpenServerRuntime, cx);
                    let path = self.session.state().server_runtime().and_then(|m| m.configured.as_ref()).map(|p| p.display().to_string()).unwrap_or_default();
                    self.modal = Some(Modal::ServerRuntime { path, at: 0 });
                    cx.notify();
                }
                InterfaceAction::ConfigureSqlMetadata => {
                    if self.session.sql_identity().is_some_and(|i| i.dialect == code_core::sql_dialect::Dialect::DuckDb) {
                        self.run(CommandId::SqlDialect, window, cx);
                        let identity = self.session.sql_identity();
                        let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose a DuckDB or SQLite database (configure only)".into()) });
                        cx.spawn_in(window, async move |this, cx| {
                            if let Ok(Ok(Some(paths))) = answer.await && let Some(path) = paths.into_iter().next() {
                                let _ = this.update(cx, |v, cx| {
                                    if v.session.sql_identity() != identity {
                                        v.dispatch(Command::Notice("SQL metadata: the SQL document changed while choosing a database; choose the database again".into()), cx); return;
                                    }
                                    let Some(source) = path.to_str() else {
                                        v.dispatch(Command::Notice("Choose a DuckDB or SQLite database with a UTF-8 path".into()), cx); return;
                                    };
                                    v.dispatch(Command::ConfigureSqlMetadata(source.into()), cx);
                                    let group = CommandGroup::Metadata;
                                    let at = v.session.menu(Some(group)).iter().position(|row| row.target == MenuTarget::Run(CommandId::ConnectSqlMetadata)).unwrap_or(0);
                                    v.modal = Some(Modal::CommandGroup { group, at });
                                    cx.notify();
                                });
                            }
                        }).detach();
                    } else {
                        self.modal = Some(Modal::SqlMetadata { path: self.session.sql_metadata_source().into() });
                        cx.notify();
                    }
                }
                InterfaceAction::MavenProfiles => {
                    let path = self.session.maven_project().map(|p| p.active.join(", ")).unwrap_or_default();
                    self.modal = Some(Modal::MavenProfiles { path });
                    cx.notify();
                }
                InterfaceAction::WorkspaceRoot => {
                    let path = self.session.state().provider().and_then(|v| v.root).map(|r| r.display().to_string()).unwrap_or_default();
                    self.modal = Some(Modal::Root { path });
                    cx.notify();
                }
                InterfaceAction::ChooseTheme => {
                    self.dispatch(Command::Theme(ThemeCommand::OpenChooser), cx);
                    let ids = self.theme_ids();
                    let at = ids.iter().position(|(id, _)| *id == self.session.theme_id()).unwrap_or(0);
                    self.modal = Some(Modal::Themes { ids, at });
                    cx.notify();
                }
            },
        }
    }

    /// Keys while a find box has them: typing edits the query or the replacement row, Tab switches rows, and the
    /// widget's own keys (the core's table for this keymap: Enter, Shift+Enter, Alt+C/W/R/L, Up and Down for the
    /// history, Escape) run their commands. Caret and page keys go on to the text, and so do chords the keymap binds.
    /// Returns whether it took the key.
    fn find_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let query = self.session.state().active().and_then(|t| t.find()).map(|f| f.query().to_owned());
        let Some(query) = query.filter(|_| self.find_focus == Some(self.session.state().focused_pane())) else {
            self.find_focus = None;
            self.find_replace = false;
            return false;
        };
        let (key, ctrl, alt) = (k.key.as_str(), k.modifiers.control || k.modifiers.platform, k.modifiers.alt);
        let press = code_core::keymap::KeyPress::new(key, ctrl, k.modifiers.shift, alt);
        let row = if self.find_replace { code_core::find::FindRow::Replace } else { code_core::find::FindRow::Query };
        // The box's own keys, then the keymap's find chords (Ctrl+H, F3, Ctrl+Alt+Shift+J) before the field's (Ctrl+H
        // deletes a word there).
        let command = press.as_ref().and_then(|press| self.session.find_field_command(row, press).or_else(|| self.session.keymap().command(press)
            .filter(|id| matches!(id, CommandId::NextMatch | CommandId::PreviousMatch | CommandId::SelectAllMatches | CommandId::ToggleReplace))));
        if let Some(id) = command {
            match id {
                CommandId::CloseFind => self.close_find(cx),
                CommandId::FindHistoryBack | CommandId::FindHistoryForward => {
                    self.run(id, window, cx);
                    self.find_query_cursor(false, cx);
                }
                // Select All Matches gives the keys to the new selections.
                CommandId::SelectAllMatches => {
                    self.run(id, window, cx);
                    if self.session.state().active().is_some_and(|t| t.selections().count() > 1) { self.find_focus = None; self.find_replace = false; }
                }
                // A refused key says why, as the terminal's find does.
                id => match self.session.disabled(id) {
                    Some(why) => self.dispatch(Command::Notice(format!("{}: {why}", id.label())), cx),
                    None => self.run(id, window, cx),
                },
            }
            return true;
        }
        if self.field_find_key(ev, cx) { return true; }
        match key {
            // Tab gives the replace row the keys, showing it; Shift+Tab returns to the query.
            "tab" => {
                self.find_replace = !k.modifiers.shift;
                if self.find_replace && !self.session.replace_open() { self.dispatch(Command::SetReplaceOpen(true), cx); }
            }
            "backspace" if self.find_replace => {
                let mut replacement = self.session.replace_text().to_owned();
                replacement.pop();
                self.dispatch(Command::SetReplaceText(replacement), cx);
            }
            "backspace" => {
                let mut query = query;
                query.pop();
                self.dispatch(Command::Find(query), cx);
            }
            // The keymap's chords still run (Ctrl+H, F3, Ctrl+Alt+Shift+J); others stay in the box.
            _ if ctrl || alt => return press.is_some_and(|press| self.session.keymap().command(&press).is_none()),
            _ => match k.key_char.as_deref().filter(|c| !c.chars().any(char::is_control)) {
                Some(typed) if self.find_replace => self.dispatch(Command::SetReplaceText(format!("{}{typed}", self.session.replace_text())), cx),
                Some(typed) => self.dispatch(Command::Find(query + typed), cx),
                None => return false,
            },
        }
        true
    }

    /// The shared find control over this pane's document, with its replacement row.
    pub fn find_box(&self, g: &PaneGeom) -> Option<FindBox> {
        let state = self.session.state();
        let tab = state.shown(g.pane)?;
        if state.csv(tab.id()).is_some() { return None; }
        let f = tab.find()?;
        let o = self.session.find_options();
        let query_cursor = self.find_fields.cursor(tab.id().0, 0).unwrap_or_default();
        let replace_cursor = self.find_fields.cursor(tab.id().0, 1).unwrap_or_default();
        let columns = (f32::from(g.text.size.width) / self.char_w.max(1.0)) as usize;
        let query = if self.field_native_target == Some(fields::Target::Find(tab.id(), 0)) { self.field_native.snapshot(f.query(), query_cursor, columns) } else { query_cursor.snapshot(f.query(), columns) };
        let replacement = self.session.replace_text();
        let replace = if self.field_native_target == Some(fields::Target::Find(tab.id(), 1)) { self.field_native.snapshot(replacement, replace_cursor, columns) } else { replace_cursor.snapshot(replacement, columns) };
        // Buttons of the focused pane's find say when the core refuses them; another pane's run nothing until focused.
        let focused = g.pane == state.focused_pane();
        let disabled = find_controls().into_iter().filter(|(_, id)| focused && self.session.disabled(*id).is_some()).map(|(c, _)| c).collect();
        let hovered = self.find_hover.filter(|(pane, _)| *pane == g.pane).map(|(_, c)| c);
        let pressed = self.find_pressed.filter(|(pane, _)| *pane == g.pane).map(|(_, c)| c);
        let tooltip = hovered.and_then(|c| match c {
            FindControl::Counter => f.error().map(str::to_owned),
            c => find_control_command(c).map(|id| self.session.find_tooltip(id)),
        });
        Some(FindBox {
            on: [o.case, o.word, o.regex],
            query: query.text,
            query_cursor: query.cursor, replace_cursor: replace.cursor,
            counter: f.counter(),
            error: f.error().is_some() || (!f.pending() && f.matches().is_empty() && !f.query().is_empty()),
            focused: self.find_focus == Some(g.pane),
            show_replace: true,
            replace_open: self.session.replace_open(),
            replace_label: CommandId::ReplaceMatch.label().to_owned(),
            replace: replace.text,
            replace_focused: self.find_replace,
            in_selection: Some(f.scope().is_some()),
            preserve_case: Some(self.session.preserve_case()),
            disabled, hovered, pressed, tooltip,
            icons: true,
            ..FindBox::default()
        }.layout(g.text, line_h(), self.char_w))
    }

    /// A find box control was clicked in `pane`: run its command, or for the chevron show or hide the replace row.
    fn find_control_click(&mut self, pane: u8, control: FindControl, window: &mut Window, cx: &mut Context<Self>) {
        if pane != self.session.state().focused_pane() {
            self.dispatch(Command::FocusPane(pane), cx);
        }
        match control {
            FindControl::Counter => {}
            FindControl::ToggleReplace => {
                let open = !self.session.replace_open();
                self.dispatch(Command::SetReplaceOpen(open), cx);
                self.find_focus = Some(pane);
                self.find_replace = open;
            }
            FindControl::Close => self.close_find(cx),
            control => {
                let Some(id) = find_control_command(control) else { return };
                // A refused control says why in its tooltip; a click on it does nothing.
                if self.session.disabled(id).is_some() { return; }
                self.find_focus = Some(pane);
                self.run(id, window, cx);
            }
        }
        cx.notify();
    }

    /// Close the focused tab's find and give the keys back to the text.
    fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find_fields.clear();
        self.find_focus = None;
        self.find_replace = false;
        self.dispatch(Command::CloseFind, cx);
    }

    /// Put the find query field's caret at its end, or select the whole query (as opening find does).
    fn find_query_cursor(&mut self, select: bool, cx: &mut Context<Self>) {
        let Some(len) = self.session.state().active().and_then(|t| t.find()).map(|f| f.query().len()) else { return };
        let replace = std::mem::replace(&mut self.find_replace, false);
        self.cancel_field_native();
        self.field_find_command(lenz_content::field_edit::Command::Select { anchor: if select { 0 } else { len }, caret: len }, cx);
        self.find_replace = replace;
    }

    #[cfg(feature = "test-support")]
    pub fn enable_draft_input_for_test(&mut self) { self.session.enable_text_input_for_test(); }

    /// Whether the explorer panel is shown (other crates' parity tests).
    #[cfg(feature = "test-support")]
    pub fn explorer_shown_for_test(&self) -> bool { self.tree_shown }

    /// Search in Project's fields and the focused one's caret, while it is open (other crates' parity tests).
    #[cfg(feature = "test-support")]
    pub fn search_fields_for_test(&self) -> Option<(String, String, usize)> {
        let Some(Modal::Search { query, files, in_files, caret, .. }) = &self.modal else { return None };
        let field = if *in_files { files } else { query };
        Some((query.clone(), files.clone(), caret.map_or(field.len(), |c| code_core::line_edit::clamp(field, c))))
    }

    /// macOS's Option+arrow and text-box keys on any platform (other crates' parity tests).
    #[cfg(feature = "test-support")]
    pub fn set_mac_keys_for_test(&mut self, on: bool) { self.mac_keys = on; }

    /// A core command through this view's own dispatch, as its menus and keys send them (other crates' parity tests).
    #[cfg(feature = "test-support")]
    pub fn dispatch_for_test(&mut self, command: Command, cx: &mut Context<Self>) { self.dispatch(command, cx); }

    /// Deletions go to this private trash, never the user's own (other crates' tests).
    #[cfg(feature = "test-support")]
    pub fn set_trash_home_for_test(&mut self, home: PathBuf) { self.session.set_trash_home_for_test(home); }

    /// A currently visible result row's click point for real input replays.
    #[cfg(feature = "test-support")]
    pub fn result_point_of(&self, index: usize) -> Option<(f32, f32)> {
        let row = self.session.state().results()?.row_of_hit(index)?.checked_sub(self.results_scroll)?;
        (row < self.panel_list_rows).then_some((self.sidebar_w + 16.0, self.panel_list_y + (row as f32 + 0.5) * self.panel_row_h()))
    }

    fn draft_context(&self) -> bool {
        self.session.text_input_enabled() && self.session.vim_insert_allowed() && !self.csv_active() && self.modal.is_none() && !self.session.state().terminal().focused() && !self.log_focus && !self.tree_focus && !self.results_focus && self.find_focus.is_none() && self.crumb_focus.is_none()
            && self.session.state().active().and_then(|t| self.session.state().view(t.id())).is_some_and(|v| !matches!(v.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)))
    }

    fn draft_target(&self) -> Option<(TabId, code_core::text::SnapshotKey, std::ops::Range<usize>)> {
        if !self.draft_context() { return None; }
        let state = self.session.state();
        let view = state.view(state.active()?.id())?;
        if view.edit_disabled().is_some() || matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return None; }
        let range = if let Some(selection) = view.tab().selection() { selection.range() }
            else { let start = view.snapshot().line_range(view.tab().top_line())?.start; start..start };
        Some((view.tab().id(), view.snapshot().key(), range))
    }

    /// Typed text replaces every selection of the focused view; the core makes it one transaction.
    fn replace_draft_input(&mut self, text: &str, kind: code_core::text::EditKind, cx: &mut Context<Self>) -> bool {
        if self.draft_target().is_none() {
            if self.draft_context() && self.session.disabled(CommandId::Paste).is_some() { return true; }
            return false;
        }
        self.dispatch(Command::InsertText { text: text.to_owned(), kind }, cx);
        true
    }

    /// Ctrl+Space asks for completion; while its popup shows, it takes Up/Down/Page keys, Tab/Enter (accept) and
    /// Escape. Every other key, punctuation included, types as usual.
    fn completion_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let (control, other) = (k.modifiers.control || k.modifiers.platform, k.modifiers.alt || k.modifiers.shift);
        if k.key == "space" && k.modifiers.control && !other { self.run(CommandId::Completion, window, cx); return true; }
        if !control && !other && k.key == "escape" && self.session.state().completion().is_none() && self.session.state().signature_help().is_some() {
            self.dispatch(Command::CloseSignature, cx);
            return true;
        }
        // The quick-fix list takes the same keys while it shows.
        if !control && !other && self.session.state().code_actions().is_some() {
            let command = match k.key.as_str() {
                "up" => Command::MoveCodeAction(-1),
                "down" => Command::MoveCodeAction(1),
                "pageup" => Command::MoveCodeAction(-(COMPLETION_ROWS as isize)),
                "pagedown" => Command::MoveCodeAction(COMPLETION_ROWS as isize),
                "enter" | "tab" => Command::ApplyCodeAction,
                "escape" => Command::CloseCodeActions,
                _ => return false,
            };
            self.dispatch(command, cx);
            return true;
        }
        if !control && k.modifiers.alt && !k.modifiers.shift && self.session.state().completion().is_some()
            && matches!(k.key.as_str(), "pageup"|"pagedown"|"home"|"end") {
            if let Some(d) = &mut self.completion_doc {
                let maximum=(d.layout.height-f32::from(d.bounds.size.height)).max(0.0);
                d.top=match k.key.as_str(){"home"=>0.0,"end"=>maximum,"pageup"=>(d.top-f32::from(d.bounds.size.height)).max(0.0),_ =>(d.top+f32::from(d.bounds.size.height)).min(maximum)};
                cx.notify();
            }
            return true;
        }
        if control || other || self.session.state().completion().is_none() { return false; }
        let command = match k.key.as_str() {
            "up" => Command::MoveCompletion(-1),
            "down" => Command::MoveCompletion(1),
            "pageup" => Command::MoveCompletion(-(COMPLETION_ROWS as isize)),
            "pagedown" => Command::MoveCompletion(COMPLETION_ROWS as isize),
            "enter" | "tab" => Command::AcceptCompletion,
            "escape" => Command::CloseCompletion,
            _ => return false,
        };
        self.dispatch(command, cx);
        true
    }

    fn draft_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.draft_context() { return false; }
        let key = &ev.keystroke;
        let control = key.modifiers.control || key.modifiers.platform;
        if !key.modifiers.alt && matches!(key.key.as_str(),"home"|"end") {
            let motion=match (control,key.key.as_str()) { (true,"home")=>Motion::DocumentStart,(true,_)=>Motion::DocumentEnd,(false,"home")=>Motion::LineStart,_=>Motion::LineEnd };
            self.dispatch(if key.modifiers.shift {Command::Extend(motion)}else{Command::MoveCaret(motion)},cx);
            true
        } else if control && !key.modifiers.alt && key.key == "z" {
            if self.draft_target().is_none() { return false; }
            self.run(if key.modifiers.shift { CommandId::Redo } else { CommandId::Undo }, window, cx);
            true
        } else if control && !key.modifiers.alt && !key.modifiers.shift && matches!(key.key.as_str(), "x" | "v") {
            if !self.session.text_input_enabled() { return false; }
            self.run(if key.key == "x" { CommandId::Cut } else { CommandId::Paste }, window, cx); true
        } else if key.modifiers.platform && !key.modifiers.control && !key.modifiers.alt && !key.modifiers.shift && key.key == "backspace" {
            // Cmd+Backspace deletes the lines the selections touch, as in IntelliJ's macOS keymap.
            if self.draft_target().is_none() { return false; }
            self.run(CommandId::DeleteLine, window, cx); true
        } else if !key.modifiers.platform && matches!(key.key.as_str(), "backspace" | "delete") {
            // Ctrl (or Alt, macOS's Option) deletes to the word stop, as IntelliJ's Ctrl+Backspace / Ctrl+Delete.
            if self.draft_target().is_none() { return false; }
            self.dispatch(Command::Delete { backward: key.key == "backspace", word: key.modifiers.control || key.modifiers.alt }, cx); true
        } else if !control && !key.modifiers.alt && !key.modifiers.shift && key.key == "enter" {
            let newline = self.session.state().active().and_then(|t| self.session.state().view(t.id())).map_or("\n", |v| v.input_newline());
            self.replace_draft_input(newline, code_core::text::EditKind::Typing, cx)
        } else if !control && !key.modifiers.alt && key.key == "tab" {
            // Tab indents what is selected (or inserts the file's step) and Shift+Tab takes a step back; a completion
            // popup took the key before this.
            if self.draft_target().is_none() { return false; }
            self.run(if key.modifiers.shift { CommandId::OutdentSelection } else { CommandId::IndentSelection }, window, cx);
            true
        } else if !control && !key.modifiers.alt {
            key.key_char.as_deref().filter(|text| !text.chars().any(char::is_control))
                .is_some_and(|text| self.replace_draft_input(text, code_core::text::EditKind::Typing, cx))
        } else { false }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_caret_blink(); cx.notify();
        #[cfg(feature = "ai")]
        self.canvas_rest();
        let k = &ev.keystroke;
        if !matches!(k.key.as_str(), "shift" | "control" | "alt" | "super" | "meta" | "fn") { self.double_shift.interrupt(); }
        let (key, ctrl, shift) = (k.key.as_str(), k.modifiers.control || k.modifiers.platform, k.modifiers.shift);
        // Native Quit is application-wide, including while a transient field owns input.
        if self.mac_keys && k.modifiers.platform && !k.modifiers.control && !k.modifiers.alt && !shift && key == "q" {
            close::request_native(None, true, cx);
            cx.stop_propagation();
            return;
        }
        if self.field_native_key(ev, window, cx) { return; }
        // The modal takes every key first.
        if self.modal.is_some() {
            if !matches!(key, "enter" | "escape") { self.modal_seen.set(None); }
            self.modal_key(ev, window, cx);
            if self.modal.is_none() { self.modal_seen.set(None); }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if key == "escape" && !ctrl && !k.modifiers.alt && self.session.workspace_busy() {
            self.dispatch(Command::CancelWorkspaceEdit, cx); cx.stop_propagation(); return;
        }
        if self.test_panel_key(ev, window, cx) { return; }
        if self.terminal_key(ev, window, cx) { return; }
        if self.activity_key(ev, window, cx) { return; }
        #[cfg(feature = "ai")]
        if self.result_key(ev, cx) { return; }
        #[cfg(feature = "ai")]
        if self.walk_escape(ev, cx) { return; }
        // The welcome screen: Up/Down choose a row, Enter runs it.
        if !self.tree_focus && !self.results_focus && !self.log_focus && self.find_focus.is_none() && !ctrl && !k.modifiers.alt
            && matches!(key, "up" | "down" | "enter") && !self.session.state().start_items().is_empty()
        {
            if key == "enter" { return self.run_start_item(self.session.state().start_selected(), window, cx); }
            return self.dispatch(Command::StepStart { forward: key == "down" }, cx);
        }
        // A focused find box takes its own keys before the keymap (Alt+Enter lists every match there, not Quick Fix);
        // keys it does not use go on.
        if self.find_focus.is_some() && self.crumb_focus.is_none() && !(key == "escape" && self.session.state().documentation().is_some()) && self.find_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.tree_focus && ctrl && !k.modifiers.alt && !shift {
            let action = match key { "c" => Some(CommandId::CopyExplorerEntry), "v" => Some(CommandId::PasteExplorerEntry), _ => None };
            if let Some(action) = action { return self.run(action, window, cx); }
        }
        // IntelliJ's Stretch keys in a focused panel, before the keymap's (Ctrl+Shift+Up/Down move lines in the text).
        if k.modifiers.control && shift && !k.modifiers.alt {
            let stretch = match (key, self.tree_focus, self.results_focus) {
                ("left", true, _) => Some(CommandId::NarrowExplorer),
                ("right", true, _) => Some(CommandId::WidenExplorer),
                ("up", _, true) => Some(CommandId::TallerResults),
                ("down", _, true) => Some(CommandId::ShorterResults),
                _ => None,
            };
            if let Some(id) = stretch { return self.run(id, window, cx); }
        }
        if self.tree_focus && key == "delete" && !ctrl && !shift && !k.modifiers.alt {
            return self.run(CommandId::DeleteExplorerEntry, window, cx);
        }
        if self.explorer_search_key(ev, cx) { return; }
        // Alt+Left / Alt+Right in the results panel go through its earlier and later lists, before the keymap's Back.
        if self.results_focus && k.modifiers.alt && !ctrl && !shift && matches!(key, "left" | "right") {
            return self.run(if key == "left" { CommandId::PreviousResults } else { CommandId::NextResults }, window, cx);
        }
        if !self.log_focus && !self.tree_focus && !self.results_focus && self.find_focus.is_none() && self.crumb_focus.is_none() && !self.csv_active() && self.input_state.capture.is_none() {
            let text = k.key_char.as_deref().filter(|text| text.chars().count() == 1 && !text.chars().any(char::is_control));
            let press = text.map(|text| code_core::keymap::KeyPress { key: text.into(), ctrl, alt: k.modifiers.alt, shift: false })
                .or_else(|| code_core::keymap::KeyPress::new(key, ctrl, shift, k.modifiers.alt));
            if let Some(press) = press.filter(|press| self.session.vim_handles(press)) {
                self.dispatch(Command::VimKey(press), cx);
                cx.stop_propagation();
                return;
            }
        }
        if self.csv_key(ev, window, cx) { return; }
        // Semantic commands take their keys from the session's keymap: a preset or an override changes what runs, and
        // an unavailable command says why instead of vanishing. Typing keys are never bound there.
        if let Some(id) = self.key_command(ev) {
            match self.session.disabled(id) {
                Some(why) => self.dispatch(Command::Notice(why.into()), cx),
                None => self.run(id, window, cx),
            }
            return;
        }
        #[cfg(feature = "ai")]
        if self.walk_key(ev, cx) { return cx.stop_propagation(); }
        if let Some((pane, i)) = self.crumb_focus {
            let last = self.crumb_hits.iter().filter(|h| h.pane == pane).filter_map(|h| h.crumb).max().unwrap_or(0);
            let shown = |j: usize| self.crumb_hits.iter().any(|h| h.pane == pane && h.crumb == Some(j));
            match key {
                "left" => self.crumb_focus = (0..i).rev().find(|&j| shown(j)).map_or(Some((pane, i)), |j| Some((pane, j))),
                "right" => self.crumb_focus = Some((pane, (i + 1..=last).find(|&j| shown(j)).unwrap_or(i))),
                "enter" | "down" => self.modal = Some(Modal::Siblings { pane, crumb: i, query: String::new(), at: 0 }),
                "escape" => self.crumb_focus = None,
                _ => {
                    self.crumb_focus = None;
                    return self.on_key(ev, window, cx);
                }
            }
            return cx.notify();
        }
        if key == "escape" && self.session.state().documentation().is_some() {
            return self.dispatch(Command::CloseDocumentation, cx);
        }
        if self.find_focus.is_some() && self.find_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.results_focus && self.debug_panel_key(ev, cx) {
            cx.stop_propagation();
            return cx.notify();
        }
        if self.results_focus && self.results_key(key, ctrl, window, cx) {
            return;
        }
        // Alt/Cmd chords (Back/Forward) pass the tree by
        if self.tree_focus && !k.modifiers.alt && !k.modifiers.platform && self.tree_key(key, ctrl, shift, cx) {
            return;
        }
        // macOS Word Motion: Option+Left/Right move by word, Shift selecting, as there natively and in IntelliJ's macOS
        // keymap. Off (the default), they stay Back/Forward.
        if self.mac_keys && self.session.state().mac_word_motion() && k.modifiers.alt && !ctrl && matches!(key, "left" | "right") {
            let motion = if key == "left" { Motion::WordLeft } else { Motion::WordRight };
            return self.dispatch(if shift { Command::Extend(motion) } else { Command::MoveCaret(motion) }, cx);
        }
        // Back/Forward: Alt+Left/Right (unless macOS Word Motion took them, above), and Cmd+[ / Cmd+] as on macOS.
        match (key, k.modifiers.alt && !ctrl, k.modifiers.platform) {
            ("left", true, _) | ("[", _, true) => return self.run(CommandId::Back, window, cx),
            ("right", true, _) | ("]", _, true) => return self.run(CommandId::Forward, window, cx),
            _ => {}
        }
        {
            if self.input_key(ev, window, cx) { return; }
            if self.input_state.capture.is_none() && self.completion_key(ev, window, cx) { cx.stop_propagation(); return; }
            if self.draft_key(ev, window, cx) { cx.stop_propagation(); return; }
        }
        // The preview scrolls in pixels; it has no caret to move.
        if !ctrl && self.focused_markdown().is_some_and(|m| m.layout.is_some()) {
            let view = self.rows as f32 * line_h();
            let to = self.focused_markdown().map_or(0.0, |m| m.top);
            let to = match key {
                "down" => Some(to + line_h() * 2.0),
                "up" => Some(to - line_h() * 2.0),
                "pagedown" => Some(to + (view - line_h() * 2.0).max(line_h())),
                "pageup" => Some(to - (view - line_h() * 2.0).max(line_h())),
                "home" => Some(0.0),
                "end" => Some(f32::MAX),
                _ => None,
            };
            if let Some(to) = to {
                return self.scroll_preview(self.session.state().focused_pane(), to, cx);
            }
        }
        let page = self.rows.max(1);
        match (key, ctrl, shift) {
            ("v", true, true) => self.run(CommandId::MarkdownSource, window, cx),
            ("tab", true, false) => self.run(CommandId::NextTab, window, cx),
            ("tab", true, true) => self.run(CommandId::PreviousTab, window, cx),
            ("k", true, true) => self.run(CommandId::PinTab, window, cx),
            // Ctrl+1 / Ctrl+2 focus a pane; Ctrl+` opens Git Branches (Ctrl+Shift+`, Ctrl+~, is the keymap's New
            // Terminal).
            ("`", true, false) => self.run(CommandId::GitBranches, window, cx),
            // Linux reports Ctrl+Shift+digit as the shifted symbol (US layout) with Shift cleared, macOS as the digit.
            (d, true, true) if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => self.dispatch(Command::SetMnemonic(d.chars().next().unwrap_or('0')), cx),
            (s, true, _) if s.len() == 1 && ")!@#$%^&*(".contains(s) => self.dispatch(Command::SetMnemonic(char::from(b'0' + ")!@#$%^&*(".find(s).unwrap_or(0) as u8)), cx),
            (d, false, false) if k.modifiers.alt && d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => self.dispatch(Command::JumpMnemonic(d.chars().next().unwrap_or('0')), cx),
            // AZERTY: Alt and the digit row's key without Shift. GPUI reports no physical key, so Ctrl+Shift+digit there
            // arrives as Ctrl+digit and stays unavailable (Ctrl+F11 sets a numbered bookmark instead).
            (s, false, false) if k.modifiers.alt && AZERTY_DIGITS.contains(&s) => {
                let d = AZERTY_DIGITS.iter().position(|a| *a == s).unwrap_or(0);
                self.dispatch(Command::JumpMnemonic(char::from(b'0' + d as u8)), cx);
            }
            ("1", true, false) => self.dispatch(Command::FocusPane(0), cx),
            ("2", true, false) => self.dispatch(Command::FocusPane(1), cx),
            ("f10", _, _) => {
                self.modal = Some(Modal::Commands { at: 0 });
                cx.notify();
            }
            // Ctrl+Shift+E shows and focuses the explorer; Ctrl+T finds declarations (workspace symbols).
            ("e", true, true) => {
                self.tree_focus = self.session.state().shows_explorer();
                self.results_focus &= !self.tree_focus;
                self.tree_shown |= self.tree_focus;
                cx.notify();
            }
            ("b", true, false) => self.run(CommandId::ToggleExplorer, window, cx),
            ("a", true, false) => self.run(CommandId::SelectAll, window, cx),
            ("c", true, false) => self.run(CommandId::Copy, window, cx),
            ("t", true, false) => self.run(CommandId::FindDeclarations, window, cx),
            ("escape", false, false) if self.session.state().asking().is_some() => self.dispatch(Command::CancelSemantic, cx),
            // Several cursors: Escape goes back to one before it closes anything else. The add-cursor and
            // next-occurrence chords come from the keymap, above, so a preset or an override moves them.
            ("escape", false, false) if self.session.disabled(CommandId::CollapseSelections).is_none() => self.run(CommandId::CollapseSelections, window, cx),
            // Then a find kept open while the text has the keys (F6 or a click) closes, as in the terminal.
            ("escape", false, false) if self.session.state().active().is_some_and(|t| t.find().is_some()) => self.close_find(cx),
            // macOS: Cmd+Left/Right go to the line's ends and Cmd+Up/Down to the document's, as there natively and in
            // IntelliJ's macOS keymap; Shift selects. With macOS Word Motion, Option+arrows move by word (before Back/Forward).
            (arrow @ ("left" | "right" | "up" | "down"), true, shift) if k.modifiers.platform && !k.modifiers.control => {
                let motion = match arrow { "left" => Motion::LineStart, "right" => Motion::LineEnd, "up" => Motion::DocumentStart, _ => Motion::DocumentEnd };
                self.dispatch(if shift { Command::Extend(motion) } else { Command::MoveCaret(motion) }, cx);
            }
            // IntelliJ's word and document motions: Ctrl+arrows by word, Shift to select; Ctrl+Up/Down scroll a row.
            ("left", true, true) => self.extend(Motion::WordLeft, cx),
            ("right", true, true) => self.extend(Motion::WordRight, cx),
            ("left", true, false) => self.dispatch(Command::MoveCaret(Motion::WordLeft), cx),
            ("right", true, false) => self.dispatch(Command::MoveCaret(Motion::WordRight), cx),
            ("up", true, false) => self.dispatch(Command::ScrollRows(-1), cx),
            ("down", true, false) => self.dispatch(Command::ScrollRows(1), cx),
            ("home", true, true) => self.extend(Motion::DocumentStart, cx),
            ("end", true, true) => self.extend(Motion::DocumentEnd, cx),
            ("left", false, true) => self.extend(Motion::Left, cx),
            ("right", false, true) => self.extend(Motion::Right, cx),
            ("up", false, true) => self.extend(Motion::Up, cx),
            ("down", false, true) => self.extend(Motion::Down, cx),
            ("home", false, true) => self.extend(Motion::LineStart, cx),
            ("end", false, true) => self.extend(Motion::LineEnd, cx),
            ("left", false, false) => self.dispatch(Command::MoveCaret(Motion::Left), cx),
            ("right", false, false) => self.dispatch(Command::MoveCaret(Motion::Right), cx),
            ("up", false, false) => self.dispatch(Command::MoveCaret(Motion::Up), cx),
            ("down", false, false) => self.dispatch(Command::MoveCaret(Motion::Down), cx),
            ("pagedown", _, _) => self.dispatch(Command::ScrollRows(page as isize), cx),
            ("pageup", _, _) => self.dispatch(Command::ScrollRows(-(page as isize)), cx),
            ("end", _, _) => self.dispatch(Command::Scroll(usize::MAX), cx),
            ("home", _, _) => {
                self.dispatch(Command::ScrollColumn(0), cx);
                self.dispatch(Command::Scroll(0), cx);
            }
            _ => {}
        }
    }

    /// The command the session's keymap gives this key press, if any.
    fn key_command(&self, ev: &KeyDownEvent) -> Option<CommandId> {
        let k = &ev.keystroke;
        let ctrl = k.modifiers.control || k.modifiers.platform;
        let press = code_core::keymap::KeyPress::new(&k.key, ctrl, k.modifiers.shift, k.modifiers.alt)?;
        self.session.key_command(&press)
    }

    /// The key a menu shows: the session's keymap, or the fixed editing keys this adapter maps itself.
    pub fn key_hint(&self, id: CommandId) -> Option<String> {
        self.session.key_hint(id)
    }

    /// Accept the open list modal's highlighted row, as Enter does: run the command, pick the theme, open the recent
    /// folder or the found file, follow the crumb's entry, or go to the place (a missing place keeps the list open).
    fn modal_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.action_menu_help().is_some() { cx.notify(); return; }
        if matches!(self.modal, Some(Modal::Navigation { .. })) {
            let revision = self.session.state().navigation().map(|n| n.revision);
            if let Some(revision) = revision { self.accept_navigation(revision, window, cx); }
            return;
        }
        match self.modal.take() {
            Some(Modal::StatusDetails { .. }) => {},
            Some(Modal::Navigation { .. }) => {}, // Handled above without taking the modal.
            Some(Modal::ServerRuntime { path, at }) => {
                let choice = self.session.state().server_runtime().and_then(|m| m.choices(&path).get(at).cloned());
                self.modal = Some(Modal::ServerRuntime { path, at });
                if let Some((_, _, path)) = choice {
                    if let Some(Modal::ServerRuntime { path: input, .. }) = &mut self.modal { *input = path.as_ref().map_or_else(String::new, |p| p.display().to_string()); }
                    self.dispatch(Command::SetServerRuntime(path), cx);
                }
            }
            Some(Modal::LanguageServer { at }) => {
                if let Some(id) = self.server_rows().get(at).and_then(|(_, id)| *id) {
                    self.run(id, window, cx);
                } else {
                    self.modal = Some(Modal::LanguageServer { at });
                }
            }
            Some(Modal::Commands { at }) => {
                // The rows shown: hidden commands (a host's, or AI in a build without it) are not among them.
                let id = self.session.command_menu_ids().nth(at);
                if let Some(id) = id { self.run(id, window, cx); }
            }
            Some(m @ (Modal::AppMenu { at } | Modal::CommandGroup { at, .. })) => {
                let group = match m { Modal::CommandGroup { group, .. } => Some(group), _ => None };
                match self.session.menu(group).get(at).map(|r| r.target) {
                    Some(MenuTarget::Group(group)) => self.modal = Some(Modal::CommandGroup { group, at: 1 }),
                    Some(MenuTarget::Back) => self.modal = Some(Modal::AppMenu { at: self.session.menu(None).iter().position(|row| group.is_some_and(|g| row.target == MenuTarget::Group(g))).unwrap_or(0) }),
                    Some(MenuTarget::Run(id)) => self.run(id, window, cx),
                    Some(MenuTarget::AllCommands) => self.open_navigation(code_core::navigation::Scope::Actions, cx),
                    Some(MenuTarget::Separator) | None => {}
                }
            }
            Some(Modal::Themes { ids, at }) => {
                if let Some(selection) = ids.get(at).and_then(|(id, _)| ThemeSelection::from_id(id)) {
                    self.dispatch(Command::Theme(ThemeCommand::Select(selection)), cx);
                }
            }
            Some(Modal::ScratchFiles { files, query, at }) => {
                let path = save_as::matching_scratch_files(&files, &query).nth(at).cloned();
                if let Some(path) = path {
                    self.tree_focus = false; self.results_focus = false; self.log_focus = false;
                    self.find_focus = None; self.crumb_focus = None;
                    self.dispatch(Command::OpenScratch(path), cx);
                } else { self.modal = Some(Modal::ScratchFiles { files, query, at }); }
            }
            Some(Modal::Recent { query, at }) => {
                // Asks where when this tab already has a project open.
                if let Some(project) = self.recent_projects(&query).into_iter().nth(at) {
                    self.dispatch(Command::OpenProject(project.path), cx);
                }
            }
            Some(Modal::Siblings { pane, crumb, query, at }) => {
                self.crumb_focus = None;
                if let Some(item) = self.sibling_items(pane, crumb, &query).into_iter().nth(at) {
                    self.follow_sibling(item.target, cx);
                }
            }
            Some(Modal::Branches { query, at }) => {
                use code_core::branches::BranchTarget;
                let Some(row) = self.session.state().branch_rows(&query).into_iter().nth(at) else { return self.modal = Some(Modal::Branches { query, at }) };
                match &row.target {
                    BranchTarget::Action(id) => {
                        self.dispatch(Command::CloseBranches, cx);
                        self.run(*id, window, cx);
                    }
                    // the highlight stays put: on the first of the rows it brings in
                    BranchTarget::More(section) => {
                        self.dispatch(Command::ExpandBranches(section), cx);
                        self.modal = Some(Modal::Branches { query, at });
                    }
                    BranchTarget::Folder(section, name) => {
                        self.dispatch(Command::ToggleBranchFolder(section, name.clone()), cx);
                        self.modal = Some(Modal::Branches { query, at });
                    }
                    t => match self.session.branch_enter(t) {
                        Some(action) => self.branch_action(t, action, window, cx),
                        None => self.modal = Some(Modal::Branches { query, at }),
                    },
                }
            }
            Some(Modal::BranchMenu { target, label, at, query, row }) => match self.session.branch_actions(&target).get(at) {
                // a star changes the list, not the repository: back to the list, on the same branch where it moved
                Some(&(_, code_core::branches::BranchAction::ToggleFavorite)) => {
                    if let Some(rev) = target.rev() { self.dispatch(Command::ToggleFavoriteBranch(rev), cx); }
                    let at = self.session.state().branch_rows(&query).iter().position(|r| r.target == target).unwrap_or(row);
                    self.modal = Some(Modal::Branches { query, at });
                }
                Some(&(_, action)) => self.branch_action(&target, action, window, cx),
                None => self.modal = Some(Modal::BranchMenu { target, label, at, query, row }),
            },
            m @ Some(Modal::NewBranch { .. } | Modal::Revision { .. } | Modal::Create { .. } | Modal::PasteEntry { .. } | Modal::SaveAs { .. } | Modal::RenameTerminal { .. } | Modal::CreateTest { .. } | Modal::WorkspaceInput { .. } | Modal::Relocate { .. } | Modal::ConfirmDelete { .. }) => self.modal = m,
            Some(Modal::NewScratch { query, at }) => match code_core::scratch::matching(&query).get(at) {
                Some(&kind) => {
                    self.tree_focus = false; self.results_focus = false; self.log_focus = false;
                    self.find_focus = None; self.crumb_focus = None;
                    self.dispatch(Command::NewScratchFile(kind), cx);
                },
                None => self.modal = Some(Modal::NewScratch { query, at }),
            },
            Some(Modal::Places { list, query, at }) => {
                let row = self.session.state().place_rows(list, &query).into_iter().nth(at).filter(|r| !r.missing);
                match row {
                    Some(row) => self.dispatch(Command::GoToPlace(row.place), cx),
                    None => self.modal = Some(Modal::Places { list, query, at }),
                }
            }
            m @ Some(Modal::Tools { .. } | Modal::Search { .. } | Modal::Declarations { .. } | Modal::Root { .. } | Modal::SqlMetadata { .. } | Modal::MavenProfiles { .. } | Modal::Context { .. } | Modal::OpenPath { .. } | Modal::GoTo { .. } | Modal::Mnemonic | Modal::Keymap { .. } | Modal::RunDialog { .. } | Modal::Evaluate { .. }) => self.modal = m,
            None => {}
        }
    }

    /// A click on modal row `row` (of [`Self::modal_rows`]): a list's row is highlighted and accepted as Enter would
    /// accept it; in the key chooser a bookmark's row sets its key on the caret's line; header and input rows do
    /// nothing.
    fn modal_click(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if row == usize::MAX || matches!(self.modal, Some(Modal::StatusDetails { .. })) { return; }
        if matches!(self.modal, Some(Modal::Mnemonic)) {
            // Row 0 is the prompt; each other row starts with its key.
            let key = row.checked_sub(1).and_then(|i| self.keyed_bookmarks().into_iter().nth(i)).and_then(|r| r.label.chars().next());
            if let Some(key) = key {
                self.modal = None;
                self.dispatch(Command::SetMnemonic(key), cx);
            }
            return;
        }
        match &mut self.modal {
            Some(Modal::Navigation { .. }) => return,
            Some(Modal::Commands { at } | Modal::AppMenu { at } | Modal::CommandGroup { at, .. } | Modal::LanguageServer { at }) => *at = row,
            Some(Modal::Themes { at, .. }) => match row.checked_sub(THEME_HEADER_ROWS) {
                Some(i) => *at = i,
                None => return,
            },
            Some(Modal::Keymap { at, .. }) => match row.checked_sub(1) {
                Some(i) if i < self.session.keymap().rows().len() => *at = i,
                _ => return,
            },
            Some(Modal::RunDialog { .. } | Modal::Evaluate { .. } | Modal::Tools { .. }) => return,
            Some(Modal::ServerRuntime { at, .. } | Modal::Siblings { at, .. } | Modal::Places { at, .. } | Modal::Branches { at, .. } | Modal::NewScratch { at, .. } | Modal::ScratchFiles { at, .. } | Modal::Recent { at, .. }) => match row.checked_sub(FINDER_HEADER_ROWS) {
                Some(i) => *at = i,
                None => return,
            },
            Some(Modal::BranchMenu { at, .. }) => match row.checked_sub(1) {
                Some(i) => *at = i,
                None => return,
            },
            Some(Modal::StatusDetails { .. } | Modal::Search { .. } | Modal::Declarations { .. } | Modal::Root { .. } | Modal::SqlMetadata { .. } | Modal::MavenProfiles { .. } | Modal::Context { .. } | Modal::OpenPath { .. } | Modal::GoTo { .. } | Modal::Mnemonic | Modal::NewBranch { .. } | Modal::Revision { .. } | Modal::Create { .. } | Modal::PasteEntry { .. } | Modal::SaveAs { .. } | Modal::RenameTerminal { .. } | Modal::CreateTest { .. } | Modal::WorkspaceInput { .. } | Modal::Relocate { .. } | Modal::ConfirmDelete { .. }) | None => return,
        }
        self.modal_accept(window, cx);
    }

    fn modal_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.evaluate_key(ev, cx) { return; }
        if self.popup_text_key(ev, cx) { return; }
        let before = self.popup_field_key();
        self.modal_key_inner(ev, window, cx);
        if self.popup_field_key() != before { self.popup_fields.clear(); }
    }
    fn modal_key_inner(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.run_dialog_key(ev, cx) || self.tools_key(ev, cx) { return; }
        if self.open_path_key(ev, cx) { return; }
        if let Some(Modal::StatusDetails { kind: Details::Terminal { ticket }, .. }) = self.modal {
            match ev.keystroke.key.as_str() {
                "enter" if !ev.is_held => self.dispatch(Command::Terminal(code_core::terminal::Command::Confirm { ticket, accept:true }),cx),
                "escape" => self.dispatch(Command::Terminal(code_core::terminal::Command::Confirm { ticket, accept:false }),cx),
                _ => self.terminal_prompt_scroll(ev),
            }
            cx.stop_propagation(); return;
        }
        if self.file_prompt_key(ev, cx) { return; }
        if matches!(self.modal, Some(Modal::Navigation { .. })) {
            return self.navigation_key(ev, window, cx);
        }
        let key = ev.keystroke.key.as_str();
        // The keymap: arrows move, Enter captures the next key as the highlighted command's shortcut, Delete restores
        // its preset chord, Escape leaves a capture or closes. The header row says which state it is in.
        if let Some(Modal::Keymap { at, capture }) = self.modal.clone() {
            let rows = self.session.keymap().rows();
            let at = at.min(rows.len().saturating_sub(1));
            if capture {
                if key == "escape" {
                    self.modal = Some(Modal::Keymap { at, capture: false });
                    return cx.notify();
                }
                let k = &ev.keystroke;
                let ctrl = k.modifiers.control || k.modifiers.platform;
                let Some(press) = code_core::keymap::KeyPress::new(&k.key, ctrl, k.modifiers.shift, k.modifiers.alt) else {
                    return cx.notify();
                };
                let Some(chord) = code_core::keymap::Chord::from_press(&press) else {
                    self.dispatch(Command::Notice("A shortcut needs Ctrl, Alt or a function key".into()), cx);
                    return cx.notify();
                };
                self.modal = Some(Modal::Keymap { at, capture: false });
                if let Some(row) = rows.get(at) {
                    self.dispatch(Command::SetKeybinding { command: row.command, chord: chord.label() }, cx);
                }
                return cx.notify();
            }
            self.modal = Some(Modal::Keymap { at, capture: false });
            match key {
                "escape" => self.close_modal(cx),
                "enter" => self.modal = Some(Modal::Keymap { at, capture: true }),
                "delete" => {
                    if let Some(row) = rows.get(at) {
                        self.dispatch(Command::ResetKeybinding(row.command), cx);
                    }
                }
                "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                    let last = rows.len().saturating_sub(1);
                    let next = match key {
                        "up" => at.saturating_sub(1),
                        "down" => (at + 1).min(last),
                        "home" => 0,
                        "end" => last,
                        "pageup" => at.saturating_sub(10),
                        _ => (at + 10).min(last),
                    };
                    self.modal = Some(Modal::Keymap { at: next, capture: false });
                }
                _ => {}
            }
            return cx.notify();
        }
        if let Some(Modal::StatusDetails { kind: Details::Trust, .. }) = &self.modal {
            // It may open while the user types: Escape stays restricted (as any details dialog closes, below), Enter
            // takes the focused choice (Stay Restricted unless Tab moved the focus just before: any other key puts it
            // back), and trusting otherwise takes Alt with a letter, never a plain key.
            use code_core::session::{FocusMove, TrustChoice as T};
            let m = &ev.keystroke.modifiers;
            let alt = m.alt && !(m.control || m.platform) && !ev.is_held;
            let plain = !(m.alt || m.control || m.platform) && !ev.is_held;
            match key {
                "tab" if !(m.alt || m.control || m.platform) => {
                    self.dispatch(Command::TrustFocus(if m.shift { FocusMove::Previous } else { FocusMove::Next }), cx);
                    return cx.notify();
                }
                "enter" | "escape" => {}
                _ => self.dispatch(Command::TrustFocus(FocusMove::Reset), cx),
            }
            let pick = match key { "t" if alt => Some(T::Trust), "p" if alt => Some(T::TrustParent), "enter" if plain && !m.shift => self.session.trust_focus(), _ => None };
            if let Some(c) = pick.filter(|c| self.session.trust_choices().iter().any(|(_, d)| d == c)) {
                self.dispatch(Command::TrustChoice(c), cx);
                return cx.notify();
            }
        }
        if let Some(Modal::StatusDetails { kind: Details::Checkout, .. }) = &self.modal {
            // s Smart Checkout, f Force, y confirms the discard (another key than f, and never a held one); Escape
            // cancels; Enter takes the first safe choice.
            use code_core::branches::CheckoutChoice as C;
            let choices: Vec<C> = self.session.checkout_choices().into_iter().map(|c| c.1).collect();
            let m = &ev.keystroke.modifiers;
            let plain = !(m.control || m.platform || m.alt) && !ev.is_held;
            let pick = match key {
                "escape" => Some(C::Cancel),
                "s" if plain => Some(C::Smart),
                "f" if plain => Some(C::Force),
                "y" if plain => Some(C::ConfirmForce),
                "enter" => choices.first().copied().filter(|c| *c != C::ConfirmForce),
                _ => None,
            };
            if let Some(c) = pick.filter(|c| choices.contains(c)) {
                self.dispatch(Command::CheckoutChoice(c), cx);
            }
            return cx.notify();
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::OpenProject,..})) {
            let plain=!(ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.alt);
            let choice=match key {
                "t" | "enter" if plain=>Some(code_core::projects::OpenChoice::ThisTab),
                "n" if plain=>Some(code_core::projects::OpenChoice::NewTab),
                "escape"=>Some(code_core::projects::OpenChoice::Cancel),
                _=>None,
            };
            if let Some(choice)=choice {self.choose_open_project(choice,cx);}
            return;
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::External,..})) {
            let ctrl=ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
            let choice=match key {
                "s" if !ctrl && !ev.keystroke.modifiers.alt=>Some(code_core::external::Choice::SaveAndOpen),
                "o" if !ctrl && !ev.keystroke.modifiers.alt=>Some(code_core::external::Choice::OpenSavedVersion),
                "escape"=>Some(code_core::external::Choice::Cancel),
                _=>None,
            };
            if let Some(choice)=choice {self.choose_external(choice,cx);return;}
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::Reconcile,..})) {
            let plain=!(ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.alt);
            let choice=match key {
                "c" if plain=>Some(code_core::reconcile::Choice::Compare),
                "d" if plain=>Some(code_core::reconcile::Choice::TakeDisk),
                "s" if plain=>Some(code_core::reconcile::Choice::SaveDraft),
                "escape"=>Some(code_core::reconcile::Choice::KeepDraft),
                _=>None,
            };
            if let Some(choice)=choice {self.choose_reconcile(choice,cx);return;}
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::Replace,..})) {
            let plain=!(ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.alt);
            let choice=match key {"r" if plain=>Some(code_core::save::ReplaceChoice::Replace),"escape"=>Some(code_core::save::ReplaceChoice::Cancel),_=>None};
            if let Some(choice)=choice {self.choose_replace(choice,cx);return;}
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::Recovered,..})) {
            let plain=!(ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.alt);
            let choice=match key {"r" if plain=>Some(code_core::recovery::Choice::Restore),"d" if plain=>Some(code_core::recovery::Choice::Discard),"escape"=>Some(code_core::recovery::Choice::Later),_=>None};
            if let Some(choice)=choice {self.choose_recovery(choice,cx);return;}
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::Close,..})) {
            let ctrl=ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
            let choice=match key {"s" if !ctrl && !ev.keystroke.modifiers.alt=>Some(code_core::close::Choice::Save),"d" if !ctrl && !ev.keystroke.modifiers.alt=>Some(code_core::close::Choice::Discard),"escape"=>Some(code_core::close::Choice::Cancel),_=>None};
            if let Some(choice)=choice {self.choose_close(choice,cx);return;}
        }
        if matches!(self.modal, Some(Modal::StatusDetails { kind: Details::Workspace, .. })) && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !ev.keystroke.modifiers.alt {
            match key { "n" | "p" => { self.modal_scroll.set(0); self.dispatch(Command::MoveWorkspaceFile(if key == "n" { 1 } else { -1 }), cx); return; }, "space" | " " => { self.dispatch(Command::ToggleCurrentWorkspaceFile, cx); return; }, "a" => { self.dispatch(Command::ApplyWorkspaceEdit, cx); return; }, _ => {} }
            if let Ok(number) = key.parse::<usize>() && number > 0 { self.dispatch(Command::ToggleWorkspaceFile(number - 1), cx); return; }
        }
        if matches!(self.modal,Some(Modal::StatusDetails {kind:Details::Change,..})) && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !ev.keystroke.modifiers.alt {
            match key { "d" => return self.run(CommandId::ShowChangeDiff,window,cx), "r" => return self.run(CommandId::RevertChange,window,cx), _=>{} }
        }
        if let Some(Modal::StatusDetails { text, kind, .. }) = &self.modal {
            if *kind == Details::Sql && key == "m" && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !ev.keystroke.modifiers.alt {
                self.modal = Some(Modal::CommandGroup { group: CommandGroup::Sql, at: 1 }); cx.notify(); return;
            }
            let commit = *kind == Details::Commit;
            let copy = key == "c" && (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform);
            if copy && commit {
                self.run(CommandId::CopyRevision, window, cx);
            } else if copy {
                self.dispatch(Command::CopyText(text.clone()), cx);
                self.mark_copied(cx);
            } else if matches!(key, "escape" | "enter" | "f2") {
                self.close_modal(cx);
            } else if let Some(l) = self.modal_layout() {
                let max = l.lines.len().saturating_sub(l.visible);
                let step = l.visible.saturating_sub(1).max(1);
                self.modal_scroll.set(match key {
                    "up" => l.first.saturating_sub(1),
                    "down" => (l.first + 1).min(max),
                    "pageup" => l.first.saturating_sub(step),
                    "pagedown" => (l.first + step).min(max),
                    "home" => 0,
                    "end" => max,
                    _ => l.first,
                });
            }
            return;
        }
        if let Some(Modal::Themes { ids, at }) = &mut self.modal {
            let last = ids.len().saturating_sub(1);
            *at = (*at).min(last);
            match key {
                "escape" => self.close_modal(cx),
                "enter" => self.modal_accept(window, cx),
                "up" | "down" | "home" | "end" | "pageup" | "pagedown" => {
                    *at = match key {
                        "up" => at.saturating_sub(1),
                        "down" => (*at + 1).min(last),
                        "home" => 0,
                        "end" => last,
                        "pageup" => at.saturating_sub(8),
                        "pagedown" => (*at + 8).min(last),
                        _ => *at,
                    };
                    let id = ids.get(*at).map(|(id, _)| id.clone());
                    self.dispatch(Command::PreviewTheme(id), cx);
                }
                _ => {}
            }
            return;
        }
        if let Some(Modal::CommandGroup { group, .. }) = &self.modal
            && matches!(key, "left" | "escape")
        {
            let parent = group.menu_parent();
            let at = self.session.menu(parent).iter().position(|row| row.target == MenuTarget::Group(*group)).unwrap_or(0);
            self.modal = Some(match parent { Some(group) => Modal::CommandGroup { group, at }, None => Modal::AppMenu { at } });
            return;
        }
        if key == "right" {
            let menu = match self.modal.as_ref() {
                Some(Modal::AppMenu { at }) => Some((None, *at)),
                Some(Modal::CommandGroup { group, at }) => Some((Some(*group), *at)),
                _ => None,
            };
            if let Some((group, at)) = menu {
                if self.session.menu(group).get(at).is_some_and(|row| matches!(row.target, MenuTarget::Group(_))) { self.modal_accept(window, cx); }
                return;
            }
        }
        if matches!(self.modal, Some(Modal::LanguageServer { .. })) && key == "c"
            && (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform) && !ev.keystroke.modifiers.alt
        {
            self.run(CommandId::CopyServerDetails, window, cx);
            return;
        }
        if let Some(Modal::ServerRuntime { path, at }) = &mut self.modal {
            if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform {
                if key == "v" && let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    path.push_str(text.trim()); *at = 0;
                } else if key == "a" { path.clear(); *at = 0; }
                return;
            }
            match key {
                "escape" => { self.close_modal(cx); return; }
                "backspace" => { path.pop(); *at = 0; return; }
                "enter" => { self.modal_accept(window, cx); return; }
                "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {},
                _ => {
                    if let Some(text) = ev.keystroke.key_char.as_ref().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)) { path.push_str(text); *at = 0; }
                    return;
                }
            }
        }
        // The Git Branches popup: typing filters, Up/Down move, Enter checks out (or opens a worktree), Right shows the
        // row's actions, Escape closes.
        // The Git prompts take a paste (a commit id, a branch name): its first line.
        let paste = (key == "v" && (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform)).then(|| cx.read_from_clipboard().and_then(|c| c.text())).flatten()
            .map(|t| t.lines().next().unwrap_or_default().trim().to_string());
        // So does the Git Branches popup's filter (a commit id to compare with).
        if let (Some(text), Some(Modal::Branches { query, at })) = (&paste, &mut self.modal) {
            if !text.is_empty() { self.branch_hits_valid = false; }
            query.push_str(text);
            *at = 0;
            return cx.notify();
        }
        if let Some(Modal::Branches { query, at }) = self.modal.clone() {
            let rows = self.session.state().branch_rows(&query);
            let last = rows.len().saturating_sub(1);
            let at = at.min(last);
            let page = if matches!(key, "pageup" | "pagedown") {
                self.modal_layout().map_or(8, |l| l.lines.iter().skip(l.first).take(l.visible)
                    .filter_map(|(row, ..)| (*row != usize::MAX).then_some(*row)).collect::<std::collections::BTreeSet<_>>().len().saturating_sub(1).max(1))
            } else { 1 };
            let typed = ev.keystroke.key_char.clone().filter(|_| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform);
            let set = |query: String, at: usize| Some(Modal::Branches { query, at });
            if matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown") { self.branch_hits_valid = false; }
            match key {
                "escape" => self.close_modal(cx),
                "up" => self.modal = set(query, at.saturating_sub(1)),
                "down" => self.modal = set(query, (at + 1).min(last)),
                "pageup" => self.modal = set(query, at.saturating_sub(page)),
                "pagedown" => self.modal = set(query, (at + page).min(last)),
                "home" => self.modal = set(query, 0),
                "end" => self.modal = set(query, last),
                // a folder opens on → and closes on ←, as a tree's do
                "right" | "left" if rows.get(at).is_some_and(|r| matches!(r.target, code_core::branches::BranchTarget::Folder(..)) && r.open == (key == "left")) => {
                    if let Some(code_core::branches::BranchTarget::Folder(section, name)) = rows.get(at).map(|r| r.target.clone()) { self.dispatch(Command::ToggleBranchFolder(section, name), cx); }
                    self.modal = set(query, at);
                }
                "right" | "enter" if key == "right" || ev.keystroke.modifiers.alt => self.modal = match rows.get(at) {
                    Some(r) if !self.session.branch_actions(&r.target).is_empty() => Some(Modal::BranchMenu { target: r.target.clone(), label: r.label.clone(), at: 0, query, row: at }),
                    _ => set(query, at),
                },
                "enter" => {
                    self.modal = set(query, at);
                    self.modal_accept(window, cx);
                },
                "backspace" => {
                    if !query.is_empty() { self.branch_hits_valid = false; }
                    self.modal = set(query.chars().take(query.chars().count().saturating_sub(1)).collect(), 0);
                },
                _ => {
                    if let Some(text) = typed.filter(|t| !t.chars().any(char::is_control)) {
                        if !text.is_empty() { self.branch_hits_valid = false; }
                        self.modal = set(query + &text, 0);
                    }
                }
            }
            return cx.notify();
        }
        if let Some(Modal::BranchMenu { target, label, at, query, row }) = self.modal.clone() {
            let last = self.session.branch_actions(&target).len().saturating_sub(1);
            match key {
                "escape" | "left" => self.modal = Some(Modal::Branches { query, at: row }),
                "up" => self.modal = Some(Modal::BranchMenu { target, label, at: at.saturating_sub(1), query, row }),
                "down" => self.modal = Some(Modal::BranchMenu { target, label, at: (at + 1).min(last), query, row }),
                "enter" | "right" => self.modal_accept(window, cx),
                _ => {}
            }
            return cx.notify();
        }
        if let (Some(text), Some(Modal::NewBranch { name: input, error, .. } | Modal::Revision { input, error, .. })) = (&paste, &mut self.modal) {
            input.push_str(text);
            *error = None;
            return cx.notify();
        }
        // A new branch's name: typing edits it, Tab turns Check out on or off, Enter makes it, Escape cancels.
        if let Some(Modal::NewBranch { from, name, checkout, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "backspace" => {
                    name.pop();
                    *error = None;
                }
                "tab" => *checkout = !*checkout,
                "enter" => match self.session.validate_branch_name(name) {
                    Ok(()) => {
                        let (name, from, checkout) = (name.trim().to_string(), from.clone(), *checkout);
                        self.modal = None;
                        self.dispatch(Command::NewBranch { name, from, checkout }, cx);
                    }
                    Err(e) => *error = Some(e),
                },
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)) {
                        name.push_str(&text);
                        *error = None;
                    }
                }
            }
            return cx.notify();
        }
        if let (Some(text), Some(Modal::Create { name: input, error, .. } | Modal::Relocate { input, error, .. })) = (&paste, &mut self.modal) {
            input.push_str(text);
            *error = None;
            return cx.notify();
        }
        // A delete waits for its confirmation: Enter deletes (unless the core refuses), Escape cancels, nothing else acts.
        if let Some(Modal::ConfirmDelete { removal, from, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "enter" => match self.session.delete_refusal(*removal, &*from) {
                    Some(why) => *error = Some(why),
                    None => {
                        let (removal, from) = (*removal, from.clone());
                        self.modal = None;
                        self.dispatch(Command::DeleteEntry { removal, from }, cx);
                    }
                },
                _ => {}
            }
            return cx.notify();
        }
        if let Some(Modal::PasteEntry { request, name, selected, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "a" if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform => *selected = true,
                "backspace" => { if *selected { name.clear(); } else { name.pop(); } *selected = false; *error = None; },
                "enter" => match self.session.paste_entry_refusal(request, name.trim()) {
                    Some(why) => *error = Some(why),
                    None => {
                        let (request, name) = (request.clone(), name.trim().to_string());
                        self.modal = None;
                        self.dispatch(Command::PasteExplorerEntry { request, name }, cx);
                    }
                },
                _ => {
                    let text = paste.clone().or_else(|| ev.keystroke.key_char.clone().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)));
                    if let Some(text) = text { if *selected { name.clear(); } *selected = false; name.push_str(&text); *error = None; }
                }
            }
            return cx.notify();
        }
        // An entry's new name or folder: typing edits it, Enter moves it, Escape cancels.
        if let Some(Modal::Relocate { kind, from, input, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "backspace" => {
                    input.pop();
                    *error = None;
                }
                "enter" => match self.session.relocate_refusal(*kind, &*from, input) {
                    Some(why) => *error = Some(why),
                    None => {
                        let (kind, from, input) = (*kind, from.clone(), input.clone());
                        self.modal = None;
                        self.dispatch(Command::RelocateEntry { kind, from, input }, cx);
                    }
                },
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)) {
                        input.push_str(&text);
                        *error = None;
                    }
                }
            }
            return cx.notify();
        }
        // A new file or folder's name: typing edits it, Enter creates it, Escape cancels.
        if let Some(Modal::Create { kind, dir, name, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "backspace" => {
                    name.pop();
                    *error = None;
                }
                "enter" => match self.session.create_refusal(dir, name.trim()) {
                    Some(why) => *error = Some(why),
                    None => {
                        let (kind, dir, name) = (*kind, dir.clone(), name.trim().to_string());
                        self.modal = None;
                        // A created file opens; the keys go to it, not the explorer.
                        if kind == code_core::create::Kind::File { self.tree_focus = false; self.results_focus = false; }
                        self.dispatch(Command::CreateEntry { kind, dir: dir.into(), name }, cx);
                    }
                },
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)) {
                        name.push_str(&text);
                        *error = None;
                    }
                }
            }
            return cx.notify();
        }
        if let Some(Modal::Revision { input, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "backspace" => {
                    input.pop();
                    *error = None;
                }
                "enter" => match self.session.validate_revision(input) {
                    Ok(_) => {
                        let rev = input.trim().to_string();
                        self.modal = None;
                        self.dispatch(Command::Checkout(lenz_content::branches::Target::Detached(rev)), cx);
                    }
                    Err(e) => *error = Some(e),
                },
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)) {
                        input.push_str(&text);
                        *error = None;
                    }
                }
            }
            return cx.notify();
        }
        // Open Recent Project: typing filters (the shared field), Up/Down move, Enter opens here, Ctrl+Enter in a new project tab.
        if let Some(Modal::Recent { query, at }) = self.modal.clone() {
            let found = self.recent_projects(&query);
            let last = found.len().saturating_sub(1);
            let at = at.min(last);
            let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
            let set = |query: String, at: usize| Some(Modal::Recent { query, at });
            match key {
                "escape" => self.modal = None,
                "up" => self.modal = set(query, at.saturating_sub(1)),
                "down" => self.modal = set(query, (at + 1).min(last)),
                "enter" if ctrl => {
                    self.modal = None;
                    if let Some(project) = found.into_iter().nth(at) { cx.emit(ProjectRequest::OpenFolder(project.path)); }
                }
                "enter" => {
                    self.modal = set(query, at);
                    self.modal_accept(window, cx);
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        // New Scratch File's kinds: typing filters (the shared field), Up/Down/Page move, Enter creates, Escape closes.
        if let Some(Modal::NewScratch { query, at }) = self.modal.clone() {
            let last = code_core::scratch::matching(&query).len().saturating_sub(1);
            let at = at.min(last);
            let set = |at: usize| Some(Modal::NewScratch { query: query.clone(), at });
            match key {
                "escape" => self.modal = None,
                "up" => self.modal = set(at.saturating_sub(1)),
                "down" => self.modal = set((at + 1).min(last)),
                "pageup" => self.modal = set(at.saturating_sub(10)),
                "pagedown" => self.modal = set((at + 10).min(last)),
                "enter" => {
                    self.modal = set(at);
                    self.modal_accept(window, cx);
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        // A list of places: typing filters, Up/Down move, Enter goes there, F6 forgets, Escape back to the text.
        if let Some(Modal::Places { list, query, at }) = self.modal.clone() {
            let rows = self.session.state().place_rows(list, &query);
            let last = rows.len().saturating_sub(1);
            let at = at.min(last);
            let typed = ev.keystroke.key_char.clone().filter(|_| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform);
            let set = |query: String, at: usize| Some(Modal::Places { list, query, at });
            match key {
                "escape" => self.modal = None,
                "up" => self.modal = set(query, at.saturating_sub(1)),
                "down" => self.modal = set(query, (at + 1).min(last)),
                "home" => self.modal = set(query, 0),
                "end" => self.modal = set(query, last),
                "enter" => {
                    self.modal = set(query, at);
                    self.modal_accept(window, cx);
                }
                "delete" | "f6" => {
                    if let Some(row) = rows.into_iter().nth(at) {
                        self.dispatch(Command::ForgetPlace(row.place), cx);
                        let left = self.session.state().place_rows(list, &query).len();
                        self.modal = set(query, at.min(left.saturating_sub(1)));
                    }
                }
                "backspace" => self.modal = set(query.chars().take(query.chars().count().saturating_sub(1)).collect(), 0),
                _ => {
                    if let Some(text) = typed {
                        self.modal = set(query + &text, 0);
                    }
                }
            }
            cx.notify();
            return;
        }
        if matches!(self.modal, Some(Modal::Mnemonic)) {
            if key == "escape" {
                self.modal = None;
            } else if let Some(c) = ev.keystroke.key_char.as_deref().and_then(|s| s.chars().next()).filter(|c| c.is_ascii_alphanumeric()) {
                self.modal = None;
                self.dispatch(Command::SetMnemonic(c.to_ascii_uppercase()), cx);
            }
            cx.notify();
            return;
        }
        // A crumb's list: typing filters, Up/Down move, Enter goes there, Escape back to the bar (or the text).
        if let Some(Modal::Siblings { pane, crumb, query, at }) = self.modal.clone() {
            let items = self.sibling_items(pane, crumb, &query);
            let at = at.min(items.len().saturating_sub(1));
            let typed = ev.keystroke.key_char.clone().filter(|_| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform);
            let set = |query: String, at: usize| Some(Modal::Siblings { pane, crumb, query, at });
            match key {
                "escape" => self.modal = None,
                "up" => self.modal = set(query, at.saturating_sub(1)),
                "down" => self.modal = set(query, (at + 1).min(items.len().saturating_sub(1))),
                "enter" => {
                    self.modal = set(query, at);
                    self.modal_accept(window, cx);
                }
                "backspace" => self.modal = set(query.chars().take(query.chars().count().saturating_sub(1)).collect(), 0),
                _ => {
                    if let Some(text) = typed {
                        self.modal = set(query + &text, 0);
                    }
                }
            }
            return;
        }
        // The context menu: Up/Down step over separators, Enter runs, Escape closes.
        if let Some(Modal::Context { entries, at, .. }) = &mut self.modal {
            // As in the application menu: Right opens a submenu, Left or Escape goes back from it.
            let step = match key {
                "enter" => entries.get(*at).copied(),
                "right" => entries.get(*at).copied().filter(|e| matches!(e, MenuEntry::Submenu(_))),
                "left" | "escape" => entries.first().copied().filter(|e| matches!(e, MenuEntry::Back(_))),
                _ => None,
            };
            if step.is_some_and(|entry| self.step_context(entry)) { return; }
            let Some(Modal::Context { entries, at, .. }) = &mut self.modal else { return };
            let commands: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| **e != MenuEntry::Separator).map(|(i, _)| i).collect();
            let here = commands.iter().position(|i| i == at).unwrap_or(0);
            match key {
                "escape" => { self.modal = None; self.terminal_ui.path_context = None; },
                "home" => *at = commands.first().copied().unwrap_or(0),
                "end" => *at = commands.last().copied().unwrap_or(0),
                "up" => *at = commands[here.saturating_sub(1)],
                "down" => *at = commands[(here + 1).min(commands.len() - 1)],
                "enter" => {
                    if let Some(MenuEntry::Command(id)) = entries.get(*at).copied() {
                        self.modal = None;
                        self.run(id, window, cx);
                    }
                }
                _ => {}
            }
            self.reveal_context();
            return;
        }
        if let Some(Modal::Declarations { query, semantic }) = &mut self.modal {
            let typed = ev.keystroke.key_char.clone().filter(|_| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform);
            match key {
                // Syntactic declarations or the language servers' symbols: always labelled for what they are.
                "tab" => *semantic = !*semantic && self.session.disabled(CommandId::Symbols).is_none(),
                "escape" => {
                    self.modal = None;
                    return;
                }
                "enter" => {
                    // Keys go to the results, where arrows preview and Enter opens.
                    self.modal = None;
                    self.results_focus = self.session.state().results().is_some();
                    self.tree_focus &= !self.results_focus;
                    return;
                }
                "backspace" => {
                    query.pop();
                }
                _ => match typed {
                    Some(text) => query.push_str(&text),
                    None => return,
                },
            }
            let (q, semantic) = (query.clone(), *semantic);
            self.results_scroll = 0;
            self.dispatch(if semantic { Command::Symbols(q) } else { Command::FindDeclarations(q) }, cx);
            return;
        }
        if let Some(Modal::GoTo { input, error }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "backspace" => {
                    input.pop();
                }
                "enter" => match lenz_content::goto::parse_line_column(input) {
                    Ok(at) => {
                        self.modal = None;
                        self.dispatch(Command::GoToLine(at), cx);
                    }
                    Err(e) => *error = Some(e.to_string()),
                },
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|t| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !t.chars().any(char::is_control)) {
                        input.push_str(&text);
                    }
                }
            }
            return;
        }
        let metadata_input = matches!(self.modal, Some(Modal::SqlMetadata { .. }));
        let profiles_input = matches!(self.modal, Some(Modal::MavenProfiles { .. }));
        if let Some(Modal::Root { path } | Modal::SqlMetadata { path } | Modal::MavenProfiles { path }) = &mut self.modal {
            match key {
                "escape" => self.modal = None,
                "backspace" => {
                    path.pop();
                }
                "enter" => {
                    let command = if metadata_input { Command::ConfigureSqlMetadata(path.clone()) } else if profiles_input { Command::SetMavenProfiles(path.clone()) } else { Command::SetWorkspaceRoot(Some(PathBuf::from(path.trim())).filter(|p| !p.as_os_str().is_empty())) };
                    self.modal = None;
                    self.dispatch(command, cx);
                }
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|_| !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform) {
                        path.push_str(&text);
                    }
                }
            }
            return;
        }
        if matches!(self.modal, Some(Modal::Search { .. })) && ev.keystroke.modifiers.alt && let Some(option) = match key { "c" => Some(FindOption::Case), "w" => Some(FindOption::Word), "r" => Some(FindOption::Regex), _ => None } {
            self.dispatch(Command::ToggleFindOption(option), cx);
            return;
        }
        let refused = match &self.modal {
            Some(Modal::Search { query, .. }) => self.session.search_refusal(query),
            _ => None,
        };
        // The paste the focused field takes: the clipboard's first line, at the caret.
        let paste = (key == "v" && (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform) && matches!(self.modal, Some(Modal::Search { .. })))
            .then(|| cx.read_from_clipboard().and_then(|c| c.text())).flatten().map(|t| t.lines().next().unwrap_or_default().to_string());
        if let Some(Modal::Search { query, files, in_files, project, selected, caret }) = &mut self.modal {
            use code_core::line_edit::{self, Edit};
            let (mods, empty) = (ev.keystroke.modifiers, query.is_empty());
            let field = if *in_files { &mut *files } else { &mut *query };
            // The focused field's caret: the keys of Search Everywhere's query, and Home/End to its ends.
            let mut at = caret.map_or(field.len(), |c| line_edit::clamp(field, c));
            let edit = navigation::line_edit_key(ev).or(match key {
                "home" if !mods.shift => Some(Edit::Start),
                "end" if !mods.shift => Some(Edit::End),
                _ => None,
            });
            if let Some(edit) = edit {
                line_edit::apply_selected(field, &mut at, selected, edit);
                *caret = Some(at);
                return;
            }
            match key {
                "escape" => self.modal = None,
                "enter" if refused.is_some() => {}
                "a" if mods.control || mods.platform => *selected = !field.is_empty(),
                "home" if mods.shift => *selected = !field.is_empty(),
                "tab" if *project => { *in_files = !*in_files; *selected = false; *caret = None; }
                "v" if paste.is_some() => {
                    if std::mem::take(selected) { field.clear(); at = 0; }
                    line_edit::insert(field, &mut at, paste.as_deref().unwrap_or_default());
                    *caret = Some(at);
                }
                "enter" if !empty => {
                    let scope = match (*project, files.trim()) {
                        (false, _) => SearchIn::ActiveFile,
                        (true, "") => SearchIn::Project,
                        (true, pattern) => SearchIn::Matching(pattern.to_string()),
                    };
                    let query = query.clone();
                    self.modal = None;
                    self.results_scroll = 0;
                    self.dispatch(Command::Search { query, scope }, cx);
                    // Keys go to the results only when a search actually started.
                    self.results_focus = self.session.state().results().is_some();
                    self.tree_focus &= !self.results_focus;
                }
                _ => {
                    if let Some(text) = ev.keystroke.key_char.clone().filter(|_| !mods.control && !mods.platform) {
                        if std::mem::take(selected) { field.clear(); at = 0; }
                        line_edit::insert(field, &mut at, &text);
                        *caret = Some(at);
                    }
                }
            }
            return;
        }
        let len = match &self.modal {
            // Handled above.
            Some(Modal::Tools { .. } | Modal::StatusDetails { .. } | Modal::Navigation { .. } | Modal::Search { .. } | Modal::Declarations { .. } | Modal::Root { .. } | Modal::SqlMetadata { .. } | Modal::MavenProfiles { .. } | Modal::Context { .. } | Modal::OpenPath { .. } | Modal::GoTo { .. } | Modal::Siblings { .. } | Modal::Places { .. } | Modal::Recent { .. } | Modal::Mnemonic | Modal::Branches { .. } | Modal::BranchMenu { .. } | Modal::NewBranch { .. } | Modal::Revision { .. } | Modal::Create { .. } | Modal::PasteEntry { .. } | Modal::SaveAs { .. } | Modal::NewScratch { .. } | Modal::RenameTerminal { .. } | Modal::WorkspaceInput { .. } | Modal::Relocate { .. } | Modal::ConfirmDelete { .. } | Modal::Keymap { .. } | Modal::CreateTest { .. } | Modal::RunDialog { .. } | Modal::Evaluate { .. }) => 0,
            Some(Modal::ServerRuntime { .. }) => self.modal_rows().len().saturating_sub(FINDER_HEADER_ROWS),
            Some(Modal::LanguageServer { .. }) => self.server_rows().len(),
            Some(Modal::Commands { .. }) => self.session.command_menu_ids().count(),
            Some(Modal::AppMenu { .. }) => self.session.menu(None).len(),
            Some(Modal::CommandGroup { group, .. }) => self.session.menu(Some(*group)).len(),
            Some(Modal::Themes { ids, .. }) => ids.len(),
            Some(Modal::ScratchFiles { files, query, .. }) => save_as::matching_scratch_files(files, query).count(),
            None => 0,
        };
        // A menu's separator line is passed over in the direction of the move.
        let separators: Vec<bool> = match &self.modal {
            Some(Modal::AppMenu { .. }) => self.session.menu(None),
            Some(Modal::CommandGroup { group, .. }) => self.session.menu(Some(*group)),
            _ => Vec::new(),
        }.iter().map(|row| row.target == MenuTarget::Separator).collect();
        let Some(modal) = &mut self.modal else { return };
        let (Modal::Commands { at } | Modal::AppMenu { at } | Modal::CommandGroup { at, .. } | Modal::LanguageServer { at } | Modal::ServerRuntime { at, .. } | Modal::Themes { at, .. } | Modal::ScratchFiles { at, .. }) = modal else { return };
        // The finder's results may have changed since the highlight moved.
        *at = (*at).min(len.saturating_sub(1));
        let past = |to: usize, back: bool| match separators.get(to) {
            Some(true) if back => to.saturating_sub(1),
            Some(true) => (to + 1).min(len.saturating_sub(1)),
            _ => to,
        };
        match key {
            "escape" => self.close_modal(cx),
            "up" => *at = past(at.saturating_sub(1), true),
            "down" => *at = past((*at + 1).min(len.saturating_sub(1)), false),
            "pageup" => *at = past(at.saturating_sub(10), true),
            "pagedown" => *at = past((*at + 10).min(len.saturating_sub(1)), false),
            "enter" => self.modal_accept(window, cx),
            "home" => *at = 0,
            "end" => *at = len.saturating_sub(1),
            _ => {}
        }
    }

    /// Keys while the results panel has focus: rows preview, Enter opens, Escape dismisses. `false` lets the key fall
    /// through.
    fn results_key(&mut self, key: &str, ctrl: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(r) = self.session.state().results() else {
            self.results_focus = false;
            return false;
        };
        // A line's results share its row: moves start from the line's first.
        let at = r.selected().map_or(0, |i| r.line_hits(i).start);
        // Moves go between the results shown (not folded away), in order; from a folded selection, to its neighbours.
        let shown: Vec<usize> = r.rows().iter().filter_map(|row| match row { Row::Hit(i) => Some(*i), _ => None }).collect();
        let (len, page) = (shown.len(), self.panel_list_rows.max(1));
        let here = shown.partition_point(|&i| i < at);
        let on = shown.get(here) == Some(&at) && r.selected().is_some();
        let pick = |k: usize| shown.get(k.min(len.saturating_sub(1))).copied();
        // A call hierarchy: Right unfolds (or steps into the level), Left folds (or steps out), Tab turns it around.
        if let Some(call) = r.call(at).filter(|_| on) {
            let parent = || (0..at).rev().find(|&i| r.call(i).is_some_and(|c| c.depth < call.depth));
            match (key, ctrl) {
                ("right", false) if matches!(call.fold, Fold::Closed | Fold::Failed(_)) => {
                    self.dispatch(Command::ToggleCall(at), cx);
                    return true;
                }
                ("right", false) if call.fold == Fold::Open => {
                    self.dispatch(Command::SelectResult(at + 1), cx);
                    self.reveal_result(at + 1);
                    return true;
                }
                ("left", false) if call.fold == Fold::Open => {
                    self.dispatch(Command::ToggleCall(at), cx);
                    return true;
                }
                ("left", false) => {
                    if let Some(p) = parent() {
                        self.dispatch(Command::SelectResult(p), cx);
                        self.reveal_result(p);
                    }
                    return true;
                }
                ("tab", false) => {
                    let other = match r.hierarchy_direction().map(Direction::other) {
                        Some(Direction::Callers) => CommandId::CallHierarchyCallers,
                        Some(Direction::Supertypes) => CommandId::TypeHierarchySupertypes,
                        Some(Direction::Subtypes) => CommandId::TypeHierarchySubtypes,
                        Some(Direction::Upstream) => CommandId::DbtUpstream,
                        Some(Direction::Downstream) => CommandId::DbtDownstream,
                        Some(Direction::Callees) | None => CommandId::CallHierarchyCallees,
                    };
                    self.run(other, window, cx);
                    return true;
                }
                _ => {}
            }
        }
        let to = match (key, ctrl) {
            ("up", false) => pick(here.saturating_sub(1)),
            ("down", false) => pick(if on { here + 1 } else { here }),
            ("pageup", false) => pick(here.saturating_sub(page)),
            ("pagedown", false) => pick(here + page),
            ("home", false) => pick(0),
            ("end", false) => pick(len.saturating_sub(1)),
            // A project's tree: Left folds the selection's file, then each folder out; Right unfolds them.
            ("left", false) if r.grouped() && r.selected().is_some() => {
                let unfolded = r.groups_of(at).into_iter().rev().find(|g| !r.is_folded(g));
                if let Some(g) = unfolded {
                    self.dispatch(Command::ToggleResultGroup(g), cx);
                }
                return true;
            }
            ("right", false) if r.grouped() && !on && r.selected().is_some() => {
                self.dispatch(Command::RevealResult(at), cx);
                self.reveal_result(at);
                return true;
            }
            ("enter", false) => {
                self.dispatch(Command::OpenResult(at), cx);
                return true;
            }
            // A pending definition is cancelled first; the next Escape hides the results (Show / Hide Results brings
            // them back).
            ("escape", false) if self.session.state().asking().is_some() => {
                self.dispatch(Command::CancelSemantic, cx);
                return true;
            }
            // A project search still running is stopped first, keeping what it found.
            ("escape", false) if self.session.disabled(CommandId::StopSearch).is_none() => {
                self.run(CommandId::StopSearch, window, cx);
                return true;
            }
            ("escape", false) => {
                self.run(CommandId::ToggleResults, window, cx);
                return true;
            }
            // An outline's two views: syntactic declarations, or the language server's symbols.
            ("tab", false) if r.results_kind() == code_core::search::ResultsKind::Outline && self.session.disabled(CommandId::FileSymbols).is_none() => {
                self.run(CommandId::FileSymbols, window, cx);
                return true;
            }
            ("tab", false) if r.results_kind() == code_core::search::ResultsKind::FileSymbols => {
                self.run(CommandId::Outline, window, cx);
                return true;
            }
            _ => return false,
        };
        if let Some(to) = to {
            self.dispatch(Command::SelectResult(to), cx);
            self.reveal_result(to);
        }
        true
    }

    /// A row of the results list: a code line, or in the Debug window as tall as the variables' rows beside it.
    fn panel_row_h(&self) -> f32 { if self.debug_panel_shown() { debug_panel::pane_row_h() } else { line_h() } }

    /// Scroll the list so result `i`'s row is in view (unless it is folded away).
    fn reveal_result(&mut self, i: usize) {
        let Some(i) = self.session.state().results().and_then(|r| r.row_of_hit(i)) else { return };
        let rows = self.panel_list_rows.max(1);
        if i < self.results_scroll {
            self.results_scroll = i;
        } else if i >= self.results_scroll + rows {
            self.results_scroll = i + 1 - rows;
        }
    }

    /// The visible result rows and the preview's rows: the selected match's line with context, the match emphasized
    /// over the file's syntax colours. A project's text matches show as a tree: folders, files, then each match's
    /// line number and text.
    pub fn panel_contents(&mut self, list_rows: usize, preview_rows: usize) -> (Vec<ResultRow>, Vec<TextRow>) {
        let Some(r) = self.session.state().results() else { return (Vec::new(), Vec::new()) };
        let palette = self.session.state().palette();
        // Keep the scroll within the rows (they may have been replaced, grown or folded).
        self.results_scroll = self.results_scroll.min(r.rows().len().saturating_sub(list_rows.max(1)));
        let (selected, grouped) = (r.selected(), r.grouped());
        let (match_bg, match_fg) = match_colors(palette);
        // Lines shown without colours yet: the core makes them off the UI thread.
        let mut uncoloured = Vec::new();
        let list: Vec<ResultRow> = r
            .rows()
            .iter()
            .enumerate()
            .skip(self.results_scroll)
            .take(list_rows)
            .map(|(at, row)| {
                let depth = r.row_depth(at);
                // A folder or file of the tree: its icon and name, then how many results it holds, dimmed.
                let node = |label: &str, icon: icons::Icon, open: bool, count: usize| {
                    let count = format!("  {count}");
                    let fg = vec![(label.len()..label.len() + count.len(), palette.dim)];
                    ResultRow { label: format!("{label}{count}"), highlights: Vec::new(), selected: false, stale: false, fg, depth, node: Some((icon, open)), hit: None }
                };
                let i = match row {
                    Row::Dir { label, count, open, .. } => return node(&format!("{label}/"), icons::folder(*open), *open, *count),
                    Row::File { path, count, open } => {
                        let (name, _) = r.file_label(path);
                        return node(name, icons::file(name), *open, *count);
                    }
                    Row::Hit(i) => *i,
                };
                let h = &r.hits()[i];
                let stale = if r.is_stale(i) { "  (changed since)" } else { "" };
                let line = r.line_hits(i);
                // A debug view's frame outside the project (Rails', a gem's) is dimmed, as RubyMine's library frames.
                let base = ResultRow { label: String::new(), highlights: Vec::new(), selected: selected.is_some_and(|s| line.contains(&s)), stale: r.is_stale(i), fg: Vec::new(), depth: 0, node: None, hit: Some(i) };
                // A debug view row with a detail (a frame's place, the threads): its name, then the detail dimmed.
                if let Some(at) = self.session.state().debug_hit_detail(i) {
                    let (text, _) = display::display_line(&h.text);
                    let at = at.min(text.len());
                    let dim_from = if self.session.state().debug_hit_dim(i) { 0 } else { at };
                    return ResultRow { label: text.clone(), fg: vec![(dim_from..text.len(), palette.dim)], stale: false, ..base };
                }
                if let Some(call) = r.call(i) {
                    // A call: indented by depth, its fold mark, kind and name, then the call site.
                    let mark = match call.fold {
                        Fold::Open => "▾",
                        Fold::Closed | Fold::Failed(_) => "▸",
                        Fold::Loading => "…",
                        Fold::Recursive => "↻",
                        Fold::Leaf => "·",
                    };
                    let kind = if call.label.is_empty() { String::new() } else { format!("{} ", call.label) };
                    let head = format!("{}{mark} {kind}", "  ".repeat(call.depth as usize));
                    let path = r.shown_path(&h.path);
                    let count = if call.calls > 1 { format!(" ×{}", call.calls) } else { String::new() };
                    let mut tail = format!("{count}  {path}:{}", h.line + 1);
                    match &call.fold {
                        Fold::Failed(why) => tail += &format!("  failed: {why}"),
                        Fold::Loading => tail += "  loading…",
                        _ if call.more > 0 => tail += &format!("  (+{} more not shown)", call.more),
                        // An empty type level says so at its root.
                        Fold::Leaf if call.depth == 0 => match r.hierarchy_direction() {
                            Some(Direction::Subtypes) => tail += "  — No subtypes",
                            Some(Direction::Supertypes) => tail += "  — No supertypes",
                            Some(Direction::Upstream) => tail += "  — It needs nothing",
                            Some(Direction::Downstream) => tail += "  — Nothing uses it",
                            Some(Direction::Callers | Direction::Callees) | None => {}
                        },
                        _ => {}
                    }
                    let name = head.len()..head.len() + call.name.len();
                    let fg = vec![(0..head.len(), palette.dim), (name.end..name.end + tail.len(), palette.dim)];
                    return ResultRow { label: format!("{head}{}{tail}{stale}", call.name), highlights: vec![name], fg, ..base };
                }
                if let Some((kind, depth)) = h.decl {
                    // A declaration: its kind and name (indented by nesting in an outline), then where it is.
                    let outline = matches!(r.results_kind(), code_core::search::ResultsKind::Outline | code_core::search::ResultsKind::FileSymbols);
                    let indent = if outline { "  ".repeat(depth as usize) } else { String::new() };
                    // An impl block's name already starts with `impl`.
                    let head = match kind {
                        lenz_content::highlight::DeclKind::Impl => indent,
                        _ => format!("{indent}{} ", code_core::semantics::kind_label(kind, &h.path)),
                    };
                    let place = match outline {
                        true => format!("  :{}", h.line + 1),
                        _ => format!("  {}:{}", r.shown_path(&h.path), h.line + 1),
                    };
                    let (name, _) = display::display_line(&h.text);
                    let hl = head.len()..head.len() + name.len();
                    return ResultRow { label: format!("{head}{name}{place}{stale}"), highlights: vec![hl], ..base };
                }
                // A line: under its file its number then its text without the indentation, every result on it
                // emphasized; else its place first.
                // A row that is not a place (the debug view's variables and console) has no place to show.
                let prefix = if grouped { format!("{:>4}  ", h.line + 1) } else { r.location(i).map(|l| format!("{l}: ")).unwrap_or_default() };
                let (shown, map) = display::display_line(&h.text);
                let lead = map[h.indent().min(map.len() - 1)];
                // A long line starts a little before its match, after `…`, so the match is in view.
                let room = (((self.panel_list_w.min(self.width - self.sidebar_w) - 8.0) / self.char_w).max(0.0) as usize)
                    .saturating_sub(2 * depth + prefix.len() + stale.len());
                let range = map[h.range.start.min(map.len() - 1)]..map[h.range.end.min(map.len() - 1)];
                let start = if h.range.end <= h.text.len() { code_core::search::clip_start(&shown, lead, range, room) } else { lead };
                let ellipsis = if start > lead { "…" } else { "" };
                let head = prefix.len() + ellipsis.len();
                let at = |b: usize| (head + map[b.min(map.len() - 1)]).saturating_sub(start).max(head);
                let hls: Vec<_> = r.hits()[line].iter().filter(|h| h.range.end <= h.text.len()).map(|h| at(h.range.start)..at(h.range.end)).collect();
                let spans = r.line_spans(i).unwrap_or_else(|| {
                    uncoloured.push(i);
                    &[]
                });
                let fg = hls.iter().map(|m| (m.clone(), match_fg))
                    .chain([(0..head, palette.dim)])
                    .chain(spans.iter().map(|(sr, c)| (at(sr.start)..at(sr.end), palette.syntax_color(*c))))
                    .collect();
                ResultRow { label: format!("{prefix}{ellipsis}{}{stale}", &shown[start..]), highlights: hls, fg, depth, ..base }
            })
            .collect();
        let preview = match (r.preview(), selected.and_then(|i| r.hits().get(i))) {
            (Some(p), Some(hit)) if preview_rows > 0 => {
                let doc = &p.doc;
                let first = hit.line.saturating_sub(preview_rows / 2).min(doc.line_count().saturating_sub(preview_rows));
                let end = (first + preview_rows).min(doc.line_count());
                let spans = p.highlights().map(|h| h.spans(first..end)).unwrap_or_default();
                (first..end)
                    .enumerate()
                    .map(|(n, l)| {
                        let (text, map) = display::display_line(doc.line(l));
                        let at = |b: usize| map[b.min(map.len() - 1)];
                        // Emphasize only where the line still reads as it did when searched.
                        let same = l == hit.line
                            && match hit.decl {
                                Some(_) => doc.line(l).get(hit.range.clone()) == Some(&*hit.text),
                                None => doc.line(l).chars().zip(hit.text.chars()).all(|(a, b)| a == b),
                            };
                        let found = same.then(|| at(hit.range.start)..at(hit.range.end));
                        let fg = found.iter().map(|m| (m.clone(), match_fg))
                            .chain(spans.get(n).into_iter().flatten().map(|(sr, c)| (at(sr.start)..at(sr.end), palette.syntax_color(*c))))
                            .collect();
                        let bg = found.into_iter().map(|m| (m, match_bg)).collect();
                        TextRow { y: n as f32, number: l as u32 + 1, text, fg, bg, selected: None, caret: None, extra: Vec::new() }
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        if !uncoloured.is_empty() {
            self.session.dispatch(Command::ColourResults(uncoloured));
        }
        (list, preview)
    }

    /// The heading's buttons (Stop, Rerun, Collapse or Expand, Hide, ×), right-aligned in the panel's first row.
    pub fn results_buttons(&self) -> Vec<(Bounds<Pixels>, CommandId, &'static str)> {
        if self.panel_top == f32::MAX { return Vec::new(); }
        if self.debug_panel_shown() { return self.debug_toolbar_buttons() }
        self.heading_buttons(0.0, self.width, self.panel_top, self.session.results_controls())
    }

    /// The panel's heading as one line: what was searched, how far it got and its limits, and the keys.
    pub fn results_status(&self) -> Option<String> {
        let h = self.session.results_header()?;
        Some([h.title, h.detail, h.hint].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" — "))
    }

    /// Speed-search input stays in the explorer before editor key bindings can use it.
    fn explorer_search_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.tree_focus { return false; }
        let active = !self.session.state().explorer_search().query().is_empty();
        let Some(input) = lenz_gpui::tree::search_input(&ev.keystroke, active) else { return false };
        self.remember_explorer();
        self.dispatch(Command::ExplorerSearch(input), cx);
        true
    }

    /// Keys while the project tree has focus; `false` lets the key fall through to the text.
    fn tree_key(&mut self, key: &str, ctrl: bool, shift: bool, cx: &mut Context<Self>) -> bool {
        use lenz_content::tree::{Action, Key};
        if ctrl { return false; }
        let at = self.tree_at();
        match lenz_gpui::tree::key(key) {
            // The page keys reach the text (the terminal's explorer pages its rows).
            Some(Key::PageUp | Key::PageDown) => return false,
            Some(key) => match lenz_content::tree::action(self.session.state().tree_rows(), at, key, self.tree_rows) {
                Action::Select(i) if shift => self.tree_extend(i, cx),
                Action::Select(i) => self.tree_move(i),
                Action::Toggle(_) | Action::Open(_) if key == Key::Enter => {
                    let row = self.session.state().tree_rows().nth(at).map(|row| (row.path.clone(), row.dir.is_none()));
                    self.activate_row(at, false, cx);
                    if let Some((path, file)) = row {
                        // An opened file leaves the keys in the explorer, as IntelliJ's Project view does (Escape gives
                        // them to the text). A narrow window shows the explorer only while it has the keys, so there the
                        // opened file takes them; browse/retry/up rows always keep them.
                        if file && self.width < 320.0 && !self.session.state().archive_tree().is_virtual(&path) { self.tree_focus = false; }
                        self.focus_archive_member(&path);
                    }
                }
                Action::Toggle(i) | Action::Open(i) => self.activate_row(i, false, cx),
                // an archive's virtual row climbs to its listing
                Action::Parent(_) | Action::Nothing if key == Key::Left && self.archive_parent_key(cx) => {}
                // a file or a closed folder: its enclosing folder closes; the keys never reach the text
                Action::Parent(i) => self.activate_row(i, false, cx),
                Action::Nothing => {}
            },
            None => match key {
                "escape" if !self.session.state().tree_marks().is_empty() => self.dispatch(Command::ClearTreeMarks, cx),
                // Space selects the highlighted entry with the others, or takes it out, as in the terminal.
                "space" => {
                    let path = self.session.state().tree_rows().nth(at).map(|r| r.path.clone());
                    if let Some(path) = path {
                        self.dispatch(Command::MarkTreeRow { path, selected: None }, cx);
                    }
                }
                "escape" => self.tree_focus = false,
                _ => return false,
            },
        }
        cx.notify();
        true
    }

    /// Extend the selection by `motion` and scroll so its head stays visible.
    fn extend(&mut self, motion: Motion, cx: &mut Context<Self>) {
        self.dispatch(Command::Extend(motion), cx);
    }

    fn on_wheel(&mut self, ev: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.double_shift.interrupt();
        if let Some(Modal::Navigation { at, .. }) = self.modal {
            let len = self.session.state().navigation().map_or(0, |n| n.rows.len());
            let visible = self.navigation_visible(len);
            self.modal_first(at, at..at.saturating_add(1), len, visible);
            let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / (line_h() * 2.0), ScrollDelta::Lines(l) => -l.y * 3.0 };
            self.scroll_modal(delta, len.saturating_sub(visible));
            return cx.notify();
        }
        if let Some(Modal::Context { scroll, .. }) = &mut self.modal {
            let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y), ScrollDelta::Lines(l) => -l.y * line_h() };
            *scroll += delta;
            self.clamp_context();
            return cx.notify();
        }
        if self.evaluate_wheel(ev, cx) || self.run_dialog_wheel(ev, cx) || self.tools_wheel(ev, cx) { return; }
        if self.modal.is_some() {
            if let Some(layout) = self.form_layout() {
                let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(l) => -l.y * 3.0 };
                self.scroll_modal(delta, layout.max_scroll);
            } else if let Some(layout) = self.modal_layout() {
                let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(l) => -l.y * 3.0 };
                self.scroll_modal(delta, layout.lines.len().saturating_sub(layout.visible));
            }
            return cx.notify();
        }
        if self.test_panel_wheel(ev, cx) || self.terminal_wheel(ev, cx) { return; }
        if self.debug_pane_wheel(ev, cx) { return; }
        if self.csv_wheel(ev, cx) { return; }
        self.link = None; // the text moves under the pointer; the next move finds it again
        // Over the documentation popup the wheel scrolls it; elsewhere it closes it.
        if self.session.state().completion().is_some() && self.completion_doc_drawn.is_some_and(|b|b.contains(&ev.position)) {
            if let Some(d)=&mut self.completion_doc {
            let dy = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y), ScrollDelta::Lines(l) => -l.y * 3.0 * line_h() };
            d.top = (d.top + dy).clamp(0.0, (d.layout.height - f32::from(d.bounds.size.height)).max(0.0));
            }
            return cx.notify();
        }
        if let Some(d) = self.doc_popup.as_mut().filter(|d| d.bounds.contains(&ev.position)) {
            let dy = match ev.delta {
                ScrollDelta::Pixels(p) => -f32::from(p.y),
                ScrollDelta::Lines(l) => -l.y * 3.0 * line_h(),
            };
            d.top = (d.top + dy).clamp(0.0, (d.layout.height - f32::from(d.bounds.size.height)).max(0.0));
            return cx.notify();
        }
        if self.session.state().documentation().is_some() {
            self.dispatch(Command::CloseDocumentation, cx);
        }
        #[cfg(feature = "ai")]
        if self.walk_wheel(ev, cx) || self.canvas_wheel(ev, cx) { return; }
        if let Some(l) = self.activity_layout() && l.bounds.contains(&ev.position) {
            let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => -p.y * 3.0 };
            let maximum = l.rows.len().saturating_sub(l.visible);
            self.log_scroll = (self.log_scroll as f32 - delta).clamp(0.0, maximum as f32) as usize;
            return cx.notify();
        }
        if f32::from(ev.position.y) >= self.body_bottom() { return; }
        if let Some(pane) = self.panes.iter().find(|g| (g.bar.0..g.bar.1).contains(&f32::from(ev.position.x))
            && (g.bar.2..g.bar.2 + tabs_h()).contains(&f32::from(ev.position.y))).map(|g| g.pane) {
            let delta = match ev.delta {
                ScrollDelta::Pixels(p) => gpui::point(-f32::from(p.x), -f32::from(p.y)),
                ScrollDelta::Lines(p) => gpui::point(-p.x * line_h() * 3.0, -p.y * line_h() * 3.0),
            };
            let delta = if delta.x.abs() > delta.y.abs() { delta.x } else { delta.y };
            if let Some(scroll) = self.tab_scroll.get_mut(usize::from(pane)) {
                let next = (*scroll + delta).clamp(0.0, self.tab_scroll_max[usize::from(pane)]);
                self.tab_scroll_manual[usize::from(pane)] |= next != *scroll;
                *scroll = next;
                cx.notify();
            }
            return;
        }
        // Over the results panel the wheel scrolls the results.
        if f32::from(ev.position.y) >= self.panel_top {
            let len = self.session.state().results().map_or(0, |r| r.rows().len());
            let max = len.saturating_sub(self.panel_list_rows.max(1));
            self.results_scroll = list_wheel(&mut self.results_wheel, ev.delta, self.results_scroll, max);
            cx.notify();
            return;
        }
        if f32::from(ev.position.x) < self.sidebar_w {
            let max = self.tree_len().saturating_sub(self.tree_rows.max(1));
            self.tree_scroll = list_wheel(&mut self.tree_wheel, ev.delta, self.tree_scroll, max);
            self.tree_reveal = false;
            cx.notify();
            return;
        }
        if let Some(g) = self.panes.iter().find(|g| g.over(ev.position)).copied()
            && g.pane != self.session.state().focused_pane()
        {
            self.dispatch(Command::FocusPane(g.pane), cx);
            self.rows = g.rows;
            self.text_bounds = Some(g.text);
        }
        if let Some(m) = self.focused_markdown() {
            let dy = match ev.delta {
                ScrollDelta::Pixels(p) => -f32::from(p.y),
                ScrollDelta::Lines(l) => -l.y * 3.0 * line_h(),
            };
            // Over the outline rail the wheel scrolls its headings, not the page.
            if let (Some(layout), Some(b)) = (m.layout.clone(), self.text_bounds)
                && layout.on_rail(f32::from(ev.position.x) - f32::from(b.origin.x)) && b.contains(&ev.position)
            {
                let (top, h) = (m.top, f32::from(b.size.height));
                let rail = layout.rail_scrolled(top, h, layout.rail_scroll(top, h, m.rail) + dy);
                let pane = self.session.state().focused_pane() as usize;
                if let Some(m) = self.markdown[pane].as_mut() { m.rail = Some(rail); }
                return cx.notify();
            }
            let to = m.top + dy;
            return self.scroll_preview(self.session.state().focused_pane(), to, cx);
        }
        let delta = lenz_gpui::scroll::shifted(lenz_gpui::scroll::pixels(ev.delta, line_h(), self.char_w), ev.modifiers.shift);
        let pane = self.session.state().focused_pane() as usize;
        let tab = self.session.state().active().and_then(|t| Some((t.id(), self.session.state().view(t.id())?.snapshot().key().version)));
        if self.wheel_tab[pane] != tab || matches!(ev.delta, ScrollDelta::Lines(_)) {
            self.wheel[pane] = Default::default();
            self.wheel_tab[pane] = tab;
        }
        let dx = lenz_gpui::scroll::steps(&mut self.wheel[pane].x, delta.x / self.char_w);
        let rows = lenz_gpui::scroll::steps(&mut self.wheel[pane].y, delta.y / line_h());
        if dx != 0 {
            self.scroll_to_x(self.hscroll() + dx as f32 * self.char_w, cx);
        }
        if rows != 0 {
            self.dispatch(Command::ScrollRows(rows), cx);
        }
        if let Some(t) = self.session.state().active() {
            let at_end = self.wheel[pane].y > 0.0 && self.session.state().view(t.id()).is_some_and(|view| {
                let rows = view.layout_rows(2, self.session.state().wrap_cols(t));
                rows.pending.is_none() && rows.rows.len() < 2
            });
            lenz_gpui::scroll::clamp(&mut self.wheel[pane].y, t.top_line() == 0 && t.top_row() == 0, at_end);
            let at_right = self.wheel[pane].x > 0.0 && t.column() >= self.max_column();
            lenz_gpui::scroll::clamp(&mut self.wheel[pane].x, t.column() == 0, at_right);
        }
    }

    /// Include a partial last column so its final glyph can become fully visible.
    fn max_column(&self) -> usize { (self.max_hscroll() / self.char_w).ceil() as usize }

    fn native_max_scroll(&self, pane: u8, count: usize) -> Option<f32> {
        let state = self.session.state();
        let tab = state.presentation_shown(pane)?;
        let view = state.presentation_view(tab.id())?;
        let g = self.panes.iter().find(|g| g.pane == pane)?;
        let width = (f32::from(g.text.size.width) - g.gutter() - 16.0).max(1.0);
        let cols = state.wrap_cols(tab);
        let layout = view.layout_rows(count, cols);
        if layout.pending.is_some() { return None; }
        let mut rows = layout.rows;
        if state.sticky_scroll() {
            let code_core::layout::Query::Ready(sticky) = view.layout_sticky(code_core::tabs::sticky_cap(count), cols) else { return None };
            for pinned in sticky.iter() {
                let code_core::layout::Query::Ready(Some(row)) = view.layout_row(pinned.line, 0, cols) else { return None };
                rows.push(row);
            }
        }
        let mut widest = 0.0_f32;
        for row in rows {
            let extent = if cols.is_some() {
                self.source.extent_wrapped(pane, &view, row.line, row.display.start)? + row.indent as f32 * self.char_w + if row.last { 2.0 } else { 0.0 }
            } else { self.source.extent(pane, &view, row.line)? };
            widest = widest.max(extent);
        }
        Some((widest - width).max(0.0))
    }

    fn max_hscroll(&self) -> f32 {
        self.native_max_scroll(self.session.state().focused_pane(), self.rows)
            .unwrap_or_else(|| self.hscroll() + self.text_bounds.map_or(self.width, |bounds| f32::from(bounds.size.width)).max(1.0))
    }

    /// Runs a Git Branches row's action.
    fn branch_action(&mut self, target: &code_core::branches::BranchTarget, action: code_core::branches::BranchAction, window: &mut Window, cx: &mut Context<Self>) {
        use code_core::branches::{BranchAction, BranchTarget};
        let _ = window;
        // read before the popup closes: in Compare with Branch…'s list, Enter compares two tips
        let diff = self.session.branch_diff(target, action);
        self.dispatch(Command::CloseBranches, cx);
        match (action, target) {
            (BranchAction::Checkout, t) => {
                if let Some(target) = t.checkout() {
                    self.dispatch(Command::Checkout(target), cx);
                }
            }
            (BranchAction::NewBranchFrom, t) => self.modal = Some(Modal::NewBranch { from: t.rev(), name: String::new(), checkout: true, error: None }),
            (BranchAction::Open, BranchTarget::Worktree(path)) => self.dispatch(Command::OpenWorktree(path.clone()), cx),
            (BranchAction::OpenInNewWindow, BranchTarget::Worktree(path)) => {
                let (make_config, path) = (self.make_config.clone(), path.clone());
                #[cfg(feature = "test-support")]
                self.opened_windows.push(path.clone());
                #[cfg(not(feature = "test-support"))]
                cx.defer(move |cx| open_window(cx, make_config, Some(path)));
                #[cfg(feature = "test-support")]
                let _ = make_config;
            }
            (BranchAction::CompareWithWorkingTree | BranchAction::BranchChanges | BranchAction::CompareWithCurrent, _) => {
                if let Some(diff) = diff {
                    self.git_diff(&diff, cx);
                }
            }
            (BranchAction::CompareWithBranch, t) => if let Some(rev) = t.rev() { self.dispatch(Command::CompareBranchWith(rev), cx) },
            (BranchAction::Open | BranchAction::OpenInNewWindow, _) => {}
            (BranchAction::ToggleFavorite, t) => if let Some(rev) = t.rev() { self.dispatch(Command::ToggleFavoriteBranch(rev), cx) },
        }
        cx.notify();
    }

    /// Starts Lenz Diff on a Git comparison, or shows why not.
    fn git_diff(&mut self, diff: &code_core::branches::GitDiff, cx: &mut Context<Self>) {
        let exe = self.exe();
        let launch = self.session.git_diff_launch(diff, &exe, false);
        self.start(launch, None, cx);
    }

    /// A details dialog's buttons: the core's checkout choices, the commit popup's actions, else Copy and Close.
    pub(crate) fn details_labels(&self, kind: Details) -> Vec<&'static str> {
        match kind {
            Details::Workspace => vec!["Previous (P)", "Next (N)", "Include/exclude", "Apply (A)", "Cancel"],
            Details::Checkout => self.session.checkout_choices().into_iter().map(|c| c.0).collect(),
            Details::Trust => self.session.trust_choices().into_iter().map(|(_, c)| match c {
                code_core::session::TrustChoice::StayRestricted => "Stay Restricted (Esc)",
                code_core::session::TrustChoice::Trust => "Trust (Alt+T)",
                code_core::session::TrustChoice::TrustParent => "Trust Parent Folder (Alt+P)",
            }).collect(),
            Details::Change => vec!["Show Diff (D)", "Revert This Change (R)", "Close"],
            Details::Commit => vec!["Show Diff", self.copy_label("Copy Revision"), "Close"],
            Details::Text => vec![self.copy_label("Copy"), "Close"],
            Details::Terminal { .. } => vec![self.session.state().terminal().prompt().map_or("Confirm", |p| p.accept), "Cancel"],
            Details::Sql => vec!["SQL menu (M)", self.copy_label("Copy"), "Close"],
            Details::External => code_core::external::Choice::ALL.into_iter().map(|choice|choice.label()).collect(),
            Details::Reconcile => code_core::reconcile::Choice::ALL.into_iter().map(|choice|choice.label()).collect(),
            Details::Replace => code_core::save::ReplaceChoice::ALL.into_iter().map(|choice|choice.label()).collect(),
            Details::OpenProject => code_core::projects::OpenChoice::ALL.into_iter().map(|choice|choice.label()).collect(),
            Details::Recovered => code_core::recovery::Choice::ALL.into_iter().map(|choice|choice.label()).collect(),
            Details::Close => [code_core::close::Choice::Save,code_core::close::Choice::Discard,code_core::close::Choice::Cancel].into_iter().map(|c|self.session.close_prompt().map_or(c.label(), |p|p.label(c))).collect(),
        }
    }

    /// The annotation under the pointer, as laid out now (none while a dialog is open).
    pub(crate) fn ann_hovered(&self) -> Option<(u8, TabId, usize)> {
        self.ann_hover.filter(|_| self.modal.is_none()).and_then(|at| self.annotation_at(at))
    }

    /// The blame column under a window point: the pane, its tab and the line whose first row is there.
    fn annotation_at(&self, at: gpui::Point<Pixels>) -> Option<(u8, TabId, usize)> {
        let g = self.panes.iter().find(|g| {
            let (x, left) = (f32::from(at.x), f32::from(g.text.origin.x));
            g.ann > 0.0 && (left - g.ann..left).contains(&x) && at.y >= g.text.origin.y && at.y < g.text.origin.y + g.text.size.height
        })?;
        let state = self.session.state();
        let tab = state.shown(g.pane)?;
        if !self.current_source_geometry(tab) { return None; }
        // Beside a sticky line: that line (the rows under the band are hidden).
        if let Some(&(_, _, line)) = self.sticky_hits.iter().find(|(b, pane, _)| *pane == g.pane && at.y >= b.origin.y && at.y < b.origin.y + b.size.height) {
            return Some((g.pane, tab.id(), line));
        }
        let row = ((f32::from(at.y) - f32::from(g.text.origin.y)) / line_h()).floor() as usize;
        let rows = state.presentation_view(tab.id())?.layout_rows(row + 1, state.wrap_cols(tab)).rows;
        let r = rows.get(row).filter(|r| r.index == 0)?;
        Some((g.pane, tab.id(), r.line))
    }

    /// The value chip under a window point: its pane and its line from 0, as last drawn and where the Walkthrough has nothing
    /// over it.
    fn value_at(&self, at: gpui::Point<Pixels>) -> Option<(u8, usize)> {
        #[cfg(feature = "ai")]
        if self.over_walk(at) { return None; }
        if self.over_documentation(at) { return None; }
        self.value_hits.iter().find(|(b, ..)| b.contains(&at)).map(|&(_, pane, line)| (pane, line))
    }

    /// Whether the documentation popup covers a window point: what is under it there is not the pointer's.
    fn over_documentation(&self, at: gpui::Point<Pixels>) -> bool { self.doc_popup.as_ref().is_some_and(|d| d.bounds.contains(&at)) }

    /// The test run control under the pointer, as laid out now (none while a dialog is open).
    pub(crate) fn run_hovered(&self) -> Option<(u8, code_core::test_results::Control)> {
        self.run_hover.filter(|_| self.modal.is_none()).and_then(|at| self.run_control_at(at))
    }

    /// The test run control under a window point: its pane and the control (on the line whose first row is there, or
    /// on the sticky line pinned there).
    fn run_control_at(&self, at: gpui::Point<Pixels>) -> Option<(u8, code_core::test_results::Control)> {
        let g = self.panes.iter().find(|g| {
            let (x, left) = (f32::from(at.x), f32::from(g.text.origin.x) - g.ann);
            g.run > 0.0 && (left - g.run..left).contains(&x) && at.y >= g.text.origin.y && at.y < g.text.origin.y + g.text.size.height
        })?;
        let state = self.session.state();
        let tab = state.shown(g.pane)?;
        if !self.current_source_geometry(tab) { return None; }
        let line = match self.sticky_hits.iter().find(|(b, pane, _)| *pane == g.pane && at.y >= b.origin.y && at.y < b.origin.y + b.size.height) {
            Some(&(_, _, line)) => line,
            None => {
                let row = ((f32::from(at.y) - f32::from(g.text.origin.y)) / line_h()).floor() as usize;
                let rows = state.presentation_view(tab.id())?.layout_rows(row + 1, state.wrap_cols(tab)).rows;
                rows.get(row).filter(|r| r.index == 0)?.line
            }
        };
        Some((g.pane, state.test_control(tab.id(), line)?))
    }

    /// The line number under a window point where breakpoints are set: its pane and the 0-based line whose first row
    /// (or sticky line) is there. A click on one adds or removes that line's breakpoint, except on the change bar at
    /// their left, which shows the change.
    fn debug_column_at(&self, at: gpui::Point<Pixels>) -> Option<(u8, usize)> {
        let x = f32::from(at.x);
        let g = self.panes.iter().find(|g| {
            let start = f32::from(g.text.origin.x);
            g.dbg && (start..start + self.pane_metrics(g.pane).num_w - fold_w()).contains(&x) && at.y >= g.text.origin.y && at.y < g.text.origin.y + g.text.size.height
        })?;
        let change_bar = x < f32::from(g.text.origin.x) + 2.0 + self.char_w * 2.0;
        let state = self.session.state();
        let tab = state.shown(g.pane)?;
        if !self.current_source_geometry(tab) { return None; }
        let line = match self.sticky_hits.iter().find(|(b, pane, _)| *pane == g.pane && at.y >= b.origin.y && at.y < b.origin.y + b.size.height) {
            Some(&(_, _, line)) => line,
            None => {
                let row = ((f32::from(at.y) - f32::from(g.text.origin.y)) / line_h()).floor() as usize;
                let rows = state.presentation_view(tab.id())?.layout_rows(row + 1, state.wrap_cols(tab)).rows;
                rows.get(row).filter(|r| r.index == 0)?.line
            }
        };
        // The change bar keeps its click (Inspect Change) where the line has a change.
        if change_bar && state.markers(tab.id()).is_some_and(|m| m.change(line).is_some() || m.deleted_above(line) > 0) { return None; }
        Some((g.pane, line))
    }

    /// The hierarchy marker under the pointer, as laid out now (none while a dialog is open).
    pub(crate) fn mark_hovered(&self) -> Option<(u8, usize, bool)> {
        self.run_hover.filter(|_| self.modal.is_none()).and_then(|at| self.hierarchy_mark_at(at))
    }

    /// The hierarchy marker under a window point: its pane, 0-based line and whether it is the ↑ (left half of the
    /// column) or the ↓, when that line has it.
    fn hierarchy_mark_at(&self, at: gpui::Point<Pixels>) -> Option<(u8, usize, bool)> {
        let (x, g) = self.panes.iter().find_map(|g| {
            let (x, left) = (f32::from(at.x), f32::from(g.text.origin.x) - g.ann - g.run);
            (g.hier > 0.0 && (left - g.hier..left).contains(&x) && at.y >= g.text.origin.y && at.y < g.text.origin.y + g.text.size.height).then_some((x - (left - g.hier), g))
        })?;
        let state = self.session.state();
        let tab = state.shown(g.pane)?;
        if !self.current_source_geometry(tab) { return None; }
        let line = match self.sticky_hits.iter().find(|(b, pane, _)| *pane == g.pane && at.y >= b.origin.y && at.y < b.origin.y + b.size.height) {
            Some(&(_, _, line)) => line,
            None => {
                let row = ((f32::from(at.y) - f32::from(g.text.origin.y)) / line_h()).floor() as usize;
                let rows = state.presentation_view(tab.id())?.layout_rows(row + 1, state.wrap_cols(tab)).rows;
                rows.get(row).filter(|r| r.index == 0)?.line
            }
        };
        let up = x < g.hier / 2.0;
        state.hierarchy_marks(tab.id(), line..line + 1).first().filter(|m| if up { m.up } else { m.down }).map(|_| (g.pane, line, up))
    }

    fn current_source_geometry(&self, tab: &Tab) -> bool {
        self.session.state().presentation_view(tab.id()).is_some_and(|view| {
            self.source_geometry.get(tab.pane() as usize).and_then(Option::as_ref).is_some_and(|g| g.matches(&view, self))
        })
    }

    /// The source byte under a window point in the text area.
    fn byte_at(&self, window: &Window, x: f32, y: f32) -> Option<usize> {
        let tab = self.session.state().active()?;
        let (line, byte) = self.byte_in(window, tab, self.text_bounds?, x, y)?;
        Some(self.session.state().presentation_view(tab.id())?.snapshot().line_range(line)?.start + byte)
    }

    fn byte_in(&self, window: &Window, tab: &Tab, bounds: Bounds<Pixels>, x: f32, y: f32) -> Option<(usize, usize)> {
        if !self.current_source_geometry(tab) || self.view_size(window) != gpui::size(px(self.width), px(self.height)) || y < f32::from(bounds.origin.y) { return None; }
        let state = self.session.state();
        let view = state.presentation_view(tab.id())?;
        let tab = view.tab();
        let at = ((y - f32::from(bounds.origin.y)) / line_h()).floor() as usize;
        let rows = view.layout_rows(at + 1, state.wrap_cols(tab)).rows;
        let row = rows.get(at).or_else(|| rows.last())?;
        let projected = self.ready_source_row(tab, row)?;
        let scroll = tab.column() as f32 * self.char_w;
        let tx = lenz_gpui::text_x(self.pane_metrics(tab.pane()), f32::from(bounds.origin.x), scroll) + row.indent as f32 * self.char_w;
        let byte = projected.hit(window, self.metrics(), x - tx)?;
        Some((row.line, byte.saturating_sub(view.snapshot().line_range(row.line)?.start)))
    }

    fn fold_click(&self, window: &Window, x: f32, y: f32) -> Option<usize> {
        let (tab, bounds) = (self.session.state().active()?, self.text_bounds?);
        if !self.current_source_geometry(tab) || self.view_size(window) != gpui::size(px(self.width), px(self.height)) || y < f32::from(bounds.origin.y) { return None; }
        let state = self.session.state();
        let view = state.presentation_view(tab.id())?;
        let tab = view.tab();
        let at = ((y - f32::from(bounds.origin.y)) / line_h()).floor() as usize;
        let rows = view.layout_rows(at + 1, state.wrap_cols(tab)).rows;
        let row = rows.get(at)?;
        let (_, collapsed) = view.fold_at(row.line)?;
        let m = self.pane_metrics(tab.pane());
        if row.index == 0 && (m.num_w - fold_w()..m.num_w).contains(&(x - f32::from(bounds.origin.x))) { return Some(row.line); }
        let projected = self.ready_source_row(tab, row)?;
        if !row.last || !projected.complete() || !collapsed { return None; }
        let tx = lenz_gpui::text_x(m, f32::from(bounds.origin.x), tab.column() as f32 * self.char_w) + row.indent as f32 * self.char_w;
        let end = projected.x_for(window, self.metrics(), projected.text.len())?;
        (lenz_gpui::column_at(window, self.metrics(), PLACEHOLDER, x - tx - end) > 0).then_some(row.line)
    }

    pub fn fold_marks(&self) -> Vec<(usize, bool)> {
        let state = self.session.state();
        state.active().map_or_else(Vec::new, |tab| Self::marks(state, tab, self.rows))
    }

    pub fn bookmark_marks(&self) -> Vec<(usize, Option<char>)> {
        let state = self.session.state();
        state.active().map_or_else(Vec::new, |tab| Self::bookmark_rows(state, tab, self.rows))
    }

    fn bookmark_rows(state: &code_core::session::State, tab: &Tab, rows: usize) -> Vec<(usize, Option<char>)> {
        state.presentation_view(tab.id()).map_or_else(Vec::new, |view| view.layout_rows(rows, state.wrap_cols(tab)).rows.iter().enumerate().filter(|(_, r)| r.index == 0).filter_map(|(i, r)| state.places().bookmark(tab.source(), r.line).map(|m| (i, m.mnemonic))).collect())
    }

    fn marks(state: &code_core::session::State, tab: &Tab, rows: usize) -> Vec<(usize, bool)> {
        state.presentation_view(tab.id()).map_or_else(Vec::new, |view| view.layout_rows(rows, state.wrap_cols(tab)).rows.iter().enumerate().filter(|(_, r)| r.index == 0).filter_map(|(i, r)| view.fold_at(r.line).map(|(_, c)| (i, c))).collect())
    }

    /// The identifier a Ctrl-click at a window point would follow, when `held` and the pane shows text there.
    fn link_at(&self, window: &Window, x: f32, y: f32, held: bool) -> Option<(u8, std::ops::Range<usize>)> {
        if !held || self.modal.is_some() || self.drag.is_some() || self.dragging {
            return None;
        }
        #[cfg(feature = "ai")]
        if self.over_walk(gpui::point(px(x), px(y))) { return None; }
        if self.over_documentation(gpui::point(px(x), px(y))) { return None; }
        let g = self.panes.iter().find(|g| g.text.contains(&gpui::point(px(x), px(y))))?;
        let state = self.session.state();
        let tab = state.presentation_shown(g.pane)?;
        // While stopped, a name is asked about for its value even where nothing can find its definition.
        if g.pane == state.focused_pane() && self.session.disabled(CommandId::Definition).is_some() && !state.debugger_stopped() {
            return None;
        }
        if matches!(self.session.state().presentation_view(tab.id()).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) || state.presentation_view(tab.id()).is_some_and(|view| wanted_image(&view).is_some() || unshowable_image(&view).is_some()) {
            return None; // no text drawn
        }
        // The character under the pointer: the boundary nearest half a cell to its left starts it.
        let (line, col) = self.byte_in(window, tab, g.text, x - self.char_w / 2.0, y)?;
        let view = state.presentation_view(tab.id())?;
        let word = view.linkable(line, col)?;
        let start = view.snapshot().line_range(line)?.start;
        Some((g.pane, start + word.start..start + word.end))
    }

    /// Show the link under the pointer, if it changed.
    fn hover_link(&mut self, window: &Window, x: f32, y: f32, held: bool, cx: &mut Context<Self>) {
        let link = self.link_at(window, x, y, held);
        if link != self.link {
            self.link = link;
            cx.notify();
        }
    }

    /// Documentation on a pointer rest: a name the pointer stops on is asked about after [`DOC_REST`] (not while
    /// Ctrl is held, a button is down or a menu is open, nor when switched off); a popup the pointer opened closes
    /// [`DOC_GRACE`] after the pointer leaves both it and its name.
    fn rest_pointer(&mut self, window: &Window, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
        let quiet = ev.modifiers.control || ev.modifiers.platform || ev.pressed_button.is_some() || self.modal.is_some() || !self.session.state().hover_asks();
        let state = self.session.state();
        let name = (!quiet).then(|| self.link_at(window, x, y, true)).flatten().and_then(|(pane, r)| Some((state.presentation_shown(pane)?.id(), r)));
        if name != self.doc_rest.0 {
            let task = name.clone().map(|(tab, r)| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(DOC_REST).await;
                    // A menu or dialog opened during the rest (a right-click) takes the pointer: nothing pops up over it.
                    let _ = this.update(cx, |v, cx| {
                        if v.modal.is_none() {
                            v.dispatch(Command::DocumentationAt { tab, offset: r.start }, cx);
                        }
                    });
                })
            });
            self.doc_rest = (name.clone(), task);
        }
        let shown = self.session.state().documentation().filter(|d| d.trigger == code_core::session::DocTrigger::Pointer);
        let inside = self.doc_popup.as_ref().is_some_and(|d| d.bounds.contains(&ev.position)) || shown.is_some_and(|d| name.as_ref().is_some_and(|(t, r)| *t == d.tab && *r == d.at));
        if shown.is_none() || inside {
            self.doc_grace = None;
        } else if self.doc_grace.is_none() {
            self.doc_grace = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DOC_GRACE).await;
                let _ = this.update(cx, |v, cx| {
                    v.doc_grace = None;
                    if v.session.state().documentation().is_some_and(|d| d.trigger == code_core::session::DocTrigger::Pointer) {
                        v.dispatch(Command::CloseDocumentation, cx);
                    }
                });
            }));
        }
    }

    /// The documentation popup for this frame: laid out for its pane (again only when the documentation or width
    /// changed), below its name or above it when there is no room; `None` lets go of it.
    fn doc_frame(&mut self, window: &Window) -> Option<(Bounds<Pixels>, Arc<preview::Layout>, f32)> {
        if self.modal.is_some() { self.doc_popup = None; return None; }
        let state = self.session.state();
        let Some(d) = state.documentation() else {
            self.doc_popup = None;
            return None;
        };
        let (tab, preview) = (d.tab, d.preview.clone());
        let at = d.at.start;
        let Some(g) = self.panes.iter().find(|g| state.presentation_shown(g.pane).is_some_and(|t| t.id() == tab)).copied() else {
            self.doc_popup = None;
            return None;
        };
        let t = state.presentation_shown(g.pane)?;
        let view = state.presentation_view(t.id())?;
        let (row, anchor_x) = view.layout_rows(g.rows, state.wrap_cols(t)).rows.iter().enumerate().find_map(|(i, r)| {
            let native = self.ready_source_row(t, r)?;
            let local = native.caret(at)?;
            let x = native.x_for(window, self.metrics(), local)?;
            Some((i as f32, r.indent as f32 * self.char_w + x))
        }).unwrap_or((0.0, 0.0));
        let column = t.column();
        let w = (f32::from(g.text.size.width) - 32.0).clamp(120.0, 640.0);
        let fresh = self.doc_popup.as_ref().is_some_and(|p| Arc::ptr_eq(&p.layout.preview, &preview) && p.layout.width == w);
        if !fresh {
            let (style, palette) = (self.popup_style(window), self.session.state().palette().clone());
            let layout = Arc::new(preview::Layout::hover(preview, w, style, palette, window.text_system()));
            self.doc_popup = Some(DocPopup { layout, top: 0.0, bounds: Bounds::default() });
        }
        let popup = self.doc_popup.as_mut()?;
        let h = (popup.layout.height + 2.0).min(self.height * 0.4).max(line_h());
        let (tx, ty) = (f32::from(g.text.origin.x), f32::from(g.text.origin.y));
        let x = (lenz_gpui::text_x(g.metrics(&self.font), tx, column as f32 * self.char_w) + anchor_x).clamp(0.0, (self.width - w).max(0.0));
        let below = ty + (row + 1.0) * line_h() + 4.0;
        let y = if below + h > self.height { (ty + row * line_h() - h - 4.0).max(0.0) } else { below };
        popup.bounds = Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w), px(h)) };
        Some((popup.bounds, popup.layout.clone(), popup.top))
    }

    /// The completion popup for this frame: under the name being completed (above it without room), clamped to
    /// the window, at most [`COMPLETION_ROWS`] rows scrolled to the selection. Per row: label, detail, selected,
    /// unavailable.
    fn completion_frame(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<CompletionFrame> {
        if self.modal.is_some() { self.completion_drawn = None; self.completion_doc = None; self.completion_doc_building = None; self.completion_doc_drawn = None; return None; }
        let state = self.session.state();
        let Some(c) = state.completion() else { self.completion_drawn = None; self.completion_doc = None; self.completion_doc_building = None; self.completion_doc_drawn = None; return None };
        let Some(g) = self.panes.iter().find(|g| state.presentation_shown(g.pane).is_some_and(|t| t.id() == c.tab)).copied() else { self.completion_drawn = None; self.completion_doc = None; self.completion_doc_building = None; self.completion_doc_drawn = None; return None };
        let t = state.presentation_shown(g.pane)?;
        let view = state.presentation_view(t.id())?;
        let (row, anchor_x) = view.layout_rows(g.rows, state.wrap_cols(t)).rows.iter().enumerate().find_map(|(i, r)| {
            let native = self.ready_source_row(t, r)?;
            let x = native.x_for(window, self.metrics(), native.caret(c.word())?)?;
            Some((i as f32, r.indent as f32 * self.char_w + x))
        }).unwrap_or((0.0, 0.0));
        let n = c.rows().len();
        let available = if c.documentation_preview().is_some() && self.width < 680.0 {self.height*0.5}else{self.height};
        let shown = n.min(COMPLETION_ROWS).min(((available - 8.0) / line_h()).max(1.0) as usize);
        // Typing can filter every suggestion away: no popup, as in the terminal.
        if shown == 0 { self.completion_drawn = None; self.completion_doc = None; self.completion_doc_building = None; self.completion_doc_drawn = None; return None; }
        let first = c.selected().saturating_sub(shown - 1).min(n - shown);
        let rows: Vec<_> = c.rows().enumerate().skip(first).take(shown).map(|(i, r)| {
            let group = i > 0 && c.rows().nth(i - 1).is_some_and(|previous| previous.kind != r.kind);
            ((r.label.clone(), r.detail.clone().unwrap_or_default(), i == c.selected(), r.unavailable.is_some()), c.matches(&r.label), r.kind, group)
        }).collect();
        let chars = rows.iter().map(|(r, _, kind, _)| r.0.chars().count() + r.1.chars().count() + kind.map_or(0, str::len) + 5).max().unwrap_or(0);
        // labels start two cells in, clear of the highlighted row's rounded edge
        let w = ((chars as f32 + 3.0) * self.char_w).clamp(120.0_f32.min(self.width), self.width.clamp(1.0, 480.0));
        let h = shown as f32 * line_h() + 4.0;
        let (tx, ty) = (f32::from(g.text.origin.x), f32::from(g.text.origin.y));
        let x = (lenz_gpui::text_x(g.metrics(&self.font), tx, t.column() as f32 * self.char_w) + anchor_x).clamp(0.0, (self.width - w).max(0.0));
        let below = ty + (row + 1.0) * line_h() + 2.0;
        let y = if below + h > self.height { (ty + row * line_h() - h - 2.0).max(0.0) } else { below };
        let mut bounds = Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w), px(h)) };
        let preview = c.documentation_preview().cloned();
        // Keep the full Markdown layout; only visible rows are painted.
        let doc = if let Some(preview) = preview {
            let side_room = (self.width - x - w - 4.0).max(x - 4.0);
            let side = side_room >= 180.0;
            let pw = if side { side_room.min(520.0) } else { self.width.min(520.0) }.max(1.0);
            let layout=self.completion_layout(preview,pw,window,cx);
            let ph = layout.as_ref().map_or(line_h()*3.0,|l|l.height).min((self.height * 0.5).max(line_h())).min(self.height.max(1.0));
            let dx = if side && self.width - x - w - 4.0 >= pw {x+w+4.0} else if side {x-pw-4.0} else {x.min((self.width-pw).max(0.0))};
            let dy = if side {y.min((self.height-ph).max(0.0))} else {
                let list_y=y.min((self.height-h-ph-4.0).max(0.0)); bounds.origin.y=px(list_y); (list_y+h+4.0).min((self.height-ph).max(0.0))
            };
            let area=Bounds {origin:gpui::point(px(dx.max(0.0)),px(dy)),size:gpui::size(px(pw),px(ph))};
            self.completion_doc_drawn=Some(area);
            let top=if let Some(d)=&mut self.completion_doc {d.bounds=area;d.top=d.top.clamp(0.0,(d.layout.height-ph).max(0.0));d.top}else{0.0};
            Some((area,layout,top))
        } else {self.completion_doc=None; self.completion_doc_building=None; self.completion_doc_drawn=None; None};
        self.completion_drawn = Some((bounds, first, rows.len()));
        Some((bounds, rows, doc))
    }

    /// The quick-fix list for this frame: under the caret's row (above it without room), clamped to the window, at
    /// most [`COMPLETION_ROWS`] rows scrolled to the selection, then the selected action's reason when it is not applied.
    fn code_actions_frame(&mut self, window: &Window) -> Option<CodeActionFrame> {
        if self.modal.is_some() { self.code_actions_drawn = None; return None; }
        let state = self.session.state();
        let Some(c) = state.code_actions() else { self.code_actions_drawn = None; return None };
        let Some(g) = self.panes.iter().find(|g| state.presentation_shown(g.pane).is_some_and(|t| t.id() == c.tab)).copied() else { self.code_actions_drawn = None; return None };
        let t = state.presentation_shown(g.pane)?;
        let view = state.presentation_view(t.id())?;
        let (row, anchor_x) = view.layout_rows(g.rows, state.wrap_cols(t)).rows.iter().enumerate().find_map(|(i, r)| {
            let native = self.ready_source_row(t, r)?;
            let x = native.x_for(window, self.metrics(), native.caret(c.caret())?)?;
            Some((i as f32, r.indent as f32 * self.char_w + x))
        }).unwrap_or((0.0, 0.0));
        let n = c.actions.len();
        let shown = n.min(COMPLETION_ROWS).min(((self.height - 8.0) / line_h()).max(1.0) as usize);
        let first = c.selected.saturating_sub(shown - 1).min(n - shown);
        let rows: Vec<_> = c.actions.iter().enumerate().skip(first).take(shown)
            .map(|(i, a)| (format!("{}{}", if a.preferred { "★ " } else { "" }, a.title), String::new(), i == c.selected, a.unavailable.is_some())).collect();
        let reason = c.actions.get(c.selected).and_then(|a| a.unavailable.clone());
        let chars = rows.iter().map(|r| r.0.chars().count()).chain(reason.iter().map(|r| r.chars().count())).max().unwrap_or(0);
        let w = ((chars as f32 + 4.0) * self.char_w).clamp(120.0_f32.min(self.width), self.width.clamp(1.0, 640.0));
        let h = (shown + usize::from(reason.is_some())) as f32 * line_h() + 4.0;
        let (tx, ty) = (f32::from(g.text.origin.x), f32::from(g.text.origin.y));
        let x = (lenz_gpui::text_x(g.metrics(&self.font), tx, t.column() as f32 * self.char_w) + anchor_x).clamp(0.0, (self.width - w).max(0.0));
        let below = ty + (row + 1.0) * line_h() + 2.0;
        let y = if below + h > self.height { (ty + row * line_h() - h - 2.0).max(0.0) } else { below };
        let bounds = Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w), px(h)) };
        self.code_actions_drawn = Some((bounds, first, rows.len()));
        Some((bounds, rows, reason))
    }

    /// The quick-fix list's box, while one is drawn.
    pub fn code_actions_bounds(&self) -> Option<Bounds<Pixels>> {
        self.code_actions_drawn.filter(|_| self.modal.is_none() && self.session.state().code_actions().is_some()).map(|d| d.0)
    }

    /// The parameter information box for this frame: above the caret's row (under it without room), with the
    /// active parameter marked, the overload count and the documentation, clamped to the window.
    fn signature_frame(&mut self, window: &Window) -> Option<(Bounds<Pixels>, Vec<SignatureLine>)> {
        if self.modal.is_some() { self.signature_drawn = None; return None; }
        let state = self.session.state();
        let Some(h) = state.signature_help() else { self.signature_drawn = None; return None };
        let Some(sig) = h.active_signature() else { self.signature_drawn = None; return None };
        let Some(g) = self.panes.iter().find(|g| state.presentation_shown(g.pane).is_some_and(|t| t.id() == h.tab)).copied() else { self.signature_drawn = None; return None };
        let t = state.presentation_shown(g.pane)?;
        let view = state.presentation_view(t.id())?;
        let (row, anchor_x) = view.layout_rows(g.rows, state.wrap_cols(t)).rows.iter().enumerate().find_map(|(i, r)| {
            let native = self.ready_source_row(t, r)?;
            let x = native.x_for(window, self.metrics(), native.caret(h.caret())?)?;
            Some((i as f32, r.indent as f32 * self.char_w + x))
        }).unwrap_or((0.0, 0.0));
        let cols = ((self.width / self.char_w) as usize).saturating_sub(4).clamp(8, 80);
        let mut lines: Vec<SignatureLine> = vec![(sig.label.clone(), sig.active_parameter.map(|p| sig.parameters[p].label.clone()).filter(|r| !r.is_empty()), false)];
        if h.signatures.len() > 1 { lines.push((format!("{} of {} signatures", h.active + 1, h.signatures.len()), None, true)); }
        if let Some(doc) = sig.active_parameter.and_then(|p| sig.parameters[p].documentation.as_deref()) { lines.extend(wrap_text(doc, cols, 4).into_iter().map(|l| (l, None, false))); }
        if let Some(doc) = sig.documentation.as_deref() { lines.extend(wrap_text(doc, cols, 4).into_iter().map(|l| (l, None, true))); }
        let chars = lines.iter().map(|l| l.0.chars().count()).max().unwrap_or(1);
        let w = ((chars as f32 + 2.0) * self.char_w).min(self.width.max(1.0));
        let hgt = lines.len() as f32 * line_h() + 4.0;
        let (tx, ty) = (f32::from(g.text.origin.x), f32::from(g.text.origin.y));
        let x = (lenz_gpui::text_x(g.metrics(&self.font), tx, t.column() as f32 * self.char_w) + anchor_x).clamp(0.0, (self.width - w).max(0.0));
        let above = ty + row * line_h() - hgt - 2.0;
        let y = if above >= 0.0 { above } else { ty + (row + 1.0) * line_h() + 2.0 };
        let bounds = Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w), px(hgt)) };
        self.signature_drawn = Some(bounds);
        Some((bounds, lines))
    }

    /// The parameter information box, while one is drawn.
    pub fn signature_bounds(&self) -> Option<Bounds<Pixels>> {
        self.signature_drawn.filter(|_| self.modal.is_none() && self.session.state().signature_help().is_some())
    }

    /// The completion popup's box, while one is drawn.
    pub fn completion_bounds(&self) -> Option<Bounds<Pixels>> {
        self.completion_drawn.filter(|_| self.modal.is_none() && self.session.state().completion().is_some()).map(|d| d.0)
    }

    /// The documentation popup's box, while one is drawn.
    pub fn doc_popup_bounds(&self) -> Option<Bounds<Pixels>> {
        self.doc_popup.as_ref().filter(|_| self.modal.is_none()).map(|d| d.bounds)
    }

    fn on_modifiers(&mut self, ev: &gpui::ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_some() || self.session.state().terminal().focused() {
            self.double_shift.reset();
        } else if self.double_shift.update(ev.modifiers.shift, ev.modifiers.control || ev.modifiers.alt || ev.modifiers.platform || ev.modifiers.function, std::time::Instant::now()) {
            self.open_navigation(code_core::navigation::Scope::All, cx);
        }
        let at = self.local(window.mouse_position());
        self.hover_link(window, f32::from(at.x), f32::from(at.y), ev.modifiers.control || ev.modifiers.platform, cx);
    }

    /// The size this view lays itself out in: its host's frame, else the window's, without the agents' panel at a side.
    pub(crate) fn view_size(&self, window: &Window) -> gpui::Size<Pixels> {
        let full = self.full_size(window);
        gpui::size(full.width - px(self.dock.map_or(0.0, |(_, width)| width) + self.stripe), full.height)
    }
    fn full_size(&self, window: &Window) -> gpui::Size<Pixels> { self.frame.map_or_else(|| window.viewport_size(), |f| gpui::size(f.size.width, f.size.height - px(self.under))) }

    /// Where this view's own coordinates start in the window: right of an agents' panel at the left.
    fn origin(&self) -> gpui::Point<Pixels> {
        let left = match self.dock { Some((code_core::terminal::Side::Left, width)) => width, _ => 0.0 } + self.stripe;
        self.frame.map_or_else(Default::default, |f| f.origin) + gpui::point(px(left), px(0.0))
    }

    /// A window position in this view's own coordinates.
    pub(crate) fn local(&self, at: gpui::Point<Pixels>) -> gpui::Point<Pixels> { at - self.origin() }

    /// A view position in window coordinates.
    pub(crate) fn global(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> { Bounds { origin: bounds.origin + self.origin(), size: bounds.size } }

    /// Where this view starts and ends in its own coordinates, with the agents' panel at a side.
    fn span(&self) -> (f32, f32) {
        match self.dock {
            Some((code_core::terminal::Side::Left, width)) => (-width, self.width),
            Some((_, width)) => (0.0, self.width + width),
            None => (0.0, self.width),
        }
    }

    fn local_down(&self, ev: &MouseDownEvent) -> MouseDownEvent { MouseDownEvent { position: self.local(ev.position), ..ev.clone() } }
    fn local_up(&self, ev: &gpui::MouseUpEvent) -> gpui::MouseUpEvent { gpui::MouseUpEvent { position: self.local(ev.position), ..ev.clone() } }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_caret_blink();
        if self.modal.is_none() && self.input_state.capture.is_some() { self.cancel_input(true, cx); cx.stop_propagation(); return; }
        self.double_shift.interrupt();
        window.focus(&self.focus, cx);
        if self.field_click(ev, window, cx) { return; }
        if self.modal.is_none() && self.stripe_click(ev.position, window, cx) { return; }
        if matches!(self.modal, Some(Modal::Branches { .. })) && !self.branch_hits_valid { return cx.notify(); }
        if matches!(self.modal, Some(Modal::Navigation { .. })) {
            return self.navigation_click(ev.position, window, cx);
        }
        if matches!(self.modal, Some(Modal::Search { .. })) {
            return self.search_click(ev.position, cx);
        }
        // A click on a context menu entry runs it; anywhere else closes the menu.
        if let Some((_, rows)) = self.context_layout() {
            let hit = self.context_entry_at(ev.position).map(|i| rows[i].2);
            if hit.is_some_and(|entry| self.step_context(entry)) { return cx.notify(); }
            self.modal = None;
            if let Some(MenuEntry::Command(id)) = hit {
                self.run(id, window, cx);
            } else { self.terminal_ui.path_context = None; }
            return cx.notify();
        }
        if self.form_click(ev.position, window, cx) { return; }
        if self.run_dialog_click(ev.position, window, cx) || self.tools_click(ev.position, cx) { return; }
        if self.evaluate_click(ev, cx) { return; }
        // A click on a modal's row picks it (see `modal_click`); on its header, input or padding it does nothing; one
        // outside dismisses the modal. Go to Line has no rows: any click dismisses it, as before.
        if self.modal.is_some() {
            let inside = self.modal_layout().filter(|l| l.bounds.contains(&ev.position) && !matches!(self.modal, Some(Modal::OpenPath { .. } | Modal::GoTo { .. })));
            match inside {
                Some(l) => {
                    if let Some(Modal::StatusDetails { text, kind, .. }) = &self.modal {
                        let (text, kind) = (text.clone(), *kind);
                        let hit = l.details_buttons(self.pop_w(), &self.details_labels(kind)).iter().position(|b| b.contains(&ev.position));
                        match (kind, hit) {
                            (Details::Terminal { ticket }, Some(i)) => self.dispatch(Command::Terminal(code_core::terminal::Command::Confirm { ticket, accept: i == 0 }), cx),
                            (Details::External,Some(i)) => {if let Some(choice)=code_core::external::Choice::ALL.get(i) {self.choose_external(*choice,cx);}}
                            (Details::Reconcile,Some(i)) => {if let Some(choice)=code_core::reconcile::Choice::ALL.get(i) {self.choose_reconcile(*choice,cx);}}
                            (Details::Replace,Some(i)) => {if let Some(choice)=code_core::save::ReplaceChoice::ALL.get(i) {self.choose_replace(*choice,cx);}}
                            (Details::OpenProject,Some(i)) => {if let Some(choice)=code_core::projects::OpenChoice::ALL.get(i) {self.choose_open_project(*choice,cx);}}
                            (Details::Close,Some(i)) => {if let Some(choice)=[code_core::close::Choice::Save,code_core::close::Choice::Discard,code_core::close::Choice::Cancel].get(i) {self.choose_close(*choice,cx);}}
                            (Details::Recovered,Some(i)) => {if let Some(choice)=code_core::recovery::Choice::ALL.get(i) {self.choose_recovery(*choice,cx);}}
                            (Details::Checkout, Some(i)) => {
                                if let Some(&(_, c)) = self.session.checkout_choices().get(i) {
                                    self.dispatch(Command::CheckoutChoice(c), cx);
                                }
                            }
                            (Details::Trust, Some(i)) => {
                                if let Some(&(_, c)) = self.session.trust_choices().get(i) {
                                    self.dispatch(Command::TrustChoice(c), cx);
                                }
                            }
                            (Details::Workspace, Some(i)) => { if i < 2 { self.modal_scroll.set(0); } self.dispatch(match i { 0 => Command::MoveWorkspaceFile(-1), 1 => Command::MoveWorkspaceFile(1), 2 => Command::ToggleCurrentWorkspaceFile, 3 => Command::ApplyWorkspaceEdit, _ => Command::CancelWorkspaceEdit }, cx); },
                            (Details::Change, Some(0)) => self.run(CommandId::ShowChangeDiff,window,cx),
                            (Details::Change, Some(1)) => self.run(CommandId::RevertChange,window,cx),
                            (Details::Commit, Some(0)) => self.run(CommandId::ShowCommitDiff, window, cx),
                            (Details::Commit, Some(1)) => self.run(CommandId::CopyRevision, window, cx),
                            (Details::Sql, Some(0)) => self.modal = Some(Modal::CommandGroup { group: CommandGroup::Sql, at: 1 }),
                            (Details::Text, Some(0)) | (Details::Sql, Some(1)) => { self.dispatch(Command::CopyText(text), cx); self.mark_copied(cx); }
                            (_, Some(_)) => self.close_modal(cx),
                            (_, None) => {}
                        }
                        return cx.notify();
                    }
                    let n = ((f32::from(ev.position.y) - f32::from(l.bounds.origin.y) - l.body_top) / l.row_h).floor();
                    if n >= 0.0 && (n as usize) < l.visible && let Some(&(row, ..)) = l.lines.get(l.first + n as usize) {
                        self.modal_click(row, window, cx);
                    }
                    cx.notify();
                }
                None => self.close_modal(cx),
            }
            return;
        }
        if self.test_panel_click(ev, window, cx) || self.terminal_click(ev, window, cx) { return; }
        #[cfg(feature = "ai")]
        if self.walk_down(ev.position, cx) { return; }
        self.blur_terminal(cx);
        // The Preview/Table toggle floats over the file: it takes the click before the table or the text under it.
        if self.modal.is_none() && let Some((pane, b, action)) = self.panes.iter().find_map(|g| self.preview_button(*g).filter(|(b, _)| b.contains(&ev.position)).map(|(b, action)| (g.pane, b, action))) {
            self.tree_focus = false;
            self.dispatch(Command::FocusPane(pane), cx);
            // The shown mode's segment stays as it is.
            if switch_segments(b)[usize::from(!switch_rendered(&action))].contains(&ev.position) { self.run(action.id, window, cx); }
            return cx.notify();
        }
        if self.csv_field().is_some() { return; }
        if self.csv_click(ev, cx) { return; }
        // A find box keeps a click: a control runs its command, anywhere else gives the box the keys.
        if self.modal.is_none() && let Some((pane, b)) = self.panes.iter().find_map(|g| self.find_box(g).filter(|b| b.bounds.contains(&ev.position)).map(|b| (g.pane, b))) {
            match b.control_at(ev.position) {
                Some(control) => {
                    self.find_pressed = Some((pane, control));
                    self.find_control_click(pane, control, window, cx);
                }
                None => {
                    if pane != self.session.state().focused_pane() {
                        self.dispatch(Command::FocusPane(pane), cx);
                    }
                    self.find_focus = Some(pane);
                    self.find_replace = b.replace_at(ev.position);
                    cx.notify();
                }
            }
            return;
        }
        // A click elsewhere gives the keys back to the text; the box stays open.
        self.find_focus = None;
        self.find_replace = false;
        // A click on a quick fix applies it; one elsewhere closes the list (and goes on).
        if let Some((b, first, n)) = self.code_actions_drawn.filter(|_| self.session.state().code_actions().is_some()) {
            if b.contains(&ev.position) {
                let row = first + ((f32::from(ev.position.y - b.origin.y) - 2.0).max(0.0) / line_h()) as usize;
                if row < first + n && ev.button == MouseButton::Left {
                    self.dispatch(Command::SelectCodeAction(row), cx);
                    self.dispatch(Command::ApplyCodeAction, cx);
                }
                return;
            }
            self.dispatch(Command::CloseCodeActions, cx);
        }
        if self.session.state().completion().is_some() && self.completion_doc_drawn.is_some_and(|b|b.contains(&ev.position)) { return; }
        // A click on a suggestion accepts it; one elsewhere closes the popup (and goes on).
        if let Some((b, first, n)) = self.completion_drawn.filter(|_| self.session.state().completion().is_some()) {
            if b.contains(&ev.position) {
                let row = first + ((f32::from(ev.position.y - b.origin.y) - 2.0).max(0.0) / line_h()) as usize;
                if row < first + n && ev.button == MouseButton::Left {
                    self.dispatch(Command::SelectCompletion(row), cx);
                    self.dispatch(Command::AcceptCompletion, cx);
                }
                return;
            }
            self.dispatch(Command::CloseCompletion, cx);
        }
        // The documentation popup keeps a click inside it; one elsewhere closes it (and goes on).
        if self.over_documentation(ev.position) {
            return;
        }
        // A press on a value shows that one, or closes it (below). With a key held it is the text's.
        let value = self.value_at(ev.position).filter(|_| !ev.modifiers.modified());
        if self.session.state().documentation().is_some() && value.is_none() {
            self.dispatch(Command::CloseDocumentation, cx);
        }
        let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
        if let Some(l) = self.activity_layout() && l.bounds.contains(&ev.position) {
            self.log_focus = true;
            if let Some((_, id, _)) = l.buttons.iter().find(|(b, _, _)| b.contains(&ev.position)) { self.run(*id, window, cx); }
            return cx.notify();
        }
        self.log_focus = false;
        if y >= self.height - self.status_h() {
            // Only a drawn cell is a control: blank space between them does nothing.
            if let Some(id) = self.status_action_at(ev.position) { self.run(id, window, cx); }
            return;
        }
        // A divider: dragged until the button is released.
        if let Some(divider) = self.divider_at(x, y) {
            self.drag = Some(divider);
            return;
        }
        if let Some(g) = self.panes.iter().find(|g| g.bar_strip.contains(&ev.position)).copied() {
            return self.scrollbar_press(g, y, cx);
        }
        // A breadcrumb: a crumb shows its folder or file or goes to its declaration; its `›` lists what is inside.
        if let Some(h) = self.crumb_hits.iter().find(|h| h.bounds.contains(&ev.position)).cloned() {
            self.crumb_focus = None;
            let Some(i) = h.crumb else { return cx.notify() };
            if h.chevron {
                self.modal = Some(Modal::Siblings { pane: h.pane, crumb: i, query: String::new(), at: 0 });
                return cx.notify();
            }
            return self.follow_crumb(h.pane, i, window, cx);
        }
        self.crumb_focus = None;
        // A start screen row: its command, or its recent folder opened.
        if let Some(&(_, i)) = self.start_hits.iter().find(|h| h.0.contains(&ev.position)) {
            return self.run_start_item(i, window, cx);
        }
        // A press on a value opens all of it, or closes it, on a sticky line too; the second one of a double click is no press of its own.
        #[cfg(feature = "ai")]
        if let Some((pane, line)) = value && let Some(tab) = self.session.state().shown(pane).map(|t| t.id()) {
            if pane != self.session.state().focused_pane() { self.dispatch(Command::FocusPane(pane), cx); }
            if ev.click_count < 2 { self.dispatch(Command::ShowValue(Some((tab, line))), cx); }
            return;
        }
        // A sticky line: its pane gets the keys and the caret goes to the line (Back returns).
        if let Some(&(_, pane, line)) = self.sticky_hits.iter().find(|h| h.0.contains(&ev.position) && self.session.state().presentation_shown(h.1).is_some_and(|tab| self.current_source_geometry(tab))) {
            if pane != self.session.state().focused_pane() {
                self.dispatch(Command::FocusPane(pane), cx);
            }
            let line = u32::try_from(line + 1).unwrap_or(u32::MAX);
            return self.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line, column: None }), cx);
        }
        // The panel's heading: its buttons.
        if let Some((_, id, _)) = self.results_buttons().into_iter().find(|(b, _, _)| b.contains(&ev.position)) {
            // The debug toolbar's Rerun and Stop are the shown program's.
            match id.on(On::Session).filter(|_| self.debug_panel_shown()) { Some(command) => self.dispatch(command, cx), None => self.run(id, window, cx) }
            return;
        }
        if self.debug_pane_click(ev, window, cx) { return; }
        // The results list: a click selects for preview, a double-click opens.
        if y >= self.panel_list_y && y < self.panel_list_y + self.panel_list_rows as f32 * self.panel_row_h() && x < self.panel_list_w {
            let at = self.results_scroll + ((y - self.panel_list_y) / self.panel_row_h()) as usize;
            let row = self.session.state().results().and_then(|r| r.rows().get(at).cloned());
            if row.is_some() {
                self.results_focus = true;
                self.tree_focus = false;
            }
            match row {
                // A folder or file folds or unfolds.
                Some(Row::Dir { dir, .. }) => self.dispatch(Command::ToggleResultGroup(Group::Dir(dir)), cx),
                Some(Row::File { path, .. }) => self.dispatch(Command::ToggleResultGroup(Group::File(path)), cx),
                // A call hierarchy's fold mark unfolds or folds its row.
                Some(Row::Hit(i)) if self.session.state().results().and_then(|r| r.call(i)).is_some_and(|c| ((x - 8.0) / self.char_w).floor() as usize == 2 * c.depth as usize) => {
                    self.dispatch(Command::SelectResult(i), cx);
                    self.dispatch(Command::ToggleCall(i), cx);
                }
                Some(Row::Hit(i)) => {
                    let acts = self.session.state().debug_hit_acts(i);
                    self.dispatch(Command::SelectResult(i), cx);
                    // The second press of a double click does not undo the first.
                    if if acts { ev.click_count == 1 } else { ev.click_count >= 2 } {
                        self.dispatch(Command::OpenResult(i), cx);
                    }
                }
                None => {}
            }
            return;
        }
        if y >= self.panel_top {
            return; // the panel's status line and preview
        }
        self.results_focus = false;
        if self.app_menu_button().contains(&ev.position) {
            self.modal = Some(Modal::AppMenu { at: 0 });
            return cx.notify();
        }
        if self.commands_button().is_some_and(|b| b.contains(&ev.position)) {
            return self.open_navigation(code_core::navigation::Scope::Actions, cx);
        }
        // The toolbar row: the explorer's title and its buttons, then the files panel's buttons and tabs.
        if let Some((_, _, id, _, _)) = self.nav_buttons().into_iter().filter(|_| (0.0..toolbar_h()).contains(&y))
            .chain(self.explorer_buttons().into_iter().filter(|_| (self.bar_h()..self.body_y()).contains(&y))).find(|b| (b.0..b.1).contains(&x))
        {
            // The run widget's Rerun and Stop are its own program's.
            if let Some(command) = id.on(On::Chosen) { return self.dispatch(command, cx); }
            return self.run(id, window, cx);
        }
        if y < self.bar_h() || (y < self.body_y() && x < self.sidebar_w) {
            return;
        }
        match self.tab_button_at(x, y) {
            Some(Ok(id)) => return self.run(id, window, cx),
            Some(Err(left)) => {
                self.modal = Some(Modal::Context { entries: self.session.tab_menu(), at: 0, x: left, y: self.body_y(), scroll: 0.0 });
                return cx.notify();
            }
            None => {}
        }
        // A pane's tab bar: a tab is shown (its pane focused) and can be dragged; elsewhere the click focuses the pane.
        if let Some(g) = self.panes.iter().find(|g| (g.bar.2..g.bar.2 + tabs_h()).contains(&y) && (g.bar.0..g.bar.1).contains(&x)).copied() {
            // Only this bar's tabs: bars one above the other start at different x, so their tabs overlap.
            let here = |id: &TabId| self.session.state().pane_tabs(g.pane).any(|t| t.id() == *id);
            match self.tab_hits.iter().find(|(x0, x1, id)| (*x0..*x1).contains(&x) && here(id)).copied() {
                // The tab's last cells are its close mark; a double-click keeps it open.
                Some((_, x1, id)) if x >= x1 - TAB_CLOSE * ui_scale(1.0) => {
                    self.dispatch(Command::CloseTab(id), cx);
                }
                Some((_, _, id)) if ev.click_count >= 2 => {
                    self.dispatch(Command::Pin(id), cx);
                }
                Some((_, _, id)) => {
                    self.dispatch(Command::ActivateTab(id), cx);
                    self.drag = Some(Drag::Tab { id, x, y, moved: false });
                }
                None => {
                    self.dispatch(Command::FocusPane(g.pane), cx);
                }
            }
            return;
        }
        // The explorer's scrollbar: the thumb is held where it was pressed; a press on the track brings its middle there.
        if ev.button == MouseButton::Left && x < self.sidebar_w && x >= self.sidebar_w - 12.0
            && let Some((top, h, list)) = self.tree_bar()
            && let Some((_, thumb_y, thumb_h)) = lenz_gpui::popup::thumb(0.0, top, self.sidebar_w - 1.0, h, list)
        {
            let drag = Drag::Tree { grab: if (thumb_y..thumb_y + thumb_h).contains(&y) { y - thumb_y } else { thumb_h / 2.0 } };
            self.drag = Some(drag);
            self.drag_to(drag, x, y, cx);
            return cx.notify();
        }
        if x < self.sidebar_w {
            self.tree_focus = true;
            // Rows as the tree is drawn: from below its title row, whatever the panes' bars and breadcrumbs take.
            let row = ((y - self.body_y()).max(0.0) / tree_h()) as usize;
            let i = self.tree_scroll + row;
            if row < self.tree_rows && i < self.tree_len() {
                if ev.button == MouseButton::Left && !ev.modifiers.control && !ev.modifiers.platform {
                    self.terminal_ui.explorer_drag = self.session.state().tree_rows().nth(i).map(|r| (r.path.clone(), x, y, false));
                }
                // Shift+click selects the rows up to it, Ctrl+click (Cmd+click on macOS) this one with the others; a
                // plain click ends the selection.
                if ev.modifiers.shift && ev.button == MouseButton::Left {
                    self.tree_extend(i, cx);
                } else if ev.modifiers.control || ev.modifiers.platform {
                    // The row drawn highlighted, which is the first one when nothing was picked yet.
                    let selected = self.session.state().tree_rows().nth(self.tree_at()).map(|r| r.path.clone());
                    let path = self.session.state().tree_rows().nth(i).map(|r| r.path.clone());
                    if let Some(path) = path {
                        self.tree_sel = Some(path.clone());
                        self.dispatch(Command::MarkTreeRow { path, selected }, cx);
                    }
                } else {
                    self.dispatch(Command::ClearTreeMarks, cx);
                    let clicked = self.session.state().tree_rows().nth(i).map(|row| (row.dir.is_none(), row.depth));
                    if let Some((file, depth)) = clicked {
                        let activate = file || lenz_gpui::tree::chevron(depth, self.char_w).contains(&x) || ev.click_count == 2;
                        if activate { self.activate_row(i, file && ev.click_count >= 2, cx); }
                        else { self.tree_move(i); }
                    }
                }
            }
            cx.notify();
            return;
        }
        self.tree_focus = false;
        #[cfg(feature = "ai")]
        if self.canvas_down(ev, window, cx) { return; }
        // A click on a hierarchy marker: ↑ goes to the super, ↓ to the subtypes or overrides (of the active file).
        if let Some((pane, line, up)) = self.hierarchy_mark_at(ev.position) {
            if pane != self.session.state().focused_pane() {
                self.dispatch(Command::FocusPane(pane), cx);
            }
            return self.dispatch(Command::HierarchyMark { line, up }, cx);
        }
        // A click on a test's run control runs that test (its pane first takes focus: the run is of the active file).
        // A click on a line number adds or removes the breakpoint on that line.
        if let Some((pane, line)) = self.debug_column_at(ev.position) {
            if pane != self.session.state().focused_pane() {
                self.dispatch(Command::FocusPane(pane), cx);
            }
            return self.dispatch(Command::ToggleBreakpoint { line: Some(line) }, cx);
        }
        if let Some((pane, control)) = self.run_control_at(ev.position) {
            if pane != self.session.state().focused_pane() {
                self.dispatch(Command::FocusPane(pane), cx);
            }
            if self.session.dbt_choose_at(control.line) { return self.open_navigation(code_core::navigation::Scope::Dbt, cx); }
            return self.dispatch(Command::RunTests(code_core::session::RunScope::Line(control.line)), cx);
        }
        // A click on an annotation opens its commit.
        if let Some((pane, tab, line)) = self.annotation_at(ev.position) {
            if pane != self.session.state().focused_pane() {
                self.dispatch(Command::FocusPane(pane), cx);
            }
            return self.dispatch(Command::ShowCommitAt { tab, line }, cx);
        }
        // The pane under the pointer takes focus first.
        if let Some(g) = self.panes.iter().find(|g| g.text.contains(&ev.position)).copied()
            && g.pane != self.session.state().focused_pane()
        {
            self.dispatch(Command::FocusPane(g.pane), cx);
            self.rows = g.rows;
            self.text_bounds = Some(g.text);
        }
        if self.focused_markdown().is_some() {
            // Its rendered text: a click places, a double-click takes a word, Shift extends, a drag selects; the core
            // learns the position (Show in Source, Follow Link), and Ctrl+click (Cmd+click) goes there at once.
            match self.preview_hit(x, y) {
                // A heading of the outline: its section comes to the top, a little air above it.
                Some(PreviewHit::Section(to)) => {
                    let pane = self.session.state().focused_pane();
                    return self.scroll_preview(pane, to - preview::PAD / 2.0, cx);
                }
                // The outline rail's thumb: dragging it scrolls the rail's headings, not the page.
                Some(PreviewHit::RailThumb(grab)) => {
                    let pane = self.session.state().focused_pane() as usize;
                    if let Some(m) = self.markdown[pane].as_mut() { m.rail_grab = Some(grab); }
                    return cx.notify();
                }
                // Its Copy chooses the block, then runs the shared command; the button says Copied for a moment.
                Some(PreviewHit::Copy(block, at)) => {
                    if let Some(point) = self.preview_point(at) { self.dispatch(Command::PointPreview(point), cx); }
                    // (only when it ran: a layout standing in for a newer preview names a block the core no longer has)
                    if self.session.disabled(CommandId::CopyCodeBlock).is_some() { return cx.notify(); }
                    self.dispatch(Command::CopyCodeBlock, cx);
                    self.preview_copied = Some(block);
                    return self.mark_copied(cx);
                }
                None => {}
            }
            let Some(at) = self.preview_byte(x, y) else { return cx.notify() };
            if let Some(point) = self.preview_point(at) {
                if ev.modifiers.control || ev.modifiers.platform {
                    return self.dispatch(Command::ActivatePreview(point), cx);
                }
                self.dispatch(Command::PointPreview(point), cx);
            }
            let m = self.focused_markdown();
            let selection = match (m.and_then(|m| m.selection), m.and_then(|m| m.layout.clone())) {
                (Some((anchor, _)), _) if ev.modifiers.shift => Some((anchor, at)),
                (_, Some(layout)) if ev.click_count >= 2 => Some(word_around(&layout.preview.doc.text, at)),
                _ => Some((at, at)),
            };
            self.preview_drag = ev.click_count < 2;
            return self.select_preview(selection, cx);
        }
        if let Some(tab) = self.session.state().active()
            && let Some(bounds) = self.text_bounds
            && x >= f32::from(bounds.origin.x) && x < f32::from(bounds.origin.x) + 2.0 + self.char_w*2.0
            && let Some((line,_)) = self.byte_in(window,tab,bounds,x,y)
            && self.session.state().markers(tab.id()).is_some_and(|m|m.change(line).is_some() || m.deleted_above(line)>0)
        { return self.dispatch(Command::InspectChangeAt {tab:tab.id(),line},cx); }
        if let Some(line) = self.fold_click(window, x, y) {
            return self.dispatch(Command::ToggleFold(line), cx);
        }
        let Some(at) = self.byte_at(window, x, y) else { return };
        // Ctrl-click (Cmd-click on macOS) follows the definition there; an ordinary click only selects.
        if ev.modifiers.control || ev.modifiers.platform {
            self.dispatch(Command::Select(Selection { anchor: at, head: at }), cx);
            self.run(CommandId::Definition, window, cx);
            return;
        }
        if let Some(s) = self.session.state().selection().filter(|_| ev.modifiers.shift) {
            self.dragging = true;
            return self.dispatch(Command::Select(Selection { anchor: s.anchor, head: at }), cx);
        }
        // One click places the caret (a drag selects), two take the word, three its syntax group; then again.
        let clicks = ((ev.click_count.max(1) - 1) % 3 + 1) as u8;
        self.dragging = clicks == 1;
        self.dispatch(Command::ClickSelect { at, clicks }, cx);
    }

    /// A mouse side button: Back or Forward, unless a menu or dialog is open.
    fn side_button(&mut self, id: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        self.double_shift.interrupt();
        if self.modal.is_none() {
            self.run(id, window, cx);
        }
    }

    /// A right-click in a pane's text: that pane takes focus, the caret moves to the pointer unless it is inside
    /// the selection, and the context menu opens there.
    fn on_right_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_none() && self.activity_layout().is_some_and(|l| l.bounds.contains(&ev.position)) { return; }
        #[cfg(feature = "ai")]
        if self.modal.is_none() && (self.canvas_at(ev.position) || self.over_walk(ev.position)) { return; }
        if self.modal.is_none() && self.input_state.capture.is_some() { self.cancel_input(true, cx); cx.stop_propagation(); return; }
        self.double_shift.interrupt();
        // A Git Branches row: its actions.
        if matches!(self.modal, Some(Modal::Branches { .. })) && !self.branch_hits_valid { return cx.notify(); }
        if let Some(Modal::Branches { query, .. }) = self.modal.clone()
            && let Some(l) = self.modal_layout().filter(|l| l.bounds.contains(&ev.position))
        {
            let n = ((f32::from(ev.position.y) - f32::from(l.bounds.origin.y) - l.body_top) / l.row_h).floor();
            let row = (n >= 0.0 && (n as usize) < l.visible).then(|| l.lines.get(l.first + n as usize).map(|r| r.0)).flatten().and_then(|r| r.checked_sub(FINDER_HEADER_ROWS));
            if let Some(i) = row
                && let Some(r) = self.session.state().branch_rows(&query).into_iter().nth(i)
                && !self.session.branch_actions(&r.target).is_empty()
            {
                self.modal = Some(Modal::BranchMenu { target: r.target, label: r.label, at: 0, query, row: i });
            }
            return cx.notify();
        }
        if self.evaluate_right_click(ev, cx) { return; }
        if self.modal.as_ref().is_some_and(|m| !matches!(m, Modal::Context { .. })) {
            return;
        }
        window.focus(&self.focus, cx);
        if self.test_panel_click(ev, window, cx) || self.terminal_click(ev, window, cx) { return; }
        // A variable's row in the debug view: selected, with its menu.
        if self.modal.is_none() && self.debug_pane_right_click(ev, cx) { return; }
        self.blur_terminal(cx);
        if self.csv_field().is_some() { return; }
        self.close_modal(cx);
        if self.csv_click(ev, cx) {
            let entries = self.session.context_menu();
            self.modal = Some(Modal::Context { entries, at: 0, x: f32::from(ev.position.x), y: f32::from(ev.position.y), scroll: 0.0 });
            return cx.notify();
        }
        if self.session.state().documentation().is_some() {
            self.dispatch(Command::CloseDocumentation, cx);
        }
        let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
        if let Some(tab) = self.panes.iter().find_map(|g| {
            if !(g.bar.2..g.bar.2 + tabs_h()).contains(&y) || !(g.bar.0..self.tabs_end(g)).contains(&x) { return None; }
            self.tab_hits.iter().find(|(x0, x1, id)| (*x0..*x1).contains(&x) && self.session.state().pane_tabs(g.pane).any(|t| t.id() == *id)).map(|(_, _, id)| *id)
        }) {
            self.dispatch(Command::ActivateTab(tab), cx);
            self.tree_focus = false;
            self.results_focus = false;
            let mut entries = self.session.tab_menu();
            if !entries.contains(&MenuEntry::Command(CommandId::PasteTerminalPath)) { entries.push(MenuEntry::Command(CommandId::PasteTerminalPath)); }
            self.terminal_ui.path_context = Some(self.session.terminal_path_command(None));
            self.modal = Some(Modal::Context { entries, at: 0, x, y, scroll: 0.0 });
            return cx.notify();
        }
        // In the explorer: the row under the pointer is highlighted, and its menu offers what can be made there.
        if self.session.state().shows_explorer() && x < self.sidebar_w && y >= self.body_y() {
            let row = ((y - self.body_y()) / tree_h()) as usize;
            let i = self.tree_scroll + row;
            let path = self.session.state().tree_rows().nth(i).map(|r| r.path.clone());
            if let Some(path) = path {
                // The menu is for the selection when it opens on one of its rows, else for this row alone.
                if !self.session.state().tree_marks().contains(&path) { self.dispatch(Command::ClearTreeMarks, cx); }
                self.tree_sel = Some(path);
            }
            self.tree_focus = true;
            self.tree_shown = true;
            self.remember_explorer();
            let mut entries = self.session.tree_menu();
            if !entries.contains(&MenuEntry::Command(CommandId::PasteTerminalPath)) { entries.push(MenuEntry::Command(CommandId::PasteTerminalPath)); }
            self.terminal_ui.path_context = self.tree_sel.as_ref().map(|path| self.session.terminal_path_command(Some(path)));
            self.modal = Some(Modal::Context { entries, at: 0, x, y, scroll: 0.0 });
            return cx.notify();
        }
        // On a test's run control or the blame column: the caret goes to that line, so the menu's commands act on it.
        let mark = self.run_control_at(ev.position).and_then(|(pane, c)| Some((pane, self.session.state().shown(pane)?.id(), c.line)));
        if let Some((pane, tab, line)) = mark.or_else(|| self.annotation_at(ev.position)) {
            if pane != self.session.state().focused_pane() {
                self.dispatch(Command::FocusPane(pane), cx);
            }
            let start = self.session.state().presentation_view(tab).and_then(|view| view.snapshot().line_range(line)).map(|r| r.start);
            if let Some(start) = start {
                self.dispatch(Command::Select(Selection { anchor: start, head: start }), cx);
            }
            let entries = if mark.is_some() { self.session.test_mark_menu() } else { self.session.context_menu() };
            if entries.is_empty() { return; }
            let at = entries.iter().position(|e| *e != MenuEntry::Separator).unwrap_or(0);
            self.modal = Some(Modal::Context { entries, at, x, y, scroll: 0.0 });
            return cx.notify();
        }
        let Some(g) = self.panes.iter().find(|g| g.text.contains(&ev.position)).copied() else { return };
        if g.pane != self.session.state().focused_pane() {
            self.dispatch(Command::FocusPane(g.pane), cx);
            self.rows = g.rows;
            self.text_bounds = Some(g.text);
        }
        if self.focused_markdown().is_none()
            && let Some(at) = self.byte_at(window, x, y)
            && !self.session.state().selection().is_some_and(|s| s.range().contains(&at))
        {
            self.dispatch(Command::Select(Selection { anchor: at, head: at }), cx);
        }
        // In a preview, the menu's Show in Source and Follow Link act where it was opened.
        if let Some(point) = self.preview_byte(x, y).and_then(|at| self.preview_point(at)) {
            self.dispatch(Command::PointPreview(point), cx);
        }
        let entries = self.session.context_menu();
        let at = entries.iter().position(|e| *e != MenuEntry::Separator).unwrap_or(0);
        self.modal = Some(Modal::Context { entries, at, x, y, scroll: 0.0 });
        cx.notify();
    }

    /// The open context menu's box and its rows (top, height, entry), kept inside the window: it opens to the
    /// left of or above the pointer when there is no room to the right or below.
    fn context_layout(&self) -> Option<(Bounds<Pixels>, Vec<MenuRow>)> {
        let Some(Modal::Context { entries, x, y, scroll, .. }) = &self.modal else { return None };
        let label = |e: &MenuEntry| match e {
            MenuEntry::Command(id) => id.agent().map_or_else(|| self.ui.width(id.label(), ui_size(), false), |(_, name)| self.ui.width(name, ui_size(), false)) + self.key_hint(*id).map_or(0.0, |k| self.ui.width(&k, ui_scale(12.0), false) + ui_scale(32.0)),
            // With room for its chevron.
            MenuEntry::Submenu(menu) => self.ui.width(menu.label(), ui_size(), false) + ui_scale(32.0),
            MenuEntry::Back(_) | MenuEntry::Separator => self.ui.width(e.label().unwrap_or_default(), ui_size(), false),
        };
        let (from, to) = self.span();
        let w = (entries.iter().map(label).fold(0.0, f32::max) + context_lead(entries) + ui_scale(32.0)).min((to - from).max(0.0));
        let h = (entries.iter().map(|e| context_row_height(*e)).sum::<f32>() + 8.0).min(self.height.max(0.0));
        let left = if x + w > to { x - w } else { *x }.clamp(from, (to - w).max(from));
        let top = if y + h > self.height { y - h } else { *y }.clamp(0.0, (self.height - h).max(0.0));
        let mut row = top + 4.0 - scroll;
        let rows = entries
            .iter()
            .map(|e| {
                let h = context_row_height(*e);
                row += h;
                (row - h, h, *e)
            })
            .collect();
        Some((Bounds { origin: gpui::point(px(left), px(top)), size: gpui::size(px(w), px(h)) }, rows))
    }

    /// Puts the submenu `entry` opens, or the menu it goes back to, in the open menu's place; false when it does neither.
    fn step_context(&mut self, entry: MenuEntry) -> bool {
        let Some((next, row)) = self.session.context_step(entry) else { return false };
        if let Some(Modal::Context { entries, at, scroll, .. }) = &mut self.modal { (*entries, *at, *scroll) = (next, row, 0.0); }
        self.reveal_context();
        true
    }

    fn clamp_context(&mut self) {
        if let Some(Modal::Context { entries, scroll, .. }) = &mut self.modal {
            let total: f32 = entries.iter().map(|e| context_row_height(*e)).sum();
            *scroll = scroll.clamp(0.0, (total - (self.height - 8.0).max(0.0)).max(0.0));
        }
    }

    fn reveal_context(&mut self) {
        let Some(Modal::Context { entries, at, scroll, .. }) = &mut self.modal else { return };
        let visible = (self.height - 8.0).max(0.0);
        let total: f32 = entries.iter().map(|e| context_row_height(*e)).sum();
        *scroll = scroll.clamp(0.0, (total - visible).max(0.0));
        let top: f32 = entries.iter().take(*at).map(|e| context_row_height(*e)).sum();
        let bottom = top + entries.get(*at).map_or(0.0, |e| context_row_height(*e));
        if top < *scroll { *scroll = top; }
        else if bottom > *scroll + visible { *scroll = (bottom - visible).max(0.0); }
    }

    /// The index of the open context menu's entry (a separator too) under `position`, if any.
    fn context_entry_at(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        let (b, rows) = self.context_layout()?;
        let y = f32::from(position.y);
        b.contains(&position).then(|| rows.iter().position(|(top, h, _)| (*top..top + h).contains(&y))).flatten()
    }

    /// The open context menu's box, for tests.
    pub fn context_bounds(&self) -> Option<Bounds<Pixels>> {
        self.context_layout().map(|(b, _)| b)
    }

    /// The top of the context menu's row labelled `label`, for tests.
    pub fn context_row_y(&self, label: &str) -> Option<f32> {
        self.context_layout()?.1.into_iter().find(|(_, _, e)| e.label() == Some(label)).map(|r| r.0)
    }

    /// The mouse pointer's shape: a resize arrow over or while dragging a divider, a hand over a link or a button, an
    /// I-beam over text; `None` keeps the platform's default.
    pub fn pointer(&self) -> Option<gpui::CursorStyle> {
        match self.drag.or(self.hover_divider) {
            Some(Drag::Explorer | Drag::ResultsList | Drag::Agents { .. } | Drag::Annotations { .. }) => Some(gpui::CursorStyle::ResizeLeftRight),
            Some(Drag::Split) if self.session.state().split() == Some(Split::Columns) => Some(gpui::CursorStyle::ResizeLeftRight),
            Some(Drag::Split | Drag::Results | Drag::Terminal) => Some(gpui::CursorStyle::ResizeUpDown),
            None if self.test_link_hovered() || self.link.is_some() || self.run_hovered().is_some() || self.breakpoint_hover.is_some() && self.modal.is_none() || self.mark_hovered().is_some() || self.value_hover && self.modal.is_none() || self.app_menu_hover || self.commands_hover || self.nav_hover.is_some() || self.preview_hover.is_some() || self.preview_widget_hover || self.agent_hover.is_some() => Some(gpui::CursorStyle::PointingHand),
            None if self.text_hover && self.modal.is_none() => Some(gpui::CursorStyle::IBeam),
            _ => None,
        }
    }

    /// The welcome screen's rows as last laid out (the first pane's), for tests.
    #[cfg(all(test, feature = "test-support"))]
    fn start_rows(&self) -> Vec<StartRow> { self.start_drawn.clone() }

    /// The recent projects Open Recent Project lists for `query`.
    fn recent_projects(&self, query: &str) -> Vec<code_core::start::RecentProject> {
        self.session.recent_projects(query)
    }

    /// Run welcome-screen row `i`: its command, or its recent project or file opened.
    fn run_start_item(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.session.state().start_items().into_iter().nth(i) {
            Some(StartItem::Command(id)) => self.run(id, window, cx),
            Some(StartItem::RecentFolder(root)) => self.open_root(root, cx),
            Some(StartItem::RecentFile(path)) => self.open(path, cx),
            None => {}
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field_drag_to(ev, window, cx) { return; }
        let start_hover = if self.modal.is_none() { self.start_hits.iter().find(|h| h.0.contains(&ev.position)).map(|h| h.1) } else { None };
        if start_hover != self.start_hover { self.start_hover = start_hover; cx.notify(); }
        if self.modal.is_none() && self.input_state.capture.is_some() { self.link = None; self.doc_rest = (None, None); return; }
        let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
        let over = self.annotation_at(ev.position);
        if over != self.ann_hovered() {
            cx.notify();
        }
        self.ann_hover = over.is_some().then_some(ev.position);
        let over_breakpoint = self.modal.is_none().then(|| self.debug_column_at(ev.position)).flatten();
        if over_breakpoint != self.breakpoint_hover { self.breakpoint_hover = over_breakpoint; cx.notify(); }
        let over_run = self.modal.is_none().then(|| self.run_control_at(ev.position)).flatten();
        let over_mark = self.modal.is_none().then(|| self.hierarchy_mark_at(ev.position)).flatten();
        let value_hover = self.modal.is_none() && self.value_at(ev.position).is_some();
        if over_run != self.run_hovered() || over_mark != self.mark_hovered() || value_hover != self.value_hover {
            cx.notify();
        }
        self.run_hover = (over_run.is_some() || over_mark.is_some()).then_some(ev.position);
        self.value_hover = value_hover;
        // The find box control under the pointer shows its tooltip.
        let find_hover = if self.modal.is_some() { None } else {
            self.panes.iter().find_map(|g| self.find_box(g).filter(|b| b.bounds.contains(&ev.position)).and_then(|b| Some((g.pane, b.control_at(ev.position)?))))
        };
        if find_hover != self.find_hover { self.find_hover = find_hover; cx.notify(); }
        let app_menu_hover = self.app_menu_button().contains(&ev.position);
        let commands_hover = self.modal.is_none() && self.commands_button().is_some_and(|b| b.contains(&ev.position));
        if (app_menu_hover, commands_hover) != (self.app_menu_hover, self.commands_hover) {
            self.app_menu_hover = app_menu_hover;
            self.commands_hover = commands_hover;
            cx.notify();
        }
        if matches!(self.modal, Some(Modal::AppMenu { .. } | Modal::CommandGroup { .. }))
            && let Some(l) = self.modal_layout().filter(|l| l.bounds.contains(&ev.position))
        {
            let n = ((y - f32::from(l.bounds.origin.y) - l.body_top) / l.row_h).floor();
            if n >= 0.0 && (n as usize) < l.visible && let Some(&(row, ..)) = l.lines.get(l.first + n as usize)
                && let Some(Modal::AppMenu { at } | Modal::CommandGroup { at, .. }) = &mut self.modal
                && *at != row
            {
                *at = row;
                cx.notify();
            }
        }
        // Search Everywhere: the row under the pointer is selected, its tab under the pointer lit.
        if matches!(self.modal, Some(Modal::Navigation { .. })) {
            if self.navigation_hover(ev.position) { cx.notify(); }
            return;
        }
        let modal_hover = if let Some(form) = self.form_layout() {
            form.buttons.into_iter().find(|b| b.contains(&ev.position))
        } else if let Some(Modal::StatusDetails { kind, .. }) = self.modal.as_ref() {
            self.modal_layout().and_then(|l| l.details_buttons(self.pop_w(), &self.details_labels(*kind)).into_iter().find(|b| b.contains(&ev.position)))
        } else { None };
        if self.modal_hover != modal_hover { self.modal_hover = modal_hover; cx.notify(); }
        let hover = self.modal.is_none().then(|| self.nav_buttons().into_iter().filter(|_| (0.0..toolbar_h()).contains(&y))
            .chain(self.explorer_buttons().into_iter().filter(|_| (self.bar_h()..self.body_y()).contains(&y))).find(|b| (b.0..b.1).contains(&x)).map(|b| b.2)).flatten().or_else(|| {
                if self.modal.is_some() { None }
                else if y >= self.height - self.status_h() && self.status_h() > 0.0 { self.status_action_at(ev.position) }
                else { self.tab_button_at(x, y).and_then(Result::ok).or_else(|| self.results_buttons().into_iter().find(|(b, ..)| b.contains(&ev.position)).map(|(_, id, _)| id)).or_else(|| self.test_button_at(ev.position)) }
            });
        self.test_panel_hover(ev.position, cx);
        let more_hover = self.modal.is_none() && matches!(self.tab_button_at(x, y), Some(Err(_)));
        let tab_hover = self.modal.is_none().then(|| self.panes.iter().find(|g| (g.bar.2..g.bar.2 + tabs_h()).contains(&y) && (g.bar.0..self.tabs_end(g)).contains(&x))).flatten()
            .and_then(|g| self.tab_hits.iter().find(|(a, b, id)| (*a..*b).contains(&x) && self.session.state().pane_tabs(g.pane).any(|t| t.id() == *id))).map(|h| h.2);
        let tip = self.modal.is_none().then(|| self.button_tip(ev.position)).flatten();
        if (more_hover, tab_hover) != (self.more_hover, self.tab_hover) || tip.as_ref() != self.bar_tip.as_ref().map(|t| &t.0) {
            (self.more_hover, self.tab_hover) = (more_hover, tab_hover);
            self.bar_tip = tip.map(|tip| (tip, ev.position));
            cx.notify();
        }
        let preview_hover = self.modal.is_none().then(|| self.panes.iter().find_map(|g| {
            let (b, _) = self.preview_button(*g)?;
            switch_segments(b).iter().position(|s| s.contains(&ev.position)).map(|i| (g.pane, i))
        })).flatten();
        if preview_hover != self.preview_hover {
            self.preview_hover = preview_hover;
            cx.notify();
        }
        // A preview's Copy and its outline's headings are pressed like buttons.
        let widget = self.modal.is_none() && self.preview_hit(x, y).is_some();
        if widget != self.preview_widget_hover {
            self.preview_widget_hover = widget;
            cx.notify();
        }
        let bar_hover = hover.is_some() && (0.0..toolbar_h()).contains(&y);
        if (hover, bar_hover) != (self.nav_hover, self.bar_hover) {
            (self.nav_hover, self.bar_hover) = (hover, bar_hover);
            cx.notify();
        }
        // The pointer over a context-menu entry highlights it, as Up and Down do (a separator keeps the highlight).
        if let Some(i) = self.context_entry_at(ev.position)
            && let Some(Modal::Context { entries, at, .. }) = &mut self.modal
            && entries[i] != MenuEntry::Separator
            && *at != i
        {
            *at = i;
            cx.notify();
        }
        if self.modal.is_some() {
            self.dragging = false;
            self.drag = None;
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.dragging = false; // released (perhaps outside the window)
        }
        // Before the terminals' panels take the pointer: what it left in the text goes out.
        self.hover_link(window, x, y, ev.modifiers.control || ev.modifiers.platform, cx);
        self.rest_pointer(window, ev, cx);
        if self.terminal_drag_move(ev, cx) { return; }
        #[cfg(feature = "ai")]
        let walk = self.over_walk(ev.position);
        #[cfg(not(feature = "ai"))]
        let walk = false;
        let gutter = self.panes.iter().find(|g| !walk && g.text.contains(&ev.position) && x < f32::from(g.text.origin.x) + g.gutter()).map(|g| g.pane);
        let text_hover = !walk && self.panes.iter().any(|g| g.text.contains(&ev.position) && {
            let i = g.pane as usize;
            self.markdown[i].is_some() || self.source_geometry[i].is_some() && x >= f32::from(g.text.origin.x) + g.gutter()
        });
        if text_hover != self.text_hover {
            self.text_hover = text_hover;
            cx.notify();
        }
        if gutter != self.gutter_hover {
            self.gutter_hover = gutter;
            cx.notify();
        }
        #[cfg(feature = "ai")]
        self.result_move(ev.position, cx);
        let divider = self.divider_at(x, y);
        if divider != self.hover_divider {
            self.hover_divider = divider;
            cx.notify();
        }
        if let Some(drag) = self.drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                return self.end_drag(cx); // released outside the window
            }
            self.drag_to(drag, x, y, cx);
            return cx.notify();
        }
        if self.rail_drag(y, ev.pressed_button == Some(MouseButton::Left)) { return cx.notify(); }
        if self.preview_drag && ev.pressed_button == Some(MouseButton::Left) {
            let anchor = self.focused_markdown().and_then(|m| m.selection).map(|s| s.0);
            if let (Some(anchor), Some(at)) = (anchor, self.preview_byte(x, y)) {
                self.select_preview(Some((anchor, at)), cx);
            }
            return;
        }
        self.preview_drag = false;
        if !self.dragging || ev.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
        // Past the text's top or bottom the view keeps scrolling while the button is held, the selection with it.
        let past = self.text_bounds.map_or(0.0, |b| {
            let (top, bottom) = (f32::from(b.top()), f32::from(b.bottom()));
            if y < top { y - top } else if y > bottom { y - bottom } else { 0.0 }
        });
        self.drag_scroll = (x, y, lenz_gpui::scroll::drag_rows(past, line_h()), if past == 0.0 { 0.0 } else { self.drag_scroll.3 });
        if past != 0.0 {
            if !self.drag_ticking { self.drag_ticking = true; self.drag_tick(window, cx); }
            return;
        }
        let (Some(at), Some(s)) = (self.byte_at(window, x, y), self.session.state().selection()) else { return };
        self.dispatch(Command::Select(Selection { head: at, ..s }), cx);
    }

    /// While a drag selection is held past the text's top or bottom: every tick, take the selection to the edge row
    /// under the pointer's column and scroll on, until the button is released, the pointer returns, a dialog opens or
    /// another tab shows.
    fn drag_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.session.state().active().map(|t| t.id());
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(lenz_gpui::scroll::DRAG_TICK).await;
                let go = this.update_in(cx, |v: &mut Self, window, cx| {
                    let (x, _, rows, _) = v.drag_scroll;
                    let bounds = v.text_bounds.filter(|_| v.dragging && rows != 0.0 && v.modal.is_none() && v.session.state().active().map(|t| t.id()) == tab);
                    let Some(bounds) = bounds else { v.drag_ticking = false; v.drag_scroll.3 = 0.0; return false };
                    // the row at the edge the pointer left through
                    let y = if rows < 0.0 { f32::from(bounds.top()) + 1.0 } else { f32::from(bounds.bottom()) - 1.0 };
                    if let (Some(at), Some(s)) = (v.byte_at(window, x, y), v.session.state().selection()) && at != s.head {
                        v.dispatch(Command::Select(Selection { head: at, ..s }), cx);
                    }
                    let steps = lenz_gpui::scroll::steps(&mut v.drag_scroll.3, rows);
                    if steps != 0 { v.dispatch(Command::ScrollRows(steps), cx); }
                    true
                }).unwrap_or(false);
                if !go { break; }
            }
        }).detach();
    }

    fn on_mouse_up(&mut self, ev: &gpui::MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // A released button ends the drag selection at once, and with it the scrolling past an edge.
        if ev.button == MouseButton::Left { self.dragging = false; self.field_drag = None; if self.find_pressed.take().is_some() { cx.notify(); } }
        if self.modal.is_some() { self.drag = None; self.terminal_ui.explorer_drag = None; self.terminal_ui.mouse_capture = None; return; }
        if self.terminal_drag_end(ev, cx) { self.drag = None; self.tab_drop = None; return; }
        self.preview_drag = false;
        for m in self.markdown.iter_mut().flatten() { m.rail_grab = None; }
        if let Some(Drag::Scrollbar { pane, shown, moved: false, .. }) = self.drag && self.shown_buffer(pane) == Some(shown) { self.scrollbar_release(pane, f32::from(ev.position.y), cx); }
        self.end_drag(cx);
    }

    /// The divider at a window point, if any: the explorer's edge, the results panel's top, the split.
    fn divider_at(&self, x: f32, y: f32) -> Option<Drag> {
        let near = |a: f32, b: f32| (a - b).abs() <= 3.0;
        for g in &self.panes {
            if g.ann > 0.0 && near(x, f32::from(g.text.origin.x)) && y >= f32::from(g.text.top()) && y < f32::from(g.text.bottom()) {
                let tab = self.session.state().shown(g.pane)?;
                let view = self.session.state().view(tab.id())?;
                return Some(Drag::Annotations { pane: g.pane, tab: tab.id(), key: view.snapshot().key() });
            }
        }
        let below_toolbar = y >= self.body_y() && y < self.panel_top.min(self.body_bottom());
        if self.on_terminal_edge(gpui::point(px(x), px(y))) {
            return Some(Drag::Terminal);
        }
        if self.panel_top < f32::MAX && near(y, self.panel_top) {
            return Some(Drag::Results);
        }
        if self.on_test_split(gpui::point(px(x), px(y))) { return Some(Drag::ResultsList); }
        if self.panel_list_w < self.width && near(x, self.panel_list_w) && y >= self.panel_list_y - if self.debug_panel_shown() { debug_panel::list_head() } else { 0.0 } && y < self.body_bottom() {
            return Some(Drag::ResultsList);
        }
        if self.sidebar_w > 0.0 && self.sidebar_w < self.width && near(x, self.sidebar_w) && below_toolbar {
            return Some(Drag::Explorer);
        }
        match self.session.state().split() {
            Some(Split::Columns) if near(x, self.split_at) && below_toolbar => Some(Drag::Split),
            Some(Split::Rows) if self.panes.len() > 1 && x > self.sidebar_w && near(y, self.split_at) => Some(Drag::Split),
            _ => None,
        }
    }

    /// Follow the pointer: a divider moves (sizes stay within reach of every panel), a tab shows where it would land.
    fn drag_to(&mut self, drag: Drag, x: f32, y: f32, cx: &mut Context<Self>) {
        let permille = |k: f32| Some((k * 1000.0).round() as u32);
        let top = self.body_y();
        match drag {
            Drag::Annotations { pane, tab, key } => {
                if self.session.state().shown(pane).is_none_or(|t| t.id() != tab) || self.session.state().view(tab).is_none_or(|v| v.snapshot().key() != key || v.tab().annotation_cols() == 0) { self.drag = None; return; }
                let Some(g) = self.panes.iter().find(|g| g.pane == pane) else { self.drag = None; return };
                let left = f32::from(g.text.origin.x) - g.ann;
                let max = ((f32::from(g.text.right()) - left - g.gutter() - 52.0) / self.char_w).floor().max(12.0) as usize;
                let width = ((x - left - 12.0) / self.char_w).round().max(12.0) as usize;
                self.dispatch(Command::ResizeAnnotations { width: width.min(max), commit: false }, cx);
            }
            Drag::Tree { grab } => {
                let Some((top, h, list)) = self.tree_bar() else { self.drag = None; return };
                self.tree_scroll = lenz_gpui::popup::first_at(y - top - grab, h, list);
            }
            Drag::Explorer => self.layout.explorer_width = Some(x.clamp(120.0, (self.width - 160.0).max(120.0)).round() as u32),
            Drag::Results => {
                let bottom = self.body_bottom();
                self.layout.results_permille = permille(((bottom - y) / (bottom - top).max(1.0)).clamp(0.05, 0.95));
            }
            Drag::ResultsList => self.layout.results_list_permille = permille(self.test_split_share(x).unwrap_or(x / self.width.max(1.0)).clamp(0.15, 0.85)),
            Drag::Terminal => {
                if self.terminal_height() == 0.0 { self.drag = None; return; }
                let (bottom, available) = self.terminal_room();
                self.layout.terminal_permille = permille(((bottom - y) / available.max(1.0)).clamp(0.05, 0.95));
            }
            Drag::Agents { grab } => {
                let Some((_, width)) = self.dock else { self.drag = None; return };
                let free = terminal::EDGE;
                self.agent_drag = Some(((width - free - (self.agent_reach(x) - grab)) / self.char_w).round().max(0.0) as usize);
            }
            Drag::Split => {
                let k = match self.session.state().split() {
                    Some(Split::Rows) => (y - top) / (self.panel_top.min(self.body_bottom()) - top - tabs_h()).max(1.0),
                    _ => (x - self.sidebar_w) / (self.width - self.sidebar_w).max(1.0),
                };
                self.layout.split_permille = permille(k.clamp(0.1, 0.9));
            }
            Drag::Tab { id, x: x0, y: y0, moved } => {
                let moved = moved || (x - x0).hypot(y - y0) > 6.0;
                self.drag = Some(Drag::Tab { id, x: x0, y: y0, moved });
                self.tab_drop = if moved { self.drop_target(id, x, y) } else { None };
            }
            Drag::Scrollbar { pane, shown, grab, y: y0, moved } => {
                if self.shown_buffer(pane) != Some(shown) { self.drag = None; return; }
                let moved = moved || (y - y0).abs() > 2.0;
                self.drag = Some(Drag::Scrollbar { pane, shown, grab, y: y0, moved });
                let Some(g) = self.panes.iter().find(|g| g.pane == pane).copied().filter(|_| moved) else { return };
                let Some((bar, _)) = self.scrollbar(&g) else { return };
                let len = f32::from(g.bar_strip.size.height);
                self.scrollbar_to(pane, bar.top_at(y - f32::from(g.bar_strip.origin.y) - grab, len, THUMB_MIN), cx);
            }
        }
    }

    /// Where tab `id` dropped at a window point would go: a pane's tab bar (between its tabs) or its text (last).
    fn drop_target(&self, id: TabId, x: f32, y: f32) -> Option<(u8, usize, f32)> {
        let g = self.panes.iter().find(|g| (g.bar.2..g.bar.2 + tabs_h()).contains(&y) && (g.bar.0..g.bar.1).contains(&x) || g.text.contains(&gpui::point(px(x), px(y))) || g.bar_strip.contains(&gpui::point(px(x), px(y))))?;
        let state = self.session.state();
        let in_bar = (g.bar.2..g.bar.2 + tabs_h()).contains(&y);
        if !in_bar && state.tabs().iter().any(|t| t.id() == id && t.pane() == g.pane) {
            return None; // over its own pane's text: it stays
        }
        let others: Vec<(f32, f32)> = state.pane_tabs(g.pane).filter(|t| t.id() != id).filter_map(|t| self.tab_hits.iter().find(|h| h.2 == t.id()).map(|h| (h.0, h.1))).collect();
        let index = if in_bar { others.iter().filter(|(a, b)| (a + b) / 2.0 < x).count() } else { others.len() };
        let mark = others.get(index).map_or_else(|| others.last().map_or(g.bar.0, |t| t.1), |t| t.0);
        Some((g.pane, index, mark))
    }

    /// A drag ends: a moved divider's sizes are kept (and remembered), a moved tab goes where it was dropped.
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(Drag::Annotations { pane, tab, key }) => {
                if self.session.state().shown(pane).is_some_and(|t| t.id() == tab) && self.session.state().view(tab).is_some_and(|v| v.snapshot().key() == key && v.tab().annotation_cols() != 0) {
                    self.dispatch(Command::ResizeAnnotations { width: self.layout.annotation_cols(), commit: true }, cx);
                }
            }
            Some(Drag::Tab { id, moved: true, .. }) => {
                if let Some((pane, index, _)) = self.tab_drop {
                    self.dispatch(Command::MoveTab { tab: id, pane, index }, cx);
                }
            }
            Some(Drag::Tab { .. } | Drag::Scrollbar { .. } | Drag::Tree { .. }) | None => {}
            Some(Drag::Agents { .. }) => if let Some(share) = self.agent_drag.take().and_then(|columns| self.session.state().agent_share(columns)) {
                self.layout.agent_permille = Some(share);
                self.dispatch(Command::SetLayout(self.layout), cx);
            },
            Some(Drag::Explorer | Drag::Results | Drag::ResultsList | Drag::Split | Drag::Terminal) => self.dispatch(Command::SetLayout(self.layout), cx),
        }
        self.tab_drop = None;
        cx.notify();
    }

    /// The tree's visible lines (from its scroll), with `selected` the highlighted row's index.
    /// The explorer's scrollbar: its track's top and height in the window, and the rows it stands for. `None` while
    /// the explorer is hidden.
    fn tree_bar(&self) -> Option<(f32, f32, lenz_gpui::popup::Scrolled)> {
        (self.sidebar_w > 0.0 && self.tree_rows > 0).then(|| (self.body_y(), self.tree_rows as f32 * tree_h(), lenz_gpui::popup::Scrolled { total: self.tree_len(), first: self.tree_scroll, visible: self.tree_rows }))
    }

    pub fn tree_lines(&self, selected: usize) -> Vec<TreeLine> {
        self.session.state().tree_rows().enumerate().skip(self.tree_scroll).take(self.tree_rows).map(|(i, r)| TreeLine {
                path: r.path.clone(),
                depth: r.depth,
                expanded: r.dir,
                icon: self.tree_icon(r),
                name: r.name.to_string(),
                highlight: self.session.state().explorer_search().ranges(&r.name).collect(),
                error: self.session.state().row_problem_count(r) > 0,
                selected: i == selected,
                marked: self.session.state().tree_marks().contains(&r.path),
                hidden: r.hidden(),
                tone: self.session.state().row_tone(r),
                status: self.session.state().row_status(r),
                dirty: self.session.state().row_dirty(r),
                #[cfg(feature = "ai")]
                steps: self.session.state().walk_steps(&r.path),
            }).collect()
    }

    /// The file's source/preview (or source/table) switch, two icons floating at the top-right of its text (below
    /// the find box while that is open). Panes too small for it keep the keyboard and menu action.
    pub fn preview_button(&self, pane: PaneGeom) -> Option<(Bounds<Pixels>, code_core::session::Action)> {
        let control = self.session.csv_control(pane.pane).or_else(|| self.session.preview_control(pane.pane))?;
        let (width, height) = (2.0 * SWITCH_W + 1.0, line_h() + 4.0);
        let text = pane.text;
        let top = self.find_box(&pane).map_or(f32::from(text.origin.y) + 4.0, |b| f32::from(b.bounds.bottom()) + 4.0);
        let x = f32::from(text.right()) - 8.0 - width;
        if x < f32::from(text.origin.x) + 8.0 * self.char_w || top + height > f32::from(text.bottom()) { return None; }
        Some((Bounds { origin: gpui::point(px(x), px(top)), size: gpui::size(px(width), px(height)) }, control))
    }

    /// The switch's segment that does something (the mode not shown), for a click.
    pub fn preview_target(&self, pane: PaneGeom) -> Option<Bounds<Pixels>> {
        let (b, control) = self.preview_button(pane)?;
        Some(switch_segments(b)[usize::from(!switch_rendered(&control))])
    }

    /// Scroll the preview to `to` pixels (clamped), reporting the reading line it now shows to the core.
    fn focused_markdown(&self) -> Option<&PreviewView> {
        self.markdown[self.session.state().focused_pane() as usize].as_ref()
    }

    /// The focused preview's rendered-text byte under a window point.
    fn preview_byte(&self, x: f32, y: f32) -> Option<usize> {
        let (m, b) = (self.focused_markdown()?, self.text_bounds?);
        m.layout.as_ref()?.byte_at(x - f32::from(b.origin.x), y - f32::from(b.origin.y) + m.top)
    }

    /// Rendered byte `at` of the focused preview's layout as the core names it: the tab and the version that layout
    /// was made from (a layout standing in for a newer preview names its own, older version).
    fn preview_point(&self, at: usize) -> Option<code_core::session::PreviewPoint> {
        let m = self.focused_markdown()?;
        let layout = m.layout.as_ref()?;
        Some(code_core::session::PreviewPoint { tab: m.tab, version: layout.preview.version, rendered: at })
    }

    /// The focused preview's selected rendered text (empty when nothing is selected).
    fn preview_text(&self) -> Option<String> {
        let m = self.focused_markdown()?;
        let layout = m.layout.as_ref()?;
        Some(m.selection.map(|(a, h)| layout.text_of(a.min(h)..a.max(h))).unwrap_or_default())
    }

    /// Select the focused preview's rendered text; on Linux a non-empty selection becomes the primary selection.
    fn select_preview(&mut self, selection: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let i = self.session.state().focused_pane() as usize;
        let Some(m) = self.markdown[i].as_mut() else { return };
        if m.selection == selection {
            return;
        }
        m.selection = selection;
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(text) = self.preview_text().filter(|t| !t.is_empty()) {
            cx.write_to_primary(ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    /// For tests: the window point over the second character of `word`'s first appearance in the focused preview.
    pub fn preview_point_of(&self, word: &str) -> Option<(f32, f32)> {
        self.preview_point_in(self.session.state().focused_pane(), word)
    }

    /// For tests: the window point over the second character of `word`'s first appearance in pane `pane`'s preview.
    pub fn preview_point_in(&self, pane: u8, word: &str) -> Option<(f32, f32)> {
        let m = self.markdown.get(pane as usize)?.as_ref()?;
        let b = self.panes.iter().find(|g| g.pane == pane)?.text;
        let layout = m.layout.as_ref()?;
        let text = &layout.preview.doc.text;
        layout.rows.iter().flat_map(|r| r.pieces.iter().map(move |p| (r, p))).find_map(|(r, p)| {
            let at = text.get(p.range.clone())?.find(word)?;
            let x = f32::from(b.origin.x) + p.x + f32::from(p.shaped.x_for_index(at + 1));
            Some((x, f32::from(b.origin.y) + r.y - m.top + r.h / 2.0))
        })
    }

    /// For tests: the window point over pane `pane`'s ↑ (`up`) or ↓ hierarchy marker on 0-based `line`, a shown row.
    pub fn hierarchy_mark_point(&self, pane: u8, line: usize, up: bool) -> Option<(f32, f32)> {
        let g = self.panes.iter().find(|g| g.pane == pane && g.hier > 0.0)?;
        let state = self.session.state();
        let tab = state.shown(pane)?;
        let rows = state.presentation_view(tab.id())?.layout_rows(g.rows, state.wrap_cols(tab)).rows;
        let row = rows.iter().position(|r| r.line == line && r.index == 0)?;
        let x = f32::from(g.text.origin.x) - g.ann - g.run - g.hier + g.hier * if up { 0.25 } else { 0.75 };
        Some((x, f32::from(g.text.origin.y) + (row as f32 + 0.5) * line_h()))
    }

    /// For tests: the window point over byte `at` of the focused text, on the first shown line, unwrapped, ASCII.
    pub fn text_point_of(&self, at: usize) -> Option<(f32, f32)> {
        let b = self.text_bounds?;
        let line = self.session.state().presentation_view(self.session.state().active()?.id())?.snapshot().line_range(0)?;
        let x = f32::from(b.origin.x) + self.pane_metrics(self.session.state().focused_pane()).num_w + 8.0 + (at.checked_sub(line.start)? as f32 + 0.5) * self.char_w;
        Some((x, f32::from(b.origin.y) + line_h() / 2.0))
    }

    /// Pane `g`'s scrollbar: the core's over shown lines, with its marks; a Markdown preview's (pixels) or a CSV
    /// table's (rows) measured here, without marks. `None` without a strip or anything to measure.
    fn scrollbar(&self, g: &PaneGeom) -> Option<(Scrollbar, Vec<Mark>)> {
        if g.bar_strip.size.width <= px(0.0) { return None; }
        let state = self.session.state();
        if let Some(bar) = state.scrollbar(g.pane) { return Some(bar); }
        if let Some(view) = state.shown(g.pane).and_then(|t| state.csv(t.id())) {
            return Some((Scrollbar { total: view.row_count() as f64, top: view.top as f64, visible: view.rows.max(1) as f64 }, Vec::new()));
        }
        let m = self.markdown[g.pane as usize].as_ref()?;
        Some((Scrollbar { total: f64::from(m.layout.as_ref()?.height), top: f64::from(m.top), visible: f64::from(g.rows as f32 * line_h()) }, Vec::new()))
    }

    /// Scroll `pane` so its [`Self::scrollbar`] top is `top`: a table's row, a preview's pixel, else a shown line.
    fn scrollbar_to(&mut self, pane: u8, top: f64, cx: &mut Context<Self>) {
        let state = self.session.state();
        let Some(tab) = state.shown(pane) else { return };
        if let Some(view) = state.csv(tab.id()) {
            let rows = top.round() as isize - view.top as isize;
            return self.dispatch(Command::Csv(code_core::csv::Command::Scroll { rows, columns: 0 }), cx);
        }
        if self.markdown[pane as usize].as_ref().is_some_and(|m| m.layout.is_some()) { return self.scroll_preview(pane, top as f32, cx); }
        let Some(line) = state.view(tab.id()).map(|view| view.visible().line_at_row(top.round().max(0.0) as usize)) else { return };
        self.dispatch(Command::Scroll(line), cx);
    }

    /// A press on pane `g`'s scrollbar at window `y`, its pane focused first (as the wheel does): the thumb starts a
    /// drag, a mark goes to its line (Back returns), the track pages toward the press.
    fn scrollbar_press(&mut self, g: PaneGeom, y: f32, cx: &mut Context<Self>) {
        if g.pane != self.session.state().focused_pane() {
            self.dispatch(Command::FocusPane(g.pane), cx);
            self.rows = g.rows;
            self.text_bounds = Some(g.text);
        }
        let Some((bar, marks)) = self.scrollbar(&g) else { return };
        let (at, len) = (y - f32::from(g.bar_strip.origin.y), f32::from(g.bar_strip.size.height));
        let placed = scrollbar::place(&marks, bar.total, track_cells(len));
        match scrollbar::hit(&bar, &placed, &marks, at, len, THUMB_MIN) {
            Hit::Thumb => {
                let Some(shown) = self.shown_buffer(g.pane) else { return };
                let start = bar.thumb(len, THUMB_MIN).map_or(0.0, |t| t.0);
                self.drag = Some(Drag::Scrollbar { pane: g.pane, shown, grab: at - start, y, moved: false });
            }
            hit => {
                // the keys act on the text after a mark or a page, as after a click on the text
                (self.tree_focus, self.results_focus) = (false, false);
                match hit {
                    Hit::Mark(i) => self.go_to_mark(marks[i].target, cx),
                    Hit::Above => self.scrollbar_to(g.pane, bar.page(false), cx),
                    _ => self.scrollbar_to(g.pane, bar.page(true), cx),
                }
            }
        }
    }

    /// A thumb released where it was pressed: the mark under it, if any, as a click on the mark.
    fn scrollbar_release(&mut self, pane: u8, y: f32, cx: &mut Context<Self>) {
        let Some(g) = self.panes.iter().find(|g| g.pane == pane).copied() else { return };
        let Some((bar, marks)) = self.scrollbar(&g) else { return };
        let len = f32::from(g.bar_strip.size.height);
        let placed = scrollbar::place(&marks, bar.total, track_cells(len));
        if let Some(i) = scrollbar::mark_at(&placed, &marks, y - f32::from(g.bar_strip.origin.y), len) { self.go_to_mark(marks[i].target, cx); }
    }

    /// What pane `pane` shows: its tab and that tab's file.
    fn shown_buffer(&self, pane: u8) -> Option<(TabId, code_core::text::BufferId)> {
        let state = self.session.state();
        let tab = state.shown(pane)?.id();
        Some((tab, state.view(tab)?.snapshot().key().buffer))
    }

    fn go_to_mark(&mut self, line: usize, cx: &mut Context<Self>) {
        self.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: u32::try_from(line + 1).unwrap_or(u32::MAX), column: None }), cx);
    }

    /// Scroll pane `pane`'s preview to pixel `to`; the source follows when the pane is focused (a session scroll moves
    /// the active tab).
    fn scroll_preview(&mut self, pane: u8, to: f32, cx: &mut Context<Self>) {
        let focused = pane == self.session.state().focused_pane();
        let Some(rows) = self.panes.iter().find(|g| g.pane == pane).map(|g| g.rows) else { return };
        let view = rows as f32 * line_h();
        let Some(m) = self.markdown[pane as usize].as_mut() else { return };
        let Some(layout) = &m.layout else { return };
        m.top = to.min(layout.height - view).max(0.0);
        let line = layout.row_at(m.top).map(|r| r.line);
        cx.notify();
        if let Some(line) = line.filter(|&l| focused && l != m.line) {
            m.line = line;
            self.dispatch(Command::Scroll(line), cx);
        }
    }

    /// The reading style of documentation popups: the page's, compact.
    fn popup_style(&mut self, window: &Window) -> Arc<lenz_gpui::markdown::ReadingStyle> {
        let page = self.reading_style(window);
        if let Some((from, style)) = &self.reading_popup
            && Arc::ptr_eq(from, &page)
        {
            return style.clone();
        }
        let style = Arc::new(page.compact());
        self.reading_popup = Some((page, style.clone()));
        style
    }

    /// While the outline rail's thumb is held: the rail follows the pointer. False when no thumb is held (or the
    /// button was released outside the window, which lets go of it).
    fn rail_drag(&mut self, y: f32, pressed: bool) -> bool {
        let pane = self.session.state().focused_pane() as usize;
        let Some(b) = self.text_bounds else { return false };
        let Some(m) = self.markdown[pane].as_mut() else { return false };
        let Some(grab) = m.rail_grab else { return false };
        if !pressed { m.rail_grab = None; return false; }
        let Some(layout) = m.layout.clone() else { return false };
        let h = f32::from(b.size.height);
        let offset = layout.rail_offset_at(y - f32::from(b.origin.y) - grab, m.top, h, m.rail);
        m.rail = Some(layout.rail_scrolled(m.top, h, offset));
        true
    }

    /// What of the focused preview's own controls is at a point: a heading of its outline rail (the place its
    /// section starts), or a code block's Copy (the code).
    fn preview_hit(&self, x: f32, y: f32) -> Option<PreviewHit> {
        let (m, b) = (self.focused_markdown()?, self.text_bounds?);
        let layout = m.layout.as_ref()?;
        let (lx, ly) = (x - f32::from(b.origin.x), y - f32::from(b.origin.y));
        if lx < 0.0 || ly < 0.0 || ly >= f32::from(b.size.height) { return None; }
        if let Some(grab) = layout.on_rail_thumb(lx, ly, m.top, f32::from(b.size.height), m.rail) {
            return Some(PreviewHit::RailThumb(grab));
        }
        if let Some(item) = layout.outline_at(lx, ly, m.top, f32::from(b.size.height), m.rail) {
            return Some(PreviewHit::Section(item.y));
        }
        let block = layout.copy_at(lx, ly + m.top)?;
        Some(PreviewHit::Copy(block, layout.preview.doc.blocks.get(block)?.text.start))
    }

    /// The reading style for the current palette.
    fn reading_style(&mut self, window: &Window) -> Arc<lenz_gpui::markdown::ReadingStyle> {
        let palette = self.session.state().palette().clone();
        if let Some((p, style)) = &self.reading
            && Arc::ptr_eq(p, &palette)
        {
            return style.clone();
        }
        let body = lenz_gpui::markdown::reading_font(fonts().reading_font.as_deref(), window.text_system());
        let style = Arc::new(lenz_gpui::markdown::ReadingStyle::new(&palette, self.font.clone(), body, font_size()));
        self.reading = Some((palette, style.clone()));
        style
    }

    /// The preview to draw now, laid out for the text area `width` wide and scrolled to the core's reading line
    /// when it moved; textures for its visible images (made off the UI thread). `None` when no preview is shown.
    fn preview_frame(&mut self, pane: u8, window: &Window, width: f32, rows: usize, cx: &mut Context<Self>) -> Option<PreviewFrame> {
        let state = self.session.state();
        let i = pane as usize;
        let shown = state.presentation_shown(pane);
        let source = shown.and_then(|tab| state.presentation_view(tab.id()));
        let (Some(Rendering::Preview(p)), Some(tab), Some(doc)) = (source.as_ref().and_then(|v| v.rendering()), shown, source.as_ref().map(|v| v.snapshot())) else {
            self.markdown[i] = None; // its layout and textures go with it
            return None;
        };
        let (p, line, tab, doc, palette) = (p.clone(), tab.top_line(), tab.id(), doc.clone(), state.palette().clone());
        match self.markdown[i].as_mut() {
            Some(m) if m.tab == tab && m.doc.ptr_eq(&Arc::downgrade(&p.doc)) => {}
            // The same tab's next version (an edit followed): its layout stands in until the new one is shaped, so
            // a preview beside the source never blanks while typing; the old selection does not carry over.
            Some(m) if m.tab == tab && m.layout.is_some() => {
                m.doc = Arc::downgrade(&p.doc);
                m.selection = None;
                m.resized = None;
                m.rail = None; // its headings may have moved
            }
            _ => self.markdown[i] = Some(PreviewView { tab, doc: Arc::downgrade(&p.doc), layout: None, building: None, top: 0.0, line: usize::MAX, textures: Default::default(), resized: None, settle: None, selection: None, rail: None, rail_grab: None }),
        }
        let style = self.reading_style(window);
        let m = self.markdown[i].as_mut()?;
        let fresh = m.layout.as_ref().is_some_and(|l| Arc::ptr_eq(&l.preview, &p) && l.width == width && Arc::ptr_eq(&l.style, &style) && Arc::ptr_eq(&l.palette, &palette));
        let building = m.building.as_ref().is_some_and(|(q, w, _)| q.upgrade().is_some_and(|q| Arc::ptr_eq(&q, &p)) && *w == width);
        // Only the width changed: the current layout stands in until the new width has held for SETTLE.
        let resizing = !fresh && m.layout.as_ref().is_some_and(|l| Arc::ptr_eq(&l.preview, &p) && Arc::ptr_eq(&l.style, &style) && Arc::ptr_eq(&l.palette, &palette));
        let settled = match m.resized {
            Some((w, since)) if w == width => since.elapsed() >= SETTLE,
            _ => false,
        };
        if resizing && !settled && !building {
            if m.resized.is_none_or(|(w, _)| w != width) {
                m.resized = Some((width, std::time::Instant::now()));
                m.settle = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SETTLE).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                }));
            }
        } else if !fresh && !building {
            m.resized = None;
            // Shaped with a text system of its own: the window's per-frame layout cache is for the frame drawn.
            let ts = gpui::WindowTextSystem::new(cx.text_system().clone());
            let (job, weak) = (p.clone(), Arc::downgrade(&p));
            let task = cx.spawn(async move |this, cx| {
                let layout = cx.background_executor().spawn(async move {
                    #[cfg(feature = "perf-probe")]
                    let started = std::time::Instant::now();
                    let layout = preview::Layout::new(job, width, style, palette, &|b| doc.line_of(b), &ts);
                    #[cfg(feature = "perf-probe")]
                    eprintln!("lenz-code: preview layout {:.2} ms, {} rows", started.elapsed().as_secs_f64() * 1000.0, layout.rows.len());
                    layout
                }).await;
                let _ = this.update(cx, |v, cx| {
                    if let Some(m) = v.markdown[i].as_mut().filter(|m| m.building.as_ref().is_some_and(|(q, w, _)| q.ptr_eq(&Arc::downgrade(&layout.preview)) && *w == layout.width)) {
                        m.building = None;
                        m.layout = Some(Arc::new(layout));
                        m.line = usize::MAX; // placed at the reading line again
                        cx.notify();
                    }
                });
            });
            m.building = Some((weak, width, task));
        }
        let layout = m.layout.clone()?;
        let view = rows as f32 * line_h();
        if m.line != line {
            m.top = layout.y_of_line(line);
            m.line = line;
        }
        m.top = m.top.min(layout.height - view).max(0.0);
        // Textures for the images in view; the others' are released.
        let visible: Vec<usize> = layout.visible(m.top, view).iter().filter_map(|r| match r.kind { preview::RowKind::Image { block, .. } => Some(block), _ => None }).collect();
        m.textures.retain(|b, _| visible.contains(b));
        let mut shown = Vec::new();
        for b in visible {
            let Some(Ok(pixels)) = layout.preview.images.as_ref().and_then(|i| i.get(&b)) else { continue };
            match m.textures.get(&b) {
                Some((weak, texture)) if weak.upgrade().is_some_and(|q| Arc::ptr_eq(&q, pixels)) => shown.extend(texture.clone().map(|t| (b, t))),
                _ => {
                    let (pixels, weak) = (pixels.clone(), Arc::downgrade(pixels));
                    m.textures.insert(b, (weak.clone(), None));
                    cx.spawn(async move |this, cx| {
                        let texture = cx.background_executor().spawn(async move { lenz_gpui::image::texture((*pixels).clone()) }).await;
                        let _ = this.update(cx, |v, cx| {
                            if let Some(slot) = v.markdown[i].as_mut().and_then(|m| m.textures.get_mut(&b)).filter(|(w, _)| w.ptr_eq(&weak)) {
                                slot.1 = Some(texture);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
        }
        let selection = m.selection.map(|(a, h)| a.min(h)..a.max(h));
        let rail = m.rail;
        let copied = self.preview_copied.filter(|_| pane == self.session.state().focused_pane() && self.copied.is_some_and(|t| t.elapsed() < COPIED_SHOWN));
        Some((layout, m.top, shown, selection, copied, rail))
    }

    /// The preview's rows in view, for tests: each row's source line and text.
    pub fn preview_rows(&self) -> Vec<(usize, String)> {
        self.preview_rows_in(self.session.state().focused_pane())
    }

    /// Pane `pane`'s preview rows in view, for tests: each row's source line and text.
    pub fn preview_rows_in(&self, pane: u8) -> Vec<(usize, String)> {
        let Some((m, layout)) = self.markdown.get(pane as usize).and_then(|m| m.as_ref()).and_then(|m| Some((m, m.layout.as_ref()?))) else { return Vec::new() };
        let rows = self.panes.iter().find(|g| g.pane == pane).map_or(self.rows, |g| g.rows);
        let doc = &layout.preview.doc;
        layout.visible(m.top, rows as f32 * line_h()).iter().map(|r| (r.line, r.pieces.iter().map(|p| doc.text.get(p.range.clone()).unwrap_or_default()).collect::<Vec<_>>().join(" | "))).collect()
    }

    /// The width the preview is laid out for, for tests.
    pub fn preview_width(&self) -> Option<f32> {
        self.focused_markdown()?.layout.as_ref().map(|l| l.width)
    }

    /// The preview's scroll in pixels and image textures held, for tests.
    pub fn preview_state(&self) -> Option<(f32, usize)> {
        self.focused_markdown().map(|m| (m.top, m.textures.values().filter(|t| t.1.is_some()).count()))
    }

    /// Rows for the visible lines: display text, syntax colours and the selection in display offsets.
    pub fn visible_rows(&self) -> Vec<TextRow> {
        let state = self.session.state();
        state.active().map_or_else(Vec::new, |t| {
            let mut rows = self.tab_rows(t, self.rows).0;
            for row in &mut rows { row.number = display_number(row.number, state.relative_number_origin(t.id())); }
            rows
        })
    }

    /// The innermost breadcrumb of a pane, which takes the keys first.
    fn last_crumb(&self, pane: u8) -> Option<(u8, usize)> { self.crumb_hits.iter().filter(|h| h.pane == pane).filter_map(|h| h.crumb).max().map(|i| (pane, i)) }

    /// Rows for `tab`'s first `rows` visible lines.
    /// Lay out each breadcrumb bar (`(pane, x, y, width)`): crumbs and a `›` after each, right to left from the
    /// innermost; when they do not fit, folders and then outer declarations shrink to one "…" each run, keeping the
    /// file and the innermost declaration. Returns the hits and the cells to paint (a row's background first).
    fn layout_crumbs(&self, rows: &[(u8, f32, f32, f32)]) -> (Vec<CrumbHit>, Vec<CrumbCell>) {
        let state = self.session.state();
        let palette = state.palette();
        let ink = palette.ink(palette.bg);
        let (mut hits, mut cells) = (Vec::new(), Vec::new());
        for &(pane, x, y, w) in rows {
            cells.push(CrumbCell { x, y, w, text: String::new(), color: palette.dim, bg: Some(palette.bg) });
            let Some(bar) = state.breadcrumbs_for(pane) else { continue };
            let names: Vec<String> = bar.crumbs.iter().map(|c| c.name().to_string()).collect();
            let n = names.len();
            let width = |label: &str| self.ui.width(label, ui_scale(12.0), false) + ui_scale(8.0);
            let chevron = ui_scale(12.0);
            let note = if bar.large { "large file" } else { "" };
            let avail = w - ui_scale(14.0) - if note.is_empty() { 0.0 } else { width(note) };
            let kept = bar.fit(width, chevron, avail, self.crumb_focus.filter(|f| f.0 == pane).map(|f| f.1));
            let mut at = x + ui_scale(10.0);
            let mut gap = false;
            for i in 0..n {
                let (label, crumb) = if kept[i] {
                    gap = false;
                    (names[i].clone(), Some(i))
                } else if !gap {
                    gap = true;
                    ("…".to_string(), None)
                } else {
                    continue;
                };
                let lw = width(&label);
                #[cfg(feature = "ai")]
                let here = self.walk_focus.is_none();
                #[cfg(not(feature = "ai"))]
                let here = true;
                let focused = here && crumb.is_some() && self.crumb_focus == Some((pane, i));
                let color = if crumb == Some(n - 1) { ink.normal } else { ink.secondary };
                hits.push(CrumbHit { bounds: Bounds { origin: gpui::point(px(at), px(y)), size: gpui::size(px(lw), px(crumb_h())) }, pane, crumb, chevron: false, label: label.clone() });
                cells.push(CrumbCell { x: at, y, w: lw, text: label, color, bg: focused.then_some(palette.selected_bg) });
                at += lw;
                if let Some(i) = crumb {
                    hits.push(CrumbHit { bounds: Bounds { origin: gpui::point(px(at), px(y)), size: gpui::size(px(chevron), px(crumb_h())) }, pane, crumb: Some(i), chevron: true, label: "›".into() });
                }
                cells.push(CrumbCell { x: at, y, w: chevron, text: "›".into(), color: palette.dim, bg: None });
                at += chevron;
            }
            if !note.is_empty() {
                cells.push(CrumbCell { x: at, y, w: width(note), text: note.into(), color: palette.dim, bg: None });
            }
        }
        (hits, cells)
    }

    /// Follow crumb `i` of pane `pane`'s bar: a folder or file shows in the explorer, a declaration gets the caret.
    fn follow_crumb(&mut self, pane: u8, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.session.state().breadcrumbs_for(pane).and_then(|b| b.crumbs.get(i).cloned()) else { return };
        if pane != self.session.state().focused_pane() {
            self.dispatch(Command::FocusPane(pane), cx);
        }
        match c {
            code_core::session::Crumb::Folder { rel, .. } => self.show_in_tree(rel, cx),
            code_core::session::Crumb::File { .. } => self.run(CommandId::LocateFile, window, cx),
            code_core::session::Crumb::Decl { line, .. } => self.go_to(line, cx),
        }
    }

    /// Follow an entry of a crumb's list.
    fn follow_sibling(&mut self, target: code_core::session::SiblingTarget, cx: &mut Context<Self>) {
        match target {
            code_core::session::SiblingTarget::Line(line) => self.go_to(line, cx),
            code_core::session::SiblingTarget::Folder(rel) => self.show_in_tree(rel, cx),
            code_core::session::SiblingTarget::File(rel) => {
                if let Some(location) = code_core::archive::Location::from_uri(std::path::Path::new(rel.as_ref())) {
                    self.dispatch(Command::OpenArchiveEntry(location), cx);
                } else if let Some(path) = self.session.state().project().map(|p| p.root().join(&*rel)) {
                    self.open(path, cx);
                }
            }
        }
    }

    /// The caret to the start of source line `line` (history and unfolding as Go to Line).
    fn go_to(&mut self, line: usize, cx: &mut Context<Self>) {
        let line = u32::try_from(line + 1).unwrap_or(u32::MAX);
        self.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line, column: None }), cx);
    }

    /// A project folder or file opened and selected in the explorer, which takes the keys.
    fn show_in_tree(&mut self, rel: std::sync::Arc<str>, cx: &mut Context<Self>) {
        self.dispatch(Command::RevealInTree(rel.clone()), cx);
        self.tree_sel = Some(rel);
        self.tree_reveal = true;
        self.tree_shown = true;
        self.tree_focus = true;
        self.results_focus = false;
        cx.notify();
    }

    /// The entries of a crumb's list that hold `query` (any case).
    fn sibling_items(&self, pane: u8, crumb: usize, query: &str) -> Vec<code_core::session::Sibling> {
        let q = query.to_lowercase();
        self.session.state().siblings(pane, crumb).into_iter().filter(|s| s.label.to_lowercase().contains(&q)).collect()
    }

    fn source_row(&self, tab: &Tab, row: &code_core::layout::Row) -> Option<&source::Row> {
        let state = self.session.state();
        let view = state.presentation_view(tab.id())?;
        let tab = view.tab();
        self.source.drawn(tab.pane(), &view, row.line, state.wrap_cols(tab).map(|_| row.display.start))
    }

    fn ready_source_row(&self, tab: &Tab, row: &code_core::layout::Row) -> Option<&source::Row> {
        let state = self.session.state();
        let view = state.presentation_view(tab.id())?;
        let tab = view.tab();
        let g = self.panes.iter().find(|g| g.pane == tab.pane())?;
        let width = (f32::from(g.text.size.width) - g.gutter() - 16.0).max(1.0);
        let pan = tab.column() as f32 * self.char_w;
        if state.wrap_cols(tab).is_some() {
            self.source.get_wrapped(g.pane, &view, row.line, row.display.start, pan - row.indent as f32 * self.char_w, width).filter(|row| !row.pending())
        } else { self.source.get(g.pane, &view, row.line, pan, width).filter(|row| !row.pending()) }
    }

    fn source_parts(&self, tab: &Tab, logical: &code_core::layout::Row, row: &TextRow, window: &Window) -> Vec<(std::ops::Range<usize>, f32)> {
        let Some(native) = self.source_row(tab, logical) else { return Vec::new() };
        let indent = logical.indent;
        let offset = indent as f32 * self.char_w;
        let correction = tab.column() as f32 * self.char_w - (native.skip() + offset);
        let mut parts = Vec::new();
        if indent > 0 { parts.push((0..indent, correction)); }
        parts.extend(native.fragments.iter().map(|(r, x)| (r.start + indent..r.end + indent, x + offset + correction)));
        if row.text.len() > native.text.len() + indent {
            parts.push((native.text.len() + indent..row.text.len(), native.x_for(window, self.metrics(), native.text.len()).unwrap_or(0.0) + offset + correction));
        }
        if parts.is_empty() { parts.push((0..0, offset + correction)); }
        parts
    }

    fn prepare_source(&mut self, panes: &[PaneGeom], window: &mut Window) {
        use code_core::layout::Query;
        let font = self.font.clone();
        let metrics = metrics(&font);
        self.source.begin(metrics);
        for g in panes {
            if self.session.state().shown(g.pane).is_some_and(|t| self.session.state().csv(t.id()).is_some()) { continue; }
            let context = self.source.context(g.pane);
            if self.session.native_context(g.pane) != Some(context)
                && self.session.dispatch(Command::SetNativeContext { pane: g.pane, context }).repaint { window.request_animation_frame(); }
        }
        let mut commands = Vec::new();
        for g in panes {
            let state = self.session.state();
            let Some(tab) = state.presentation_shown(g.pane) else { continue };
            if state.csv(tab.id()).is_some() || g.rows == 0 || matches!(self.session.state().presentation_view(tab.id()).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) { continue; }
            let Some(view) = state.presentation_view(tab.id()) else { continue };
            if wanted_image(&view).is_some() || unshowable_image(&view).is_some() { continue; }
            let cols = state.wrap_cols(tab);
            let layout = view.layout_rows(g.rows, cols);
            let mut pending = layout.pending;
            let mut rows = layout.rows;
            let batch = self.session.projection(g.pane).cloned();
            if let Some(goal) = self.session.native_reveal(g.pane).cloned() {
                self.source.prioritize(&goal);
                let wrapped = if cols.is_some() {
                    match view.layout_position(goal.source, cols) {
                        Query::Ready(Some(position)) => match view.layout_row(position.line, position.row, cols) {
                            Query::Ready(Some(row)) => match view.layout_cursor(row.line, row.display.start, cols) {
                                Query::Ready(Some(cursor)) => Some((row, cursor)),
                                Query::Ready(None) => None,
                                Query::Pending(work) => { pending = Some(work); None },
                            },
                            Query::Ready(None) => None,
                            Query::Pending(work) => { pending = Some(work); None },
                        },
                        Query::Ready(None) => None,
                        Query::Pending(work) => { pending = Some(work); None },
                    }
                } else { None };
                if (cols.is_none() || wrapped.is_some())
                    && let Some(bounds) = self.source.reveal(&view, &goal, wrapped.as_ref().map(|(row, cursor)| (row, cursor.clone())), batch.as_deref(), window, metrics, self.char_w)
                    && let Some((cols, _)) = state.text_size(g.pane) {
                    commands.push(Command::MeasuredReveal { goal, cols, bounds });
                }
            }
            if state.sticky_scroll() {
                match view.layout_sticky(code_core::tabs::sticky_cap(g.rows), cols) {
                    Query::Ready(sticky) => for pinned in sticky.iter() {
                        match view.layout_row(pinned.line, 0, cols) {
                            Query::Ready(Some(row)) => rows.push(row),
                            Query::Ready(None) => {},
                            Query::Pending(work) => { pending = pending.or(Some(work)); },
                        }
                    },
                    Query::Pending(work) => { pending = pending.or(Some(work)); },
                }
            }
            let width = (f32::from(g.text.size.width) - g.gutter() - 16.0).max(1.0);
            for row in rows {
                if cols.is_some() {
                    let cursor = self.source.cursor(g.pane, &view, row.line, row.display.start);
                    let cursor = if cursor.is_some() { cursor } else {
                        match view.layout_cursor(row.line, row.display.start, cols) {
                            Query::Ready(cursor) => cursor,
                            Query::Pending(work) => { pending = pending.or(Some(work)); None },
                        }
                    };
                    if let Some(cursor) = cursor {
                        self.source.wrapped(g.pane, &view, cursor, row.display.clone(), row.complete.then(|| row.end_byte()), tab.column() as f32 * self.char_w - row.indent as f32 * self.char_w, width, batch.as_deref(), window, metrics);
                    }
                } else {
                    self.source.row(g.pane, &view, row.line, tab.column() as f32 * self.char_w, width, batch.as_deref(), window, metrics);
                }
            }
            if let Some(work) = pending { commands.push(Command::PrepareLayout { pane: g.pane, tab: tab.id(), work }); }
            if let Some(max) = self.native_max_scroll(g.pane, g.rows)
                && let Some(viewport) = self.session.native_viewport(g.pane) {
                commands.push(Command::ClampColumn { viewport, max: (max / self.char_w).ceil() as usize });
            }
        }
        commands.extend(self.source.finish());
        for command in commands {
            if self.session.dispatch(command).repaint { window.request_animation_frame(); }
        }
        self.sync_prompts();
    }

    #[allow(clippy::type_complexity)]
    fn projected_row(&self, tab: &Tab, r: &code_core::layout::Row, y: f32, sticky: bool) -> Option<(TextRow, Vec<(f32, std::ops::Range<usize>, u32, u8)>)> {
        let state = self.session.state();
        let view = state.presentation_view(tab.id())?;
        let tab = view.tab();
        let projected = self.source_row(tab, r)?;
        let range = view.snapshot().line_range(r.line)?;
        let palette = state.palette();
        let selection = (!sticky).then(|| tab.selection()).flatten();
        let transient = state.view(tab.id()).is_some_and(|base| base.snapshot().key() != view.snapshot().key());
        let occurrences = state.occurrences().filter(|_| !transient && !sticky && state.active().is_some_and(|a| a.id() == tab.id()));
        let (read, write) = (lenz_content::theme::mix(palette.bg, palette.accent, 0.18), lenz_content::theme::mix(palette.bg, palette.accent, 0.32));
        let mut fg: Vec<_> = projected.hints().into_iter().map(|r| (r, palette.num_fg)).collect();
        let mut decor = Vec::new();
        // Look up only the displayed bytes; a long source line never builds a full span list.
        let mut spans: Vec<(std::ops::Range<usize>, Option<lenz_content::highlight::Capture>, u8)> = Vec::new();
        for (at, c) in projected.text.char_indices() {
            let byte = projected.source_at(at)?;
            let (capture, mods) = view.style_at(r.line, byte.saturating_sub(range.start));
            if let Some((old, old_capture, old_mods)) = spans.last_mut()
                && *old_capture == capture && *old_mods == mods { old.end = at + c.len_utf8(); }
            else { spans.push((at..at + c.len_utf8(), capture, mods)); }
        }
        for (range, capture, mods) in spans {
            let color = capture.map_or(palette.fg, |capture| palette.syntax_color(capture));
            if capture.is_some() { fg.push((range.clone(), color)); }
            if mods != 0 { decor.push((y, range, color, mods)); }
        }
        if !sticky && self.input_state.capture.as_ref().is_some_and(|capture| capture.tab == tab.id())
            && let Some(marked) = self.marked_bytes() {
            let marked = projected.range(marked);
            if !marked.is_empty() { decor.push((y, marked, palette.accent, code_core::decor::MUTABLE)); }
        }
        // Diagnostics of exactly the version shown: errors and warnings in their colour, the rest dimmed.
        if !sticky && !transient && let Some(found) = state.diagnostics(tab.id()) {
            use code_core::semantics::diagnostics::Severity;
            for d in found.items.iter().filter(|d| d.range.start <= range.end && d.range.end >= range.start) {
                // An empty range marks the character it starts at (a short mark at a line's end).
                let shown = if d.range.is_empty() {
                    let Some(c) = projected.caret(d.range.start) else { continue };
                    c..c + projected.text.get(c..).and_then(|t| t.chars().next()).map_or(0, char::len_utf8)
                } else { projected.range(d.range.clone()) };
                if shown.is_empty() && !d.range.is_empty() { continue; }
                let color = match d.severity { Severity::Error => palette.error, Severity::Warning => palette.accent, Severity::Information | Severity::Hint => palette.dim };
                decor.push((y, shown, color, code_core::decor::PROBLEM));
            }
        }
        let selected_range = |sel: Selection| {
            let mut selected = projected.range(sel.range());
            if !sticky && r.last && projected.complete() && view.snapshot().line_ending_selected(r.line, sel.range()) {
                if selected.is_empty() { selected.start = projected.text.len(); }
                selected.end = projected.text.len() + 1;
            }
            selected
        };
        let selected = selection.map(selected_range).filter(|r| !r.is_empty());
        let show_caret = !self.session.state().terminal().focused() && (self.caret_shown || self.session.state().active().is_none_or(|active| active.id() != tab.id()));
        let caret = selection.filter(|_| show_caret).and_then(|sel| projected.caret(sel.head));
        // Every other selection, as the part this row shows (an empty one keeps its caret's place).
        let extra: Vec<_> = if sticky { Vec::new() } else {
            tab.selections().skip(1).filter_map(|sel| {
                let caret = (show_caret && sel.range().is_empty()).then(|| projected.caret(sel.head)).flatten();
                let range = if caret.is_some() { 0..0 } else { selected_range(sel) };
                (caret.is_some() || !range.is_empty()).then_some((range, caret))
            }).collect()
        };
        let mut bg: Vec<_> = occurrences.map_or_else(Vec::new, |o| o.ranges.iter().filter_map(|(r, w)| { let r = projected.range(r.clone()); (!r.is_empty()).then_some((r, if *w { write } else { read })) }).collect());
        // The host's mark (Lenz SQL's running statement) under everything else.
        if let Some(mark) = state.host_mark(tab).filter(|_| !transient).map(|m| projected.range(m)).filter(|m| !m.is_empty()) { bg.insert(0, (mark, palette.banner_bg)); }
        if !sticky { bg.extend(tab.find().map_or(&[][..], |f| f.in_line(r.line)).iter().filter_map(|(_, r)| { let r = projected.range(range.start + r.start..range.start + r.end); (!r.is_empty()).then_some((r, palette.found_bg)) })); }
        if !transient && self.session.state().comparison_changed_line(tab.id(), r.line) { bg.insert(0, (0..projected.text.len(), palette.block[2])); }
        let mut row = TextRow { y, number: if r.index == 0 { r.line as u32 + 1 } else { 0 }, text: projected.text.clone(), fg, bg, selected, caret, extra };
        if row.selected.as_ref().is_some_and(|r| r.end > row.text.len()) || row.extra.iter().any(|(r, _)| r.end > row.text.len()) {
            row.text.push(' '); // A selected line ending occupies one display cell without changing source bytes.
        }
        if let Some((fold, true)) = view.fold_at(r.line) && r.last && projected.complete() {
            let at = row.text.len();
            row.text.push_str(PLACEHOLDER);
            row.bg.push((at + 1..at + PLACEHOLDER.len() - 1, lenz_content::theme::mix(palette.bg, palette.num_fg, 0.25)));
            row.fg.push((at..at + PLACEHOLDER.len(), palette.num_fg));
            if fold.closes && let Some(last) = view.snapshot().line_range(fold.last as usize)
                && let Some(text) = view.line_window(fold.last as usize, last.start, 512) { row.text.push_str(text.text.trim()); }
            if selection.is_some_and(|s| s.range().start <= range.end && s.range().end > range.end) { row.selected = Some(row.selected.map_or(at, |r| r.start)..row.text.len()); }
        }
        if r.indent > 0 {
            let prefix = " ".repeat(r.indent);
            let offset = prefix.len();
            row.text.insert_str(0, &prefix);
            for (range, _) in &mut row.fg { range.start += offset; range.end += offset; }
            for (range, _) in &mut row.bg { range.start += offset; range.end += offset; }
            if let Some(range) = &mut row.selected { range.start += offset; range.end += offset; }
            if let Some(caret) = &mut row.caret { *caret += offset; }
            for (range, caret) in &mut row.extra {
                range.start += offset; range.end += offset;
                if let Some(caret) = caret { *caret += offset; }
            }
            for (_, range, _, _) in &mut decor { range.start += offset; range.end += offset; }
        }
        Some((row, decor))
    }

    #[allow(clippy::type_complexity)]
    fn sticky_rows(&self, tab: &Tab, max: usize) -> (Vec<(usize, TextRow)>, Vec<(f32, std::ops::Range<usize>, u32, u8)>) {
        use code_core::layout::Query;
        let state = self.session.state();
        let Some(view) = state.presentation_view(tab.id()) else { return Default::default() };
        let cols = state.wrap_cols(tab);
        let Query::Ready(sticky) = view.layout_sticky(max, cols) else { return Default::default() };
        let mut rows = Vec::new();
        let mut decor = Vec::new();
        for pinned in sticky.iter() {
            if let Query::Ready(Some(r)) = view.layout_row(pinned.line, 0, cols)
                && let Some((row, marks)) = self.projected_row(tab, &r, pinned.row as f32, true) {
                rows.push((pinned.line, row));
                decor.extend(marks);
            }
        }
        (rows, decor)
    }

    /// Current snapshot windows paired with authoritative logical rows.
    #[allow(clippy::type_complexity)]
    fn tab_rows(&self, tab: &Tab, rows: usize) -> (Vec<TextRow>, Vec<(f32, std::ops::Range<usize>, u32, u8)>) {
        if matches!(self.session.state().presentation_view(tab.id()).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending)) { return Default::default(); }
        let state = self.session.state();
        let Some(view) = state.presentation_view(tab.id()) else { return Default::default() };
        let mut out = Vec::new();
        let mut decor = Vec::new();
        for (i, r) in view.layout_rows(rows.max(1), state.wrap_cols(tab)).rows.iter().enumerate() {
            if let Some((row, marks)) = self.projected_row(tab, r, i as f32, false) {
                out.push(row);
                decor.extend(marks);
            }
        }
        (out, decor)
    }

    /// The active tab's image as a texture, when it shows one (a raster image, or an SVG not shown as source).
    /// The active tab's image texture, when it shows one (a raster image, or an SVG not shown as source). A new
    /// snapshot's texture is made on a background thread (a copy of its pixels in GPUI's order); until then
    /// nothing is drawn.
    fn shown_image(&mut self, pane: u8, cx: &mut Context<Self>) -> Option<(Arc<gpui::RenderImage>, (u32, u32))> {
        let i = pane as usize;
        let wanted = self.session.state().presentation_shown(pane).and_then(|tab| self.session.state().presentation_view(tab.id())).and_then(|view| wanted_image(&view));
        let Some(pixels) = wanted else {
            self.image[i] = None; // its texture's CPU pixels go too, not only its atlas entry
            return None;
        };
        if !self.image[i].as_ref().is_some_and(|s| s.pixels.upgrade().is_some_and(|p| Arc::ptr_eq(&p, &pixels))) {
            self.image[i] = Some(Shown { pixels: Arc::downgrade(&pixels), texture: None, size: pixels.dimensions() });
            let weak = Arc::downgrade(&pixels);
            cx.spawn(async move |this, cx| {
                let texture = cx.background_executor().spawn(async move { lenz_gpui::image::texture((*pixels).clone()) }).await;
                let _ = this.update(cx, |v, cx| {
                    // Only for the image still shown: a late texture for another one is dropped.
                    if let Some(s) = v.image[i].as_mut().filter(|s| s.pixels.ptr_eq(&weak)) {
                        s.texture = Some(texture);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.image[i].as_ref().and_then(|s| Some((s.texture.clone()?, s.size)))
    }

    /// Why the active raster image cannot be shown, when it cannot.
    pub fn unshowable_image(&self) -> Option<String> {
        self.session.state().active().and_then(|tab| self.session.state().presentation_view(tab.id())).and_then(|view| unshowable_image(&view))
    }

    /// The focused pane's image drawn now: its size in pixels, for tests.
    pub fn image_shown(&self) -> Option<(u32, u32)> {
        self.image[self.session.state().focused_pane() as usize].as_ref().filter(|s| s.texture.is_some() && !self.uploads.is_empty()).map(|s| s.size)
    }

    /// Full diagnostic status, retained for adapter checks and troubleshooting.
    pub fn status(&self) -> String { self.session.status_details() }

    /// The middle of the value drawn at the end of a line, from 0.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    #[cfg(all(feature = "test-support", feature = "ai"))]
    #[doc(hidden)]
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn value_for_test(&self, line: usize) -> Option<gpui::Point<Pixels>> { self.value_hits.iter().find(|(_, _, l)| *l == line).map(|(b, ..)| b.center()) }

    /// What the last frame wrote after its lines: the line, the text and its colour.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn inline_for_test(&self) -> Vec<(usize, String, u32)> { self.painted_inline.iter().map(|(_, a)| (a.line, a.text.clone(), a.color)).collect() }

    /// The status bar's cells as last laid out: the language server item, the message, the position and the SQL
    /// item (a host's status under a host).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn status_cells_for_test(&self) -> [String; 4] { [frame::Slot::Server, frame::Slot::Message, frame::Slot::Position, frame::Slot::Sql].map(|slot| self.status_item(slot).unwrap_or_default().1) }
    /// Where the status bar's message cell is laid out, in the view's own coordinates.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn status_message_for_test(&self) -> (Bounds<Pixels>, String) { self.status_item(frame::Slot::Message).unwrap_or_default() }
    /// Where the agents' panel is in the window, and the width of a column.
    #[cfg(all(feature = "test-support", feature = "ai"))]
    #[doc(hidden)]
    pub fn agent_panel_for_test(&self) -> Option<(Bounds<Pixels>, f32)> { Some((self.global(self.terminal_layout(code_core::terminal::Panel::Agents)?.bounds), self.char_w)) }
    /// Where the top bar's search field is painted, in the view's own coordinates.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn commands_button_for_test(&self) -> Option<Bounds<Pixels>> { self.commands_button() }
    /// The middle of button `i` of the question that is open, in the window's coordinates.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn details_button_for_test(&self, i: usize) -> Option<gpui::Point<Pixels>> {
        let Some(Modal::StatusDetails { kind, .. }) = &self.modal else { return None };
        self.modal_layout()?.details_buttons(self.pop_w(), &self.details_labels(*kind)).get(i).map(|b| self.global(*b).center())
    }

    /// Characters that fit across `width` pixels of text.
    /// A popup's cell, and how many fit in `width`.
    fn pop_w(&self) -> f32 { self.char_w * pop_scale() }
    /// The top of a popup `h` high that no button opened: near the window's top, as Search Everywhere; a taller one
    /// goes as far up as it needs.
    fn pop_top(&self, h: f32) -> f32 { (self.height * 0.12).min(72.0).min((self.height - h) / 2.0).max(0.0) }
    fn pop_columns(&self, width: f32) -> usize { ((width / self.pop_w()).floor() as usize).max(1) }
    fn columns(&self, width: f32) -> usize {
        ((width / self.char_w).floor() as usize).max(1)
    }

    /// The elastic message cell's displayed text (full content is in Status details).
    pub fn status_line(&self) -> String { self.status_item(frame::Slot::Message).unwrap_or_default().1 }
    #[cfg(feature = "test-support")]
    pub fn status_position(&self) -> StatusCell { self.status_item(frame::Slot::Position).unwrap_or_default() }
    /// For tests: the toolbar's branch selector.
    pub fn toolbar_branch(&self) -> Option<(f32, f32, String)> { self.nav_buttons().into_iter().find(|b| b.2 == CommandId::GitBranches).map(|b| (b.0, b.1, b.4)) }
    pub fn status_sql(&self) -> StatusCell { self.status_item(frame::Slot::Sql).unwrap_or_default() }
    /// For tests: the change-marker letters painted in the gutters, and the colour each was painted in.
    #[cfg(feature = "test-support")]
    pub fn marker_letters(&self) -> Vec<(char, u32)> { self.painted_markers.clone() }
    /// For tests: the test run controls painted in the gutters: pane, 0-based line, glyph and colour.
    #[cfg(feature = "test-support")]
    pub fn run_controls(&self) -> Vec<(u8, usize, char, u32)> { self.painted_runs.clone() }
    /// For tests: the window point in the middle of a pane's run control column, beside its text row `row` (from the
    /// top), for real clicks from a host's tests.
    #[cfg(feature = "test-support")]
    pub fn run_control_point(&self, pane: u8, row: usize) -> Option<(f32, f32)> {
        let g = self.panes.iter().find(|g| g.pane == pane && g.run > 0.0)?;
        let at = self.global(Bounds { origin: gpui::point(g.text.origin.x - px(g.ann + g.run / 2.0), g.text.origin.y + px(line_h() * (row as f32 + 0.5))), size: Default::default() });
        Some((f32::from(at.origin.x), f32::from(at.origin.y)))
    }
    /// For tests: the breakpoints and execution point painted: pane, 0-based line, glyph and colour.
    #[cfg(feature = "test-support")]
    pub fn debug_marks_painted(&self) -> Vec<(u8, usize, char, u32)> { self.painted_debug.clone() }
    /// For tests: the window point over a pane's line number on its text row `row` (right of the change bar).
    #[cfg(feature = "test-support")]
    pub fn line_number_point(&self, pane: u8, row: usize) -> Option<(f32, f32)> {
        let g = self.panes.iter().find(|g| g.pane == pane)?;
        let x = g.text.origin.x + px(self.pane_metrics(pane).num_w - fold_w() - self.char_w);
        let at = self.global(Bounds { origin: gpui::point(x, g.text.origin.y + px(line_h() * (row as f32 + 0.5))), size: Default::default() });
        Some((f32::from(at.origin.x), f32::from(at.origin.y)))
    }
    /// For tests: the line a click would add or remove a breakpoint on, under the pointer (its faint mark shows).
    #[cfg(feature = "test-support")]
    pub fn breakpoint_hovered(&self) -> Option<(u8, usize)> { self.breakpoint_hover }
    /// For tests: the window point over column `column` (ASCII, unscrolled) of a pane's text row `row`.
    #[cfg(feature = "test-support")]
    pub fn source_point(&self, pane: u8, row: usize, column: usize) -> Option<(f32, f32)> {
        let g = self.panes.iter().find(|g| g.pane == pane)?;
        let x = lenz_gpui::text_x(self.metrics(), f32::from(g.text.origin.x), 0.0) + (column as f32 + 0.5) * self.char_w;
        let at = self.global(Bounds { origin: gpui::point(px(x), g.text.origin.y + px(line_h() * (row as f32 + 0.5))), size: Default::default() });
        Some((f32::from(at.origin.x), f32::from(at.origin.y)))
    }
    /// For tests: the hierarchy markers painted in the gutters: pane and the line's arrows.
    #[cfg(feature = "test-support")]
    pub fn hierarchy_marks_painted(&self) -> Vec<(u8, code_core::index::Mark)> { self.painted_marks.clone() }
    /// For tests: the test run control's tooltip as last painted.
    #[cfg(feature = "test-support")]
    pub fn run_tooltip(&self) -> Option<String> { self.painted_run_tip.clone() }
    /// For tests: the browsed suggestion's documentation lines as last painted beside the completion list.
    #[cfg(feature = "test-support")]
    pub fn completion_documentation_lines(&self) -> Option<Vec<String>> { self.painted_completion_doc.clone() }
    /// For tests: the diagnostic underlines of the active tab's shown rows, as row text and colour, in row order.
    #[cfg(feature = "test-support")]
    pub fn problem_marks(&self) -> Vec<(String, u32)> {
        let state = self.session.state();
        let Some(tab) = state.active() else { return Vec::new() };
        let (rows, decor) = self.tab_rows(tab, self.rows.max(1));
        decor.into_iter().filter(|d| d.3 & code_core::decor::PROBLEM != 0)
            .filter_map(|(y, r, color, _)| Some((rows.iter().find(|row| row.y == y)?.text.get(r)?.to_owned(), color))).collect()
    }
    /// For adapter checks: the visible inline diagnostic labels, logical source lines and colours.
    #[cfg(feature = "test-support")]
    pub fn inline_problem_labels(&self) -> Vec<(usize, String, u32)> {
        self.painted_inline.iter().map(|(_, annotation)| (annotation.line, annotation.text.clone(), annotation.color)).collect()
    }

    /// The status bar's height: none in a window too short for it and the toolbar.
    fn status_h(&self) -> f32 {
        if self.host_tabs.is_none() && self.height >= status_h() + self.body_y() { status_h() } else { 0.0 }
    }

    /// Where the panes, the explorer and the results panel end: the status bar's top.
    fn body_bottom(&self) -> f32 {
        (self.height - self.status_h() - self.activity_height() - self.terminal_height()).max(0.0)
    }

    /// The modal's rows, each wrapped to the menu's width, with the index of the row each line belongs to.
    fn modal_shortcuts(&self) -> Vec<(usize, String)> {
        let ids: Vec<_> = match self.modal.as_ref() {
            Some(Modal::Commands { .. }) => self.session.command_menu_ids().enumerate().collect(),
            Some(Modal::LanguageServer { .. }) => self.server_rows().into_iter().enumerate().filter_map(|(row, r)| r.1.map(|id| (row, id))).collect(),
            Some(m @ (Modal::AppMenu { .. } | Modal::CommandGroup { .. })) => {
                let group = match m { Modal::CommandGroup { group, .. } => Some(*group), _ => None };
                self.session.menu(group).into_iter().enumerate().filter_map(|(row, r)| match r.target { MenuTarget::Run(id) => Some((row, id)), _ => None }).collect()
            }
            // Open Recent Project: each project's location, where a menu shows a shortcut.
            _ => Vec::new(),
        };
        ids.into_iter().filter_map(|(row, id)| self.key_hint(id).map(|key| (row, key))).collect()
    }

    pub fn modal_lines(&self) -> Vec<(usize, String, bool)> {
        if let Some(menu) = self.menu_parts() { return self.menu_lines(&menu); }
        let cols = self.pop_columns(self.modal_width() - 24.0);
        if let Some(Modal::Branches { query, .. }) = &self.modal {
            let mut lines = Vec::new();
            for (row, text) in [(0, format!("› {query}")), (1, self.branch_hint())] {
                lines.extend(wrap(&text, cols).into_iter().map(|line| (row, line, false)));
            }
            // One line per row, never wrapped: the mark and name on the left (cut in the middle when long), the detail
            // drawn on the right as a shortcut is.
            let state = self.session.state();
            let mut section = "";
            for (index, row) in state.branch_rows(query).into_iter().enumerate() {
                if row.section != section {
                    section = row.section;
                    if !section.is_empty() {
                        // a rule above every section but the first row's
                        if index > 0 { lines.push((usize::MAX, String::new(), true)); }
                        let heading = code_core::branches::section_heading(section, state.branch_section_len(section, query));
                        lines.push((usize::MAX, code_core::branches::middle_ellipsis(&heading, cols), true));
                    }
                }
                // one cell to spare: a branch mark draws wider than a cell in some fonts
                lines.push((index + FINDER_HEADER_ROWS, code_core::branches::fit_row(&row, cols.saturating_sub(1)).0, false));
            }
            return lines;
        }
        if let Some(Modal::ServerRuntime { path, .. }) = &self.modal {
            // As the branch list: the name on the left, its path right-aligned and dim (giving up its start).
            let mut lines = vec![(0, format!("› {path}"), false), (1, String::new(), false)];
            let model = self.session.state().server_runtime();
            for (i, (name, detail, _)) in model.map(|m| m.choices(path)).unwrap_or_default().into_iter().enumerate() {
                lines.push((i + FINDER_HEADER_ROWS, fit_runtime(&name, detail.as_deref().unwrap_or_default(), cols.saturating_sub(1)).0, false));
            }
            // The note under the runtimes, never selected (the full layout shows it in its footer instead).
            lines.extend(model.map(|m| wrap(&m.message, cols)).unwrap_or_default().into_iter().filter(|l| !l.trim().is_empty()).map(|line| (usize::MAX, line, true)));
            return lines;
        }
        let (prose, width) = (matches!(self.modal, Some(Modal::StatusDetails { kind, .. }) if kind != Details::Change), self.modal_width() - 32.0);
        self.modal_rows()
            .into_iter()
            .enumerate()
            .flat_map(|(i, (label, why))| {
                let text = match why { Some(why) => format!("{label} — {why}"), None => label };
                text.split('\n').flat_map(|line| if prose { self.wrap_prose(line, width) } else { wrap(line, cols) }).collect::<Vec<_>>().into_iter().map(move |l| (i, l, why.is_some()))
            })
            .collect()
    }

    /// `text` in lines no wider than `room` in a popup's font, broken at spaces; every character is kept, as [`wrap`] does.
    fn wrap_prose(&self, text: &str, room: f32) -> Vec<String> {
        let size = popup_metrics(&self.ui).font_size;
        let (mut lines, mut line, mut used) = (Vec::new(), String::new(), 0.0);
        for word in text.split_inclusive(' ') {
            let w = self.ui.width(word, size, false);
            if used + self.ui.width(word.trim_end(), size, false) > room && !line.is_empty() { lines.push(std::mem::take(&mut line)); used = 0.0; }
            // A word wider than the box (a long path) breaks by its letters.
            if w > room {
                let mut parts = wrap(word, self.pop_columns(room).max(1));
                line = parts.pop().unwrap_or_default();
                lines.append(&mut parts);
                used = self.ui.width(&line, size, false);
            } else { line.push_str(word); used += w; }
        }
        if !line.is_empty() || lines.is_empty() { lines.push(line); }
        lines
    }

    /// What an open command menu shows, worked out once for a layout: some 300 rows, each with its disabled reason.
    /// `None` when no menu is open.
    fn menu_parts(&self) -> Option<MenuParts> {
        let modal = self.modal.as_ref()?;
        if !matches!(modal, Modal::Commands { .. } | Modal::AppMenu { .. } | Modal::CommandGroup { .. } | Modal::LanguageServer { .. }) { return None; }
        let rows = self.modal_rows();
        let marks = rows.iter().enumerate().filter_map(|(row, (label, _))| code_core::chrome::toggle_split(label).1.map(|on| (row, on))).collect();
        let help = rows.get(modal.at()).and_then(|row| row.1);
        Some(MenuParts { shortcuts: self.modal_shortcuts(), marks, help, rows })
    }

    fn action_menu_help(&self) -> Option<&'static str> { self.menu_parts()?.help }

    fn menu_lines(&self, menu: &MenuParts) -> Vec<(usize, String, bool)> {
        let cols = self.pop_columns(self.modal_width() - 24.0);
        // A command menu draws a setting's state as a check mark in its own two-cell column.
        let cols = if menu.marks.is_empty() { cols } else { cols.saturating_sub(2).max(1) };
        let mut keys = menu.shortcuts.iter().peekable();
        menu.rows.iter().enumerate().flat_map(|(i, (label, why))| {
            let key = keys.next_if(|(row, _)| *row == i).map(|(_, key)| lenz_content::wrap::width(key) + 3).filter(|w| *w < cols / 2);
            let cols = key.map_or(cols, |w| cols.saturating_sub(w).max(1));
            code_core::chrome::toggle_split(label).0.split('\n').flat_map(|line| wrap(line, cols)).map(|line| (i, line, why.is_some())).collect::<Vec<_>>()
        }).collect()
    }

    fn modal_width(&self) -> f32 {
        if matches!(self.modal, Some(Modal::AppMenu { .. })) {
            menu_width(self.width).min(24.0 + ui_scale(20.0) + 24.0 * self.pop_w())
        } else if matches!(self.modal, Some(Modal::Themes { .. } | Modal::StatusDetails { .. } | Modal::LanguageServer { .. })) {
            (self.width - 16.0).clamp(0.0, 600.0 * pop_scale())
        } else if matches!(self.modal, Some(Modal::Branches { .. })) {
            // room for a branch's name and its upstream or folder side by side
            (self.width - 32.0).clamp(0.0, 680.0 * pop_scale())
        } else { menu_width(self.width) }
    }

    /// Clamp the popup viewport, revealing a selection only after keyboard or pointer navigation.
    fn modal_first(&self, at: usize, selected: std::ops::Range<usize>, len: usize, visible: usize) -> usize {
        let identity = self.modal.as_ref().map(|m| (std::mem::discriminant(m), at));
        let previous = self.modal_seen.replace(identity);
        let same_kind = previous.zip(identity).is_some_and(|(old, new)| old.0 == new.0);
        let mut first = if same_kind { self.modal_scroll.get() } else { self.modal_wheel.set(0.0); 0 };
        if previous != identity {
            if selected.start < first { first = selected.start; }
            else if selected.end > first + visible { first = selected.end.saturating_sub(visible); }
        }
        first = first.min(len.saturating_sub(visible.max(1)));
        self.modal_scroll.set(first);
        first
    }

    fn scroll_modal(&mut self, delta: f32, max: usize) {
        let before = self.modal_scroll.get();
        let accumulated = self.modal_wheel.get() + delta;
        let steps = accumulated.trunc() as isize;
        self.modal_wheel.set(accumulated - steps as f32);
        self.modal_scroll.set(self.modal_scroll.get().saturating_add_signed(steps).min(max));
        if before != self.modal_scroll.get() && matches!(self.modal, Some(Modal::Branches { .. })) { self.branch_hits_valid = false; }
    }

    /// The open modal's box and wrapped lines. Paint and hit testing share the independent viewport.
    fn modal_layout(&self) -> Option<ModalLayout> {
        if self.modal.as_ref().is_some_and(Modal::is_form) { return None; }
        let at = self.modal.as_ref().filter(|m| !matches!(m, Modal::Context { .. } | Modal::Navigation { .. } | Modal::Search { .. } | Modal::RunDialog { .. } | Modal::Evaluate { .. } | Modal::Tools { .. }))?.at();
        let menu = self.menu_parts();
        let mut lines = menu.as_ref().map_or_else(|| self.modal_lines(), |menu| self.menu_lines(menu));
        let at = at.min(lines.last().map_or(0, |r| r.0));
        let mw = self.modal_width();
        if let Some(Modal::StatusDetails { title, kind, .. }) = &self.modal {
            lines.retain(|(row, ..)| *row != 0);
            let heading = Some((*title).to_string());
            let body_top = pop_h() + 28.0;
            let cap = (self.height - 16.0).clamp(0.0, 600.0);
            let (_, button_h) = ModalLayout::button_grid(mw, self.pop_w(), &self.details_labels(*kind), (cap - body_top - pop_h() - 24.0).max(0.0));
            let footer_h = button_h + 24.0;
            let natural = body_top + lines.len().max(1) as f32 * pop_h() + footer_h;
            let h = natural.min(cap);
            let visible = (((h - body_top - footer_h).max(0.0) / pop_h()).floor() as usize).min(lines.len());
            let first = self.modal_scroll.get().min(lines.len().saturating_sub(visible));
            self.modal_scroll.set(first);
            let bounds = Bounds { origin: gpui::point(px((self.width - mw) / 2.0), px(self.pop_top(h))), size: gpui::size(px(mw), px(h)) };
            return Some(ModalLayout { bounds, lines, first, visible, at, footer: Vec::new(), heading, query: None, body_top, row_h: pop_h(), shortcuts: Vec::new(), marks: Vec::new() });
        }
        if let Some(Modal::Branches { query, .. } | Modal::ScratchFiles { query, .. }) = &self.modal {
            let scratch = matches!(self.modal, Some(Modal::ScratchFiles { .. }));
            let heading = if scratch { "Scratch Files".into() } else { self.session.state().branches().map(|b| b.heading().to_string()).unwrap_or_else(|| "Branches".into()) };
            lines.retain(|(row, ..)| *row >= FINDER_HEADER_ROWS);
            if lines.is_empty() { lines.push((usize::MAX, "No matching branches".into(), true)); }
            let body_top = 2.0 * pop_h() + 40.0;
            let cap = (self.height - 16.0).clamp(0.0, if scratch { 540.0 } else { 720.0 });
            let cols = self.pop_columns(mw - 24.0);
            let branch_rows = if scratch { Vec::new() } else { self.session.state().branch_rows(query) };
            // A name cut short on its row reads in full here while it is highlighted.
            let full = branch_rows.get(at.saturating_sub(FINDER_HEADER_ROWS)).filter(|r| code_core::branches::fit_row(r, cols.saturating_sub(1)).0 != code_core::branches::row_text(r))
                .map(|r| if r.detail.is_empty() { r.label.clone() } else { format!("{}  ·  {}", r.label, r.detail) });
            let hint = if scratch { "Enter: open · Esc: close" } else { match self.session.state().branches() {
                _ if full.is_some() => full.as_deref().unwrap_or_default(),
                Some(b) if b.state_text().is_some() => b.state_text().unwrap_or_default(),
                Some(b) if b.worktrees_only || b.revisions_only => "Enter: compare · Alt+Enter: actions · Esc: close",
                _ => "Enter: checkout/open · Alt+Enter: actions · Esc: close",
            } };
            let available = ((cap - body_top - 20.0).max(0.0) / pop_h()).floor() as usize;
            let footer_cap = available.saturating_sub(1).min(3);
            let mut footer = wrap(hint, self.pop_columns(mw - 24.0));
            if footer.len() > footer_cap {
                footer.truncate(footer_cap);
                if let Some(last) = footer.last_mut() { last.pop(); last.push('…'); }
            }
            let visible = available.saturating_sub(footer.len()).min(lines.len());
            let start = lines.iter().position(|(i, _, _)| *i == at).unwrap_or(0);
            let end = lines.iter().rposition(|(i, _, _)| *i == at).map_or(0, |i| i + 1);
            let first = self.modal_first(at, start..end, lines.len(), visible);
            let h = (body_top + (visible + footer.len()) as f32 * pop_h() + 20.0).min(cap);
            // The branch list drops from its button; choosing a branch to compare with has none.
            let choosing = self.session.state().branches().is_some_and(|b| b.worktrees_only || b.revisions_only);
            let button = if scratch || choosing { None } else { self.toolbar_branch() };
            let (x, y) = match button {
                Some((left, ..)) => (left.min(self.width - mw - 8.0).max(0.0), (self.bar_h() - ui_scale(4.0)).min(self.height - h - 8.0).max(0.0)),
                None => ((self.width - mw) / 2.0, self.pop_top(h)),
            };
            let bounds = Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(mw), px(h)) };
            // Each branch row's detail, right-aligned and dim on its line as a menu's shortcut is.
            let shortcuts = branch_rows.iter().enumerate().filter_map(|(i, r)| { let detail = code_core::branches::fit_row(r, cols.saturating_sub(1)).1; (!detail.is_empty()).then_some((i + FINDER_HEADER_ROWS, detail)) }).collect();
            return Some(ModalLayout { bounds, lines, first, visible, at, footer, heading: Some(heading), query: Some(query.clone()), body_top, row_h: pop_h(), shortcuts, marks: Vec::new() });
        }
        // A window too short for the heading, the field and three runtimes keeps the compact list below.
        if let Some(Modal::ServerRuntime { path, .. }) = &self.modal
            && ((self.height - 16.0).clamp(0.0, 540.0) - 2.0 * pop_h() - 60.0) / pop_h() >= 3.0
        {
            let model = self.session.state().server_runtime();
            let heading = model.map_or_else(|| "Language server runtime".to_owned(), |m| m.title());
            lines.retain(|(row, ..)| (FINDER_HEADER_ROWS..usize::MAX).contains(row));
            let body_top = 2.0 * pop_h() + 40.0;
            let cap = (self.height - 16.0).clamp(0.0, 540.0);
            let cols = self.pop_columns(mw - 24.0);
            let choices = model.map(|m| m.choices(path)).unwrap_or_default();
            let fit = |(name, detail, _): &(String, Option<String>, Option<std::path::PathBuf>)| fit_runtime(name, detail.as_deref().unwrap_or_default(), cols.saturating_sub(1));
            // The model's note (searching, none found, an error) first; else the highlighted runtime's executable.
            let chosen = choices.get(at.saturating_sub(FINDER_HEADER_ROWS)).and_then(|(_, _, path)| path.as_ref())
                .map(|p| code_core::branches::middle_ellipsis(&code_core::semantics::runtime::shown_path(p), cols));
            let hint = match model.map(|m| m.message.as_str()).filter(|m| !m.is_empty()) {
                Some(message) => message.to_owned(),
                None => format!("{}Enter: use and restart · Esc: close", chosen.map_or(String::new(), |p| format!("{p}\n"))),
            };
            let available = ((cap - body_top - 20.0).max(0.0) / pop_h()).floor() as usize;
            let footer_cap = available.saturating_sub(1).min(3);
            let mut footer: Vec<String> = hint.lines().flat_map(|line| wrap(line, cols)).collect();
            if footer.len() > footer_cap {
                footer.truncate(footer_cap);
                if let Some(last) = footer.last_mut() { last.pop(); last.push('…'); }
            }
            let visible = available.saturating_sub(footer.len()).min(lines.len());
            let start = lines.iter().position(|(i, _, _)| *i == at).unwrap_or(0);
            let end = lines.iter().rposition(|(i, _, _)| *i == at).map_or(0, |i| i + 1);
            let first = self.modal_first(at, start..end, lines.len(), visible);
            let h = (body_top + (visible + footer.len()) as f32 * pop_h() + 20.0).min(cap);
            let bounds = Bounds { origin: gpui::point(px((self.width - mw) / 2.0), px(self.pop_top(h))), size: gpui::size(px(mw), px(h)) };
            let shortcuts = choices.iter().enumerate().filter_map(|(i, c)| { let detail = fit(c).1; (!detail.is_empty()).then_some((i + FINDER_HEADER_ROWS, detail)) }).collect();
            return Some(ModalLayout { bounds, lines, first, visible, at, footer, heading: Some(heading), query: Some(path.clone()), body_top, row_h: pop_h(), shortcuts, marks: Vec::new() });
        }
        if let Some(Modal::Recent { query, .. }) = &self.modal {
            let footer = wrap(&code_core::start::recent_hint(self.session.primary_modifier()), self.pop_columns(mw - 24.0));
            lines.retain(|(row, ..)| *row >= FINDER_HEADER_ROWS);
            let body_top = 2.0 * pop_h() + 40.0;
            let cap = (self.height - 16.0).clamp(0.0, 600.0);
            let visible = (((cap - body_top - (footer.len() as f32 * pop_h() + 20.0)).max(0.0) / pop_h()).floor() as usize).min(lines.len());
            let start = lines.iter().position(|(i, _, _)| *i == at).unwrap_or(0);
            let end = lines.iter().rposition(|(i, _, _)| *i == at).map_or(0, |i| i + 1);
            let first = self.modal_first(at, start..end, lines.len(), visible);
            let h = (body_top + (visible + footer.len()) as f32 * pop_h() + 20.0).min(cap);
            let bounds = Bounds { origin: gpui::point(px((self.width - mw) / 2.0), px(self.pop_top(h))), size: gpui::size(px(mw), px(h)) };
            let shortcuts = self.modal_shortcuts();
            return Some(ModalLayout { bounds, lines, first, visible, at, footer, heading: Some("Open Recent Project".into()), query: Some(query.clone()), body_top, row_h: pop_h(), shortcuts, marks: Vec::new() });
        }
        if matches!(self.modal, Some(Modal::Themes { .. })) {
            let h = (self.height - 16.0).clamp(0.0, 400.0);
            let visible = (((h - 8.0).max(0.0) / pop_h()).floor() as usize).min(lines.len());
            let start = lines.iter().position(|(i, _, _)| *i == at).unwrap_or(0);
            let end = lines.iter().rposition(|(i, _, _)| *i == at).map_or(0, |i| i + 1);
            let first = self.modal_first(at, start..end, lines.len(), visible);
            let bounds = Bounds { origin: gpui::point(px((self.width - mw) / 2.0), px(self.pop_top(h))), size: gpui::size(px(mw), px(h)) };
            return Some(ModalLayout { bounds, lines, first, visible, at, footer: Vec::new(), heading: None, query: None, body_top: 4.0, row_h: pop_h(), shortcuts: Vec::new(), marks: Vec::new() });
        }
        let heading = if matches!(self.modal, Some(Modal::LanguageServer { .. })) {
            // Each section under its heading, a rule above it: a heading must not read as one more command.
            for (row, title) in self.session.language_server_headings().into_iter().rev() {
                if let Some(at) = lines.iter().position(|r| r.0 == row) {
                    lines.insert(at, (usize::MAX, title.into(), true));
                    lines.insert(at, (usize::MAX, String::new(), true));
                }
            }
            Some("Language Server".to_string())
        } else {
            if matches!(self.modal, Some(Modal::Commands { .. })) {
                // Each group under its menu path, a rule above every group but the first.
                let mut group = None;
                for (row, id) in self.session.command_menu_ids().enumerate() {
                    if group.replace(id.group()) == Some(id.group()) { continue; }
                    let Some(at) = lines.iter().position(|r| r.0 == row) else { continue };
                    lines.insert(at, (usize::MAX, id.group().path(), true));
                    if row > 0 { lines.insert(at, (usize::MAX, String::new(), true)); }
                }
            }
            None
        };
        let body_top = if heading.is_some() { pop_h() + 28.0 } else { 4.0 };
        let top = if matches!(self.modal, Some(Modal::AppMenu { .. } | Modal::CommandGroup { .. })) { (self.bar_h() - ui_scale(4.0)).max(0.0).min((self.height - 16.0).max(0.0)) } else { 8.0 };
        let row_h = ui_scale(26.0);
        let capacity = ((self.height - top - body_top - 4.0) / row_h).floor().max(0.0) as usize;
        let MenuParts { shortcuts, marks, help, .. } = menu.unwrap_or_default();
        let footer = help.map(|help| wrap(help, self.pop_columns(mw - 24.0)).into_iter().take((capacity / 2).min(4)).collect::<Vec<_>>()).unwrap_or_default();
        let visible = capacity.saturating_sub(footer.len()).min(lines.len());
        let start = lines.iter().position(|(i, _, _)| *i == at).unwrap_or(0);
        let end = lines.iter().rposition(|(i, _, _)| *i == at).map_or(0, |i| i + 1);
        let first = self.modal_first(at, start..end, lines.len(), visible);
        let bounds = Bounds { origin: gpui::point(px(if matches!(self.modal, Some(Modal::AppMenu { .. } | Modal::CommandGroup { .. })) { 4.0_f32.min((self.width - mw).max(0.0)) } else { (self.width - mw) / 2.0 }), px(top)), size: gpui::size(px(mw), px(((visible + footer.len()) as f32 * row_h + body_top + 4.0).min((self.height - top).max(0.0)))) };
        Some(ModalLayout { bounds, lines, first, visible, at, footer, heading, query: None, body_top, row_h, shortcuts, marks })
    }

    /// The key chooser's rows after its prompt: the bookmarks that have a key (each label starts with it).
    fn keyed_bookmarks(&self) -> Vec<code_core::session::PlaceRow> {
        self.session.state().place_rows(PlaceList::Bookmarks, "").into_iter().filter(|r| !r.label.starts_with('·')).collect()
    }

    fn server_rows(&self) -> Vec<(String, Option<CommandId>)> {
        let copied = self.copied.is_some_and(|t| t.elapsed() < COPIED_SHOWN);
        self.session.language_server_rows().into_iter()
            .map(|(label, id)| if copied && id == Some(CommandId::CopyServerDetails) { ("Copied".into(), id) } else { (label, id) })
            .collect()
    }

    fn branch_hint(&self) -> String {
        match self.session.state().branches() {
            None => String::new(),
            Some(b) => match b.state_text() {
                Some(state) => format!("{} — {state}", b.heading()),
                None if b.worktrees_only => format!("{} — type to filter; Enter compares with the working tree, Alt+Enter more, Escape closes", b.heading()),
                None if b.revisions_only => format!("{} — type to filter or a revision; Enter compares with the working tree, Escape closes", b.heading()),
                None => format!("{} — type to filter; Enter checks out (or opens a worktree), Alt+Enter more, Escape closes", b.heading()),
            },
        }
    }

    /// The modal's rows: label and disabled reason. Search headers precede their result rows.
    pub fn modal_rows(&self) -> Vec<(String, Option<&'static str>)> {
        match &self.modal {
            Some(Modal::OpenPath { kind, input, error }) => vec![(kind.title().into(), None), (input.text().into(), None), (error.clone().unwrap_or_default(), None)],
            Some(Modal::StatusDetails { title, text, .. }) => std::iter::once((title.to_string(), None)).chain(text.lines().map(|line| (line.to_owned(), None))).collect(),
            Some(Modal::Navigation { .. }) => self.navigation_rows(),
            Some(Modal::ServerRuntime { path, .. }) => {
                let model = self.session.state().server_runtime();
                let mut rows = vec![(format!("{} › {path}", model.map_or("Server runtime executable / install folder", |m| m.kind.input_label())), None), (String::new(), None)];
                if let Some(model) = model {
                    rows.extend(model.choices(path).into_iter().map(|(name, _, _)| (name, self.session.disabled(CommandId::ServerRuntime))));
                }
                rows
            }
            Some(Modal::LanguageServer { .. }) => self.server_rows().into_iter().map(|(text, action)| (text, action.and_then(|id| self.session.disabled(id)))).collect(),
            Some(Modal::AppMenu { .. }) => self.session.menu(None).into_iter().map(|r| (r.label, r.disabled)).collect(),
            Some(Modal::CommandGroup { group, .. }) => self.session.menu(Some(*group)).into_iter().map(|r| (r.label, r.disabled)).collect(),
            Some(Modal::Commands { .. }) => self.session.command_menu().into_iter().map(|a| (code_core::chrome::toggle_text(a.label, a.on), a.disabled)).collect(),
            Some(Modal::Context { entries, .. }) => entries
                .iter()
                .map(|e| match e {
                    MenuEntry::Command(id) => (id.label().to_string(), self.session.disabled(*id)),
                    e => (e.label().unwrap_or("—").to_string(), None),
                })
                .collect(),
            Some(Modal::Themes { ids, .. }) => [
                ("Theme · ↑/↓ choose · Enter select · Esc close".to_string(), None),
                (format!("Current: {}", self.session.theme_source()), None),
            ].into_iter().chain(ids.iter().map(|(_, label)| (label.clone(), None))).collect(),
            Some(Modal::ScratchFiles { files, query, .. }) => {
                let mut rows = vec![(format!("› {query}"), None), ("Personal scratch files — type to filter · Enter open · Escape close".into(), None)];
                if files.is_empty() { rows.push(("No scratch files yet — New Scratch File… creates one".into(), Some("No files"))); }
                else {
                    rows.extend(save_as::matching_scratch_files(files, query).map(|p| (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), None)));
                    if rows.len() == FINDER_HEADER_ROWS { rows.push(("No matching scratch files".into(), Some("No matches"))); }
                }
                rows
            },
            Some(Modal::Recent { query, .. }) => {
                let mut rows = vec![(format!("› {query}"), None), (code_core::start::recent_hint(self.session.primary_modifier()), None)];
                let found = self.recent_projects(query);
                if found.is_empty() { rows.push((if self.session.state().recent().is_empty() { "No recent projects yet: Open Folder… adds one" } else { "No recent project matches" }.to_string(), Some("No match"))); }
                // Each project on three lines: its name, then (marked for their icons) its path and its git branch.
                let home = code_core::start::home();
                rows.extend(found.into_iter().map(|r| {
                    let path = code_core::start::tilde(&r.path, home.as_deref());
                    let branch = r.branch.map(|b| format!("\n{RECENT_BRANCH}{b}")).unwrap_or_default();
                    (format!("{}\n{RECENT_PATH}{path}{branch}", r.name), None)
                }));
                rows
            }
            Some(Modal::RunDialog { .. } | Modal::Evaluate { .. } | Modal::Tools { .. }) => Vec::new(),
            Some(Modal::Keymap { capture, .. }) => {
                let hint = if *capture {
                    "Press the new shortcut (Esc cancels); its command keeps its menu entry either way".to_string()
                } else {
                    format!("Keymap: {} · Enter rebinds the selected command · Delete restores its preset key · Esc closes", self.session.keymap().preset().label())
                };
                std::iter::once((hint, None))
                    .chain(self.session.keymap().rows().into_iter().map(|r| {
                        let note = r.note.map_or_else(String::new, |note| format!(" ({note})"));
                        (format!("{} — {}{note}", r.label, r.chords), None)
                    }))
                    .collect()
            }
            Some(Modal::Declarations { query, semantic: false }) => {
                let tab = if self.session.disabled(CommandId::Symbols).is_none() { "; Tab: language server symbols" } else { "" };
                vec![(format!("› {query}"), None), (format!("Find declarations by name (syntactic candidates) — results below; Enter to browse them{tab}"), None)]
            }
            Some(Modal::Declarations { query, semantic: true }) => {
                vec![(format!("› {query}"), None), ("Find symbols (language server) — results below; Enter to browse them; Tab: syntactic declarations".to_string(), None)]
            }
            Some(Modal::SqlMetadata { path }) => vec![(format!("› {path}"), None), (self.session.sql_metadata_prompt().into(), None)],
            Some(Modal::MavenProfiles { path }) => vec![(format!("› {path}"), None), (self.session.maven_profiles_prompt(), None)],
            Some(Modal::Root { path }) => {
                vec![(format!("› {path}"), None), ("Workspace root for this file's language server — Enter; empty uses its own discovery".to_string(), None)]
            }
            Some(Modal::GoTo { input, error }) => {
                let hint = error.clone().unwrap_or_else(|| "Go to line or line:column — Enter".to_string());
                vec![(format!("› {input}"), None), (hint, None)]
            }
            Some(Modal::Search { query, project: false, .. }) => {
                vec![(format!("› {query}"), None), ("Search this file for this text (literal, any case) — Enter".to_string(), None)]
            }
            Some(Modal::Search { query, files, .. }) => {
                let files = if files.is_empty() { "all files".to_string() } else { files.clone() };
                let o = self.session.find_options();
                let marks: Vec<String> = [(o.case, "Aa"), (o.word, "W"), (o.regex, ".*")].into_iter().map(|(on, m)| if on { format!("[{m}]") } else { m.to_string() }).collect();
                let hint = match self.session.search_refusal(query) {
                    Some(e) => format!("{e} — fix the expression to search"),
                    None => "Search the project for this text — Enter; Tab: which files, e.g. *.rs, src/, !*.test.ts".to_string(),
                };
                vec![
                    (format!("Text  › {query}"), None),
                    (format!("Files › {files}"), None),
                    (format!("Options: {} — Alt+C match case, Alt+W whole word, Alt+R regular expression", marks.join(" ")), None),
                    (hint, None),
                ]
            }
            Some(Modal::Siblings { pane, crumb, query, .. }) => {
                let mut rows = vec![(format!("› {query}"), None), ("Type to filter — Enter goes there, Escape back".to_string(), None)];
                rows.extend(self.sibling_items(*pane, *crumb, query).into_iter().map(|s| (if s.dir { format!("{}/", s.label) } else { s.label }, None)));
                rows
            }
            Some(Modal::Branches { query, .. }) => {
                let mut rows = vec![(format!("› {query}"), None), (self.branch_hint(), None)];
                rows.extend(self.session.state().branch_rows(query).into_iter().map(|r| (code_core::branches::row_text(&r), None)));
                rows
            }
            Some(Modal::BranchMenu { target, label, .. }) => {
                let mut rows = vec![(format!("‹ {label} — Escape back"), None)];
                rows.extend(self.session.branch_actions(target).into_iter().map(|(l, _)| (l.to_string(), None)));
                rows
            }
            Some(Modal::NewBranch { from, name, checkout, error }) => {
                let start = from.as_deref().map_or("HEAD", code_core::branches::short_ref);
                let hint = error.clone().unwrap_or_else(|| format!("New branch from {start} — Enter; Tab: check it out or not"));
                vec![(format!("› {name}"), None), (format!("[{}] Check out the new branch", if *checkout { "x" } else { " " }), None), (hint, None)]
            }
            Some(Modal::SaveAs { input, selected, error, .. }) => {
                vec![(format!("› {input}{}", if *selected { "  (selected)" } else { "" }), None),
                    (error.clone().unwrap_or_else(|| "Save As — type a path; Enter saves, Escape cancels; Ctrl+A selects all".into()), None)]
            }
            Some(Modal::WorkspaceInput { rename, input, error, .. }) => vec![(format!("› {input}"), None), (error.clone().unwrap_or_else(|| if *rename { "Rename Symbol — Enter previews the new name; Esc cancels".into() } else { "Replace in Project — Enter previews; empty deletes matches; Esc cancels".into() }), None)],
            Some(Modal::CreateTest { input, selected, error }) => {
                vec![(format!("› {input}{}", if *selected { "  (selected)" } else { "" }), None),
                    (error.clone().unwrap_or_else(|| "Create Test — edit the path; Enter creates, Escape cancels; Ctrl+A selects all".into()), None)]
            }
            Some(Modal::RenameTerminal { input, selected, error, .. }) => {
                vec![(format!("› {input}{}", if *selected { "  (selected)" } else { "" }), None),
                    (error.clone().unwrap_or_else(|| "Rename terminal tab — Enter renames, Escape cancels; Ctrl+A selects all".into()), None)]
            }
            Some(Modal::NewScratch { query, .. }) => {
                let mut rows = vec![(format!("› {query}"), None), ("New Scratch File — type to filter; Enter creates the next scratch_N file in the personal scratch folder, Escape cancels".to_string(), None)];
                rows.extend(code_core::scratch::matching(query).into_iter().map(|i| {
                    let kind = &code_core::scratch::KINDS[i];
                    (format!("{}  .{}", kind.label, kind.extension), None)
                }));
                rows
            }
            Some(Modal::Create { kind, dir, name, error }) => {
                let where_ = if dir.is_empty() { "the project root" } else { dir.as_str() };
                let hint = error.clone().unwrap_or_else(|| format!("{} in {where_} — Enter creates, Escape cancels", kind.label()));
                vec![(format!("› {name}"), None), (hint, None)]
            }
            Some(Modal::PasteEntry { request, name, selected, error }) => {
                let folder = if request.folder().is_empty() { "the project root" } else { request.folder() };
                vec![(format!("› {name}{}", if *selected { "  (selected)" } else { "" }), None),
                    (error.clone().unwrap_or_else(|| format!("Paste {} in {folder} — saved contents; Enter copies, Escape cancels; Ctrl+A selects name", request.source().display())), None)]
            }
            Some(Modal::ConfirmDelete { removal, from, error }) => {
                let hint = match error {
                    Some(why) => format!("{why} — Escape closes"),
                    None => format!("Enter: {} — Escape cancels", removal.label()),
                };
                vec![(self.session.delete_prompt(*removal, from), None), (hint, None)]
            }
            Some(Modal::Relocate { kind, from, input, error }) => {
                let hint = error.clone().unwrap_or_else(|| format!("{} {from}: type {} — Enter, Escape cancels. References in other files are not changed.", kind.label(), kind.asks()));
                vec![(format!("› {input}"), None), (hint, None)]
            }
            Some(Modal::Revision { input, error }) => {
                let hint = error.clone().unwrap_or_else(|| "Checkout tag or revision (a tag, branch, commit id or HEAD~2) — Enter".to_string());
                vec![(format!("› {input}"), None), (hint, None)]
            }
            Some(Modal::Places { list, query, .. }) => {
                let hint = match list {
                    PlaceList::Bookmarks => "Bookmarks — type to filter; Enter goes there, F6 removes, Escape back",
                    PlaceList::RecentFiles => "Recent files — type to filter; Enter opens, F6 forgets, Escape back",
                    PlaceList::RecentLocations => "Recent locations — type to filter; Enter goes there, F6 forgets, Escape back",
                };
                let mut rows = vec![(format!("› {query}"), None), (hint.to_string(), None)];
                rows.extend(self.session.state().place_rows(*list, query).into_iter().map(|r| {
                    let missing = if r.missing { "  (missing)" } else { "" };
                    let text = if r.detail.is_empty() { format!("{}{missing}", r.label) } else { format!("{} — {}{missing}", r.label, r.detail) };
                    (text, r.missing.then_some("missing"))
                }));
                rows
            }
            Some(Modal::Mnemonic) => {
                let mut rows = vec![("Bookmark key: press 0–9 or A–Z (its own key removes it) — Escape cancels".to_string(), None)];
                rows.extend(self.keyed_bookmarks().into_iter().map(|r| (r.label, None)));
                rows
            }
            None => Vec::new(),
        }
    }
}

impl ReaderView {
    /// Pane `g`'s frame for this paint: its text rows and their marks, sticky lines, an image or a preview, and the
    /// click targets it adds to `drawn`. `tabs` are its tab bar's cells.
    fn pane_frame(&mut self, g: &PaneGeom, tabs: Vec<TabCell>, drawn: &mut PaneDrawn, window: &mut Window, cx: &mut Context<Self>) -> PaneFrame {
        let palette = self.session.state().palette().clone();
        let split = self.session.state().split();
        let focused = self.session.state().focused_pane();
        let csv = self.csv_frame(*g);
        let picture = self.shown_image(g.pane, cx);
        let markdown = self.preview_frame(g.pane, window, f32::from(g.text.size.width), g.rows, cx);
        // Its scrollbar: bounded by the marks the core holds and the track's cells.
        let scrollbar = self.scrollbar(g).map_or_else(Default::default, |(bar, marks)| {
            let len = f32::from(g.bar_strip.size.height);
            let placed = scrollbar::place(&marks, bar.total, track_cells(len));
            (bar.thumb(len, THUMB_MIN), placed.iter().enumerate().filter_map(|(cell, i)| Some((cell, marks[(*i)?].kind))).collect::<Vec<_>>())
        });
        #[cfg(feature = "test-support")]
        if g.bar_strip.size.width > px(0.0) { drawn.scrollbars.push((g.pane, scrollbar.0, scrollbar.1.iter().map(|m| m.1).collect())); }
        let state = self.session.state();
        let tab = state.presentation_shown(g.pane);
        let pending = matches!(tab.and_then(|tab| state.presentation_view(tab.id())).and_then(|v| v.rendering()), Some(Rendering::Pending)) || (self.markdown[g.pane as usize].is_some() && markdown.is_none());
        let unshowable = tab.and_then(|tab| state.presentation_view(tab.id())).and_then(|view| unshowable_image(&view));
        let (mut rows, decor) = match tab {
            Some(t) if csv.is_none() && picture.is_none() && unshowable.is_none() => self.tab_rows(t, g.rows),
            _ => Default::default(),
        };
        // The Ctrl-hovered identifier, in the link colour and underlined.
        let link = self.link.clone().filter(|l| l.0 == g.pane).and_then(|(_, range)| {
            let tab = tab?;
            let view = state.presentation_view(tab.id())?;
            let logical = view.layout_rows(g.rows, state.wrap_cols(tab)).rows;
            let (at, r) = logical.iter().enumerate().find(|(_, r)| r.source.start <= range.start && range.start < r.source.end)?;
            let native = self.source_row(tab, r)?;
            let shown = native.range(range);
            if shown.is_empty() { return None; }
            let row = rows.iter_mut().find(|row| row.y == at as f32)?;
            let shown = shown.start + r.indent..shown.end + r.indent;
            row.fg.insert(0, (shown.clone(), state.palette().syntax.link));
            Some((row.y, shown))
        });
        // Nothing open: the welcome screen, a centred column. Its commands and recent projects and files are click
        // targets; the keys' choice is raised, and the pointer's lightly.
        let items = if tab.is_none() && g.pane == 0 { state.start_items() } else { Vec::new() };
        let mut start = Vec::new();
        if !items.is_empty() {
            let (pw, ph) = (f32::from(g.text.size.width), f32::from(g.text.size.height));
            let w = (pw - 48.0).clamp(0.0, 680.0);
            let x = ((pw - w) / 2.0).max(24.0);
            let mut y = (ph * 0.08).clamp(16.0, 80.0);
            let row_h = start_row_h();
            start.push(StartRow { kind: StartKind::Title, x, y, w, label: code_core::chrome::APP_NAME.into(), detail: String::new() });
            y += 2.0 * line_h() + 6.0;
            start.push(StartRow { kind: StartKind::Text, x, y, w, label: code_core::start::TAGLINE.into(), detail: String::new() });
            y += 2.0 * line_h();
            let home = code_core::start::home();
            let selected = state.start_selected();
            let mut section = None;
            for (i, item) in items.iter().enumerate() {
                let heading = item.heading().unwrap_or("Start");
                if section != Some(heading) {
                    if section.is_some() { y += line_h() * 0.75; }
                    start.push(StartRow { kind: StartKind::Heading, x, y, w, label: heading.into(), detail: String::new() });
                    y += line_h() + 6.0;
                    section = Some(heading);
                }
                let label = item.label();
                let detail = item.command().and_then(|id| self.key_hint(id)).or_else(|| item.location(home.as_deref())).unwrap_or_default();
                // The location gives way first: shortened from its start so the folder nearest the item stays.
                let room = ((w - 64.0 - (lenz_content::wrap::width(&label) as f32 + 3.0) * self.char_w) / self.char_w).floor().max(0.0) as usize;
                let detail = if lenz_content::wrap::width(&detail) <= room { detail } else if room < 2 { String::new() } else {
                    let tail: String = detail.chars().rev().scan(0, |used, c| { *used += lenz_content::wrap::width(&c.to_string()); (*used < room).then_some(c) }).collect::<Vec<_>>().into_iter().rev().collect();
                    format!("…{tail}")
                };
                // Only what the pane shows takes clicks: a row past its edge would cover the panel below.
                if y + row_h <= ph && w > 0.0 {
                    let at = gpui::point(g.text.origin.x + px(x), g.text.origin.y + px(y));
                    drawn.start_hits.push((Bounds { origin: at, size: gpui::size(px(w), px(row_h)) }, i));
                }
                let badge = match item {
                    StartItem::Command(CommandId::OpenFolder) => lenz_gpui::icons::FOLDER_OPENED.to_string(),
                    StartItem::Command(CommandId::OpenFolderInProjectTab) => lenz_gpui::icons::FOLDER.to_string(),
                    StartItem::Command(CommandId::NewDocument) => lenz_gpui::icons::ADD.to_string(),
                    StartItem::Command(_) => lenz_gpui::icons::FILE.to_string(),
                    StartItem::RecentFolder(_) | StartItem::RecentFile(_) => code_core::start::initials(&label),
                };
                let tint = match item { StartItem::Command(_) => None, _ => Some(code_core::start::tint(&label)) };
                start.push(StartRow { kind: StartKind::Item { selected: i == selected, hover: self.start_hover == Some(i), badge, tint }, x, y, w, label, detail });
                y += row_h;
            }
            y += line_h();
            for line in wrap(&self.session.welcome_tip(), ((w / self.char_w).floor() as usize).max(1)) {
                if y + line_h() > ph { break; }
                start.push(StartRow { kind: StartKind::Text, x, y, w, label: line, detail: String::new() });
                y += line_h();
            }
        }
        #[cfg(all(test, feature = "test-support"))]
        if g.pane == 0 { self.start_drawn = start.clone(); }
        let hint = match tab {
            Some(t) if state.presentation_view(t.id()).is_some() || state.loading().is_some() => None,
            None if !start.is_empty() => None,
            None if split.is_some() => Some("Open a file here, or drag a tab to this pane"),
            _ if state.archive_tree().title().is_some() => Some("Choose an entry in the tree. Enter opens it; the Up row leaves the archive."),
            _ if state.shows_explorer() => Some("Pick a file in the tree, or find one with Ctrl+P"),
            _ => Some("Open a file to read it (Ctrl+O)"),
        };
        let hscroll = tab.map_or(0.0, |t| t.column() as f32 * self.char_w);
        // Fold marks, bright on the caret's row or while the pointer is over this gutter.
        let caret_line = tab.and_then(|t| Some(state.presentation_view(t.id())?.snapshot().line_of(t.selection()?.head)));
        let mut marks = match tab {
            Some(t) if !rows.is_empty() => Self::marks(state, t, g.rows).into_iter().map(|(i, c)| (i, c, self.gutter_hover == Some(g.pane) || rows.get(i).is_some_and(|r| r.number > 0 && Some(r.number as usize - 1) == caret_line))).collect(),
            _ => Vec::new(),
        };
        // Sticky lines: the enclosing declarations' first lines over the top rows (at most a third, none under 6).
        let (sticky, sticky_decor) = match tab {
            Some(t) if !rows.is_empty() && state.sticky_scroll() => self.sticky_rows(t, code_core::tabs::sticky_cap(g.rows)),
            _ => Default::default(),
        };
        // Bookmarks: a mark at the gutter's left edge, on text rows and sticky lines (row in lines, key).
        let mut bookmarks: Vec<(f32, Option<char>)> = match tab {
            Some(t) if !rows.is_empty() => Self::bookmark_rows(state, t, g.rows).into_iter().map(|(i, k)| (i as f32, k)).collect(),
            _ => Vec::new(),
        };
        let comparison_marks = tab.map_or_else(Vec::new, |t| rows.iter().filter(|row| row.number > 0 && state.comparison_changed_line(t.id(), row.number as usize - 1)).map(|row| (row.y, Some('▌'))).collect());
        let transient = tab.and_then(|tab| state.view(tab.id()).zip(state.presentation_view(tab.id())))
            .is_some_and(|(base, shown)| base.snapshot().key() != shown.snapshot().key());
        // The marks of a canvas's stop or of the Walkthrough: the lit rows' ground and the stop's pointer.
        let agent = tab.filter(|_| csv.is_none() && !transient).map_or_else(Default::default, |t| state.agent_marks(t.id()));
        let (mut lit, mut pointer) = (Vec::new(), None);
        if let Some(t) = tab.filter(|_| !agent.is_empty()) && let Some(view) = state.presentation_view(t.id()) {
            let logical = view.layout_rows(g.rows, state.wrap_cols(t)).rows;
            for row in &rows {
                let Some(line) = logical.get(row.y as usize).map(|r| r.line) else { continue };
                if agent.lit(line) { lit.push(row.y); }
                if row.number > 0 && agent.step == Some(line) { pointer = Some(row.y); }
            }
        }
        // The draft's change against its baseline: the change's letter, then a deletion above the line.
        let change_marks = tab.map_or_else(Vec::new, |t| state.markers(t.id()).map_or_else(Vec::new, |markers| {
            rows.iter().filter(|row| row.number > 0).flat_map(|row| {
                let line = row.number as usize - 1;
                let change = markers.change(line).map(|change| (row.y, change.letter().chars().next().unwrap_or(' '), change.color(&palette)));
                let deleted = (markers.deleted_above(line) > 0).then(|| (row.y, 'D', code_core::markers::deleted_color(&palette)));
                change.into_iter().chain(deleted)
            }).collect()
        }));
        let mut sticky_bookmarks = Vec::new();
        let mut sticky_change = Vec::new();
        for (line, row) in &sticky {
            let at = gpui::point(g.text.origin.x, g.text.origin.y + px(row.y * line_h()));
            drawn.sticky_hits.push((Bounds { origin: at, size: gpui::size(g.text.size.width, px(line_h())) }, g.pane, *line));
            if let Some(m) = tab.and_then(|t| state.places().bookmark(t.source(), *line)) {
                sticky_bookmarks.push((row.y, m.mnemonic));
            }
            if let Some(markers) = tab.and_then(|t| state.markers(t.id())) {
                if let Some(change) = markers.change(*line) {
                    sticky_change.push((row.y, change.letter().chars().next().unwrap_or(' '), change.color(&palette)));
                }
                if markers.deleted_above(*line) > 0 {
                    sticky_change.push((row.y, 'D', code_core::markers::deleted_color(&palette)));
                }
            }
        }
        // Rows under the sticky band are hidden by it; its own marks are painted over it.
        let band = sticky.iter().map(|(_, r)| r.y + 1.0).reduce(f32::max).unwrap_or(0.0);
        // Test run controls (viewport only): beside each test's first line below the band, and beside the sticky
        // lines over it. Row, 0-based line, mark and colour.
        let runs: Vec<(f32, usize, code_core::test_results::Mark, u32)> = match tab {
            Some(t) if g.run > 0.0 && !transient => {
                // Each shown line's first row, in line order.
                let starts: Vec<(usize, f32)> = rows.iter().filter(|r| r.number > 0 && r.y >= band).map(|r| (r.number as usize - 1, r.y)).collect();
                let below = match (starts.first(), starts.last()) {
                    (Some(&(lo, _)), Some(&(hi, _))) => state.test_controls(t.id(), lo..hi + 1),
                    _ => Vec::new(),
                };
                let below = below.into_iter().filter_map(|c| {
                    let at = starts.partition_point(|&(line, _)| line < c.line);
                    starts.get(at).filter(|&&(line, _)| line == c.line).map(|&(_, y)| (y, c))
                });
                let pinned = sticky.iter().filter_map(|(line, row)| state.test_control(t.id(), *line).map(|c| (row.y, c)));
                pinned.chain(below).map(|(y, c)| (y, c.line, c.mark, c.color(&palette, palette.bg))).collect()
            }
            _ => Vec::new(),
        };
        #[cfg(feature = "test-support")]
        drawn.runs.extend(runs.iter().map(|&(_, line, mark, color)| (g.pane, line, mark.glyph(), color)));
        // Breakpoints and the execution point (viewport only), the same way.
        let debug: Vec<(f32, code_core::session::DebugMark, u32)> = match tab {
            Some(t) if g.dbg && !transient => {
                let starts: Vec<(usize, f32)> = rows.iter().filter(|r| r.number > 0 && r.y >= band).map(|r| (r.number as usize - 1, r.y)).collect();
                let below = match (starts.first(), starts.last()) {
                    (Some(&(lo, _)), Some(&(hi, _))) => state.debug_marks(t.id(), lo..hi + 1),
                    _ => Vec::new(),
                };
                let below = below.into_iter().filter_map(|(line, m)| {
                    let at = starts.partition_point(|&(l, _)| l < line);
                    starts.get(at).filter(|&&(l, _)| l == line).map(|&(_, y)| (y, line, m))
                });
                let pinned = sticky.iter().flat_map(|(line, row)| state.debug_marks(t.id(), *line..*line + 1).into_iter().map(|(l, m)| (row.y, l, m)));
                pinned.chain(below).map(|(y, line, m)| { let _ = line; (y, m, m.color(&palette)) }).collect()
            }
            _ => Vec::new(),
        };
        let debug_ghost = match (tab, self.breakpoint_hover) {
            (Some(t), Some((pane, line))) if pane == g.pane && g.dbg && !transient && self.modal.is_none() && state.debug_marks(t.id(), line..line + 1).is_empty() =>
                sticky.iter().find(|(l, _)| *l == line).map(|(_, row)| row.y)
                    .or_else(|| rows.iter().find(|r| r.number as usize == line + 1 && r.y >= band).map(|r| r.y)),
            _ => None,
        };
        #[cfg(feature = "test-support")]
        if let Some(t) = tab.filter(|_| g.dbg && !transient) {
            let starts: Vec<usize> = rows.iter().filter(|r| r.number > 0 && r.y >= band).map(|r| r.number as usize - 1).collect();
            if let (Some(&lo), Some(&hi)) = (starts.first(), starts.last()) {
                drawn.debug.extend(state.debug_marks(t.id(), lo..hi + 1).into_iter().map(|(line, m)| (g.pane, line, m.glyph(), m.color(&palette))));
            }
        }
        // Hierarchy markers (viewport only), the same way: row and the line's arrows.
        let hier: Vec<(f32, code_core::index::Mark)> = match tab {
            Some(t) if g.hier > 0.0 && !transient => {
                let starts: Vec<(usize, f32)> = rows.iter().filter(|r| r.number > 0 && r.y >= band).map(|r| (r.number as usize - 1, r.y)).collect();
                let below: &[code_core::index::Mark] = match (starts.first(), starts.last()) {
                    (Some(&(lo, _)), Some(&(hi, _))) => state.hierarchy_marks(t.id(), lo..hi + 1),
                    _ => &[],
                };
                let below = below.iter().filter_map(|m| {
                    let at = starts.partition_point(|&(line, _)| line < m.line as usize);
                    starts.get(at).filter(|&&(line, _)| line == m.line as usize).map(|&(_, y)| (y, *m))
                });
                let pinned = sticky.iter().filter_map(|(line, row)| state.hierarchy_marks(t.id(), *line..*line + 1).first().map(|m| (row.y, *m)));
                pinned.chain(below).collect()
            }
            _ => Vec::new(),
        };
        #[cfg(feature = "test-support")]
        drawn.marks_painted.extend(hier.iter().map(|&(_, m)| (g.pane, m)));
        let hovered = self.ann_hovered().and_then(|(_, t, line)| Some(self.session.annotation(t, line)?.commit.sha.clone()));
        let ann: Vec<(f32, String, Option<f32>, bool)> = match tab {
            Some(t) if g.ann > 0.0 && !transient => rows.iter().filter(|r| r.number > 0 && r.y >= band).filter_map(|r| {
                if let Some(label) = t.blame_status().and_then(code_core::blame::Status::label) {
                    return Some((r.y, label.into(), None, false));
                }
                let a = self.session.annotation(t.id(), r.number as usize - 1)?;
                let hot = a.shade.is_some() && hovered.as_deref() == Some(a.commit.sha.as_str());
                Some((r.y, a.label, a.shade, hot))
            }).collect(),
            _ => Vec::new(),
        };
        #[cfg(test)]
        self.painted_annotations.extend(ann.iter().map(|(_, label, _, _)| label.clone()));
        bookmarks.retain(|(y, _)| *y >= band);
        marks.retain(|&(i, ..)| i as f32 >= band);
        // The step's pointer takes the bookmark's place on its line; a Walkthrough has its number there.
        let pointer = pointer.filter(|y| *y >= band && agent.walk.is_empty());
        if let Some(y) = pointer { bookmarks.retain(|(b, _)| *b != y); }
        let sticky_parts = tab.map_or_else(Vec::new, |tab| sticky.iter().map(|(line, row)| {
            state.presentation_view(tab.id()).and_then(|view| match view.layout_row(*line, 0, state.wrap_cols(tab)) {
                code_core::layout::Query::Ready(Some(logical)) => Some(self.source_parts(tab, &logical, row, window)),
                _ => None,
            }).unwrap_or_default()
        }).collect());
        let sticky: Vec<_> = sticky.into_iter().map(|(line, row)| (row, tab.and_then(|t| state.presentation_view(t.id())).and_then(|v| v.fold_at(line)).map(|(_, c)| c))).collect();
        if g.pane == state.focused_pane() {
            drawn.marks = decor.clone();
            drawn.folds.extend(marks.iter().map(|&(i, c, _)| (i as f32, c)).chain(sticky.iter().filter_map(|(r, fold)| fold.map(|c| (r.y, c)))));
        }
        let row_parts = tab.filter(|_| csv.is_none()).and_then(|tab| state.presentation_view(tab.id()).map(|view| (tab, view))).map_or_else(Vec::new, |(tab, view)| {
            let logical = view.layout_rows(g.rows, state.wrap_cols(tab)).rows;
            rows.iter().map(|row| logical.get(row.y as usize).map(|r| self.source_parts(tab, r, row, window)).unwrap_or_default()).collect()
        });
        #[cfg(feature = "test-support")]
        drawn.markers.extend(change_marks.iter().map(|&(_, glyph, color)| (glyph, color)));
        let mut frame = PaneFrame { tab_end: self.tabs_end(g), ui: self.ui.clone(), relative_caret: tab.and_then(|t| state.relative_number_origin(t.id())), pointer, inline: Vec::new(), csv, row_parts, sticky_parts, preview_button: self.preview_button(*g), find: self.find_box(g), geom: *g, focused: g.pane == focused && split.is_some(), tabs, rows, marks, bookmarks, sticky_bookmarks, comparison_marks, agent, lit, debug, debug_ghost, change_marks, sticky_change, runs, hier, link, decor, hscroll, picture, markdown, pending, unshowable, hint, start, sticky, sticky_decor, ann, scrollbar, #[cfg(feature = "ai")] walk: None };
        frame.inline = self.inline_annotations(&frame, window);
        frame
    }

}

impl Render for ReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) && self.field_native.is_marked() { self.cancel_field_native(); }
        self.synchronize_field_native();
        let native_notify = std::mem::take(&mut self.field_native_notify);
        if native_notify & 1 != 0 { window.notify_text_input_changed(&self.focus); }
        if native_notify & 2 != 0 { window.notify_text_selection_changed(&self.focus); }
        self.synchronize_input(window, cx);
        self.say_debug_keys();
        // The Evaluate window follows the core's, also once a menu over it closed.
        self.sync_evaluate_window();
        // A breakpoint stopped the program: Lenz comes to the front, over the browser the request came from.
        let attention = self.session.state().debug_attention();
        if attention > self.attention_seen {
            self.attention_seen = attention;
            #[cfg(feature = "test-support")]
            { self.raised_for_test += 1; }
            window.defer(cx, |window, cx| { cx.activate(true); window.activate_window(); });
        }
        #[cfg(feature = "perf-probe")]
        let render_started = std::time::Instant::now();
        #[cfg(test)]
        self.painted_annotations.clear();
        // A menu or dialog takes the pointer: documentation shown, asked for or waiting on a rest closes before it
        // is painted over them (an answer on its way is dropped with its request).
        if self.modal.is_some() && (self.doc_rest.0.is_some() || self.session.state().documentation().is_some()) {
            self.doc_rest = (None, None);
            self.doc_grace = None;
            self.dispatch(Command::CloseDocumentation, cx);
        }
        if !std::mem::replace(&mut self.themes_started, true) {
            cx.observe_window_activation(window, |v, window, cx| {
                if !window.is_window_active() { v.double_shift.reset(); }
                v.reset_caret_blink(); cx.notify();
            }).detach();
            cx.on_focus(&self.focus, window, |v, _, cx| { v.reset_caret_blink(); cx.notify(); }).detach();
            cx.on_blur(&self.focus, window, |v, _, cx| { v.reset_caret_blink(); cx.notify(); }).detach();
            // Theme I/O starts once the first frame is on its way.
            self.session.start_themes();
            let this = cx.weak_entity();
            let id = window.window_handle().window_id();
            cx.on_window_closed(move |cx, closed| {
                if closed == id { let _ = this.update(cx, |view, _| { view.remember_explorer(); view.session.dispatch(Command::SaveWorkspace); }); }
            }).detach();
        }
        let palette = self.session.state().palette().clone();
        let viewport = self.full_size(window);
        self.measure(window);
        #[cfg(feature = "perf-probe")]
        probe::native_widths(window, self.metrics());
        self.height = f32::from(viewport.height);
        self.place_agents(f32::from(viewport.width));
        // The explorer takes a share of the width (or what its divider was dragged to); below 320 px it shows only
        // while it has focus. The files panel, its toolbar and tabs, takes the rest.
        let narrow = self.width < 320.0;
        let explorer_w = self.layout.explorer_width.map_or((self.width * 0.35).clamp(120.0, 280.0), |w| (w as f32).clamp(120.0, (self.width - 160.0).max(120.0)));
        self.sidebar_w = if self.session.state().shows_explorer() && self.tree_shown && (!narrow || self.tree_focus) { if narrow { self.width } else { explorer_w } } else { 0.0 };
        let nav_end = self.sidebar_w;
        let (tabs_h, body_top) = (tabs_h(), self.body_y());
        // The results panel: a status line, the list and a preview, below the panes and above the status bar: 45% of
        // the height (at most 15 rows) unless its divider was dragged.
        let status_h = self.status_h();
        let body_rows = ((self.body_bottom() - body_top) / line_h()).floor().max(0.0) as usize;
        let least = 3.min(body_rows);
        let panel_rows = match (self.session.state().results(), self.layout.results_permille) {
            (None, _) => 0,
            (Some(_), None) => ((body_rows as f32 * 0.45) as usize).clamp(least, 15),
            (Some(_), Some(k)) => ((((self.body_bottom() - body_top) * k as f32 / 1000.0 - tabs_h) / line_h()).round().max(0.0) as usize + 1).clamp(least, body_rows.saturating_sub(2).max(least)),
        };
        // A wide window shows the preview beside the list, each with the panel's full height; else below it.
        // The debug view keeps its two columns (frames, variables) down to a narrower window.
        let side = self.width >= SIDE_PREVIEW_MIN_W || self.debug_panel_shown() && self.width >= 520.0;
        let list_share = self.layout.results_list_permille.map_or(0.45, |k| (k as f32 / 1000.0).clamp(0.15, 0.85));
        self.panel_list_w = if side { (self.width * list_share).round() } else { f32::MAX };
        // Its heading is as tall as the tabs; the files keep the whole lines left above it.
        let panel_h = if panel_rows > 0 { tabs_h + (panel_rows - 1) as f32 * line_h() } else { 0.0 };
        let panel_top = (self.body_bottom() - panel_h).max(body_top);
        // The Debug window, as RubyMine's: a row of tabs under its heading. Threads & Variables has the frames (the
        // list) beside the variables; Console and Breakpoints fill the window, and so does Output, the program's own
        // terminal; in a narrow window Frames is a tab of its own.
        let debug_window = self.debug_panel_shown() && panel_rows > 0;
        let debug_tab = self.session.state().debug().map_or(code_core::session::DebugTab::Breakpoints, |d| d.tab);
        let window_tabs = if debug_window { debug_panel::window_tabs_h() } else { 0.0 };
        let window_body = (panel_h - tabs_h - window_tabs).max(0.0);
        let (debug_list, debug_pane_on) = match (side, debug_tab) {
            (_, code_core::session::DebugTab::Output | code_core::session::DebugTab::Tests | code_core::session::DebugTab::TestDetails) => (false, false),
            (true, code_core::session::DebugTab::Variables | code_core::session::DebugTab::Frames) => (true, true),
            (false, code_core::session::DebugTab::Frames) => (true, false),
            _ => (false, true),
        };
        let (list_rows, preview_rows) = if debug_window {
            let rows = ((window_body - debug_panel::list_head()) / debug_panel::pane_row_h()).floor().max(0.0) as usize;
            self.panel_list_w = match (debug_list, debug_pane_on) { (true, true) => self.panel_list_w.min(self.width), (true, false) => self.width, _ => 0.0 };
            (if debug_list { rows } else { 0 }, if debug_pane_on { rows } else { 0 })
        } else {
            let list_rows = if side { panel_rows.saturating_sub(1) } else { panel_rows.saturating_sub(1).div_ceil(2) };
            (list_rows, if side { list_rows } else { panel_rows.saturating_sub(1 + list_rows) })
        };
        self.panel_list_rows = list_rows;
        let text_rows = ((panel_top - body_top) / line_h()).floor().max(0.0) as usize;
        self.tree_rows = ((panel_top - body_top) / tree_h()).floor().max(0.0) as usize;
        self.panel_top = if panel_rows > 0 { panel_top } else { f32::MAX };
        let window_y = panel_top + tabs_h + window_tabs;
        self.panel_list_y = if panel_rows > 0 { window_y + if debug_window { debug_panel::list_head() } else { 0.0 } } else { f32::MAX };
        let status = self.session.results_header();
        let results_buttons = self.results_buttons();
        // The debug toolbar's icons: each with whether it can run now and whether it is on (Mute Breakpoints).
        let debug_tools: Vec<(CommandId, code_core::session::DebugTool, bool, bool)> = if self.debug_panel_shown() {
            results_buttons.iter().filter_map(|(_, id, _)| Some((*id, code_core::session::DebugTool::of(*id)?, self.session.disabled_on(*id, &On::Session).is_none(), *id == CommandId::MuteBreakpoints && self.session.state().breakpoints_muted()))).collect()
        } else { Vec::new() };
        let (list_w, list_y) = (self.panel_list_w, self.panel_list_y);
        let (list, preview) = self.panel_contents(list_rows, preview_rows.saturating_sub(1));
        // The Debug window's list draws its rows' parts itself: the threads, the stack.
        let debug_list_rows: Option<Vec<_>> = debug_window.then(|| list.iter().filter_map(|row| Some((self.session.state().debug_list_row(row.hit?)?, row.selected))).collect());
        let debug_state = self.session.state().debug().filter(|_| debug_window).map(|d| debug_panel::state_color(&d.debugger, &palette));
        let preview_title = self.session.state().results().and_then(|r| r.preview().and_then(|p| r.location(p.index)));
        // The Debug window's tabs and the part its tab shows: the variables beside the frames, or the whole body.
        let debug_pane = debug_window.then(|| {
            let tab_row = Bounds { origin: gpui::point(px(0.0), px(panel_top + tabs_h)), size: gpui::size(px(self.width), px(window_tabs)) };
            let x = if debug_list && debug_pane_on { list_w + 1.0 } else { 0.0 };
            let h = if debug_pane_on { window_body } else { 0.0 };
            let area = Bounds { origin: gpui::point(px(x), px(window_y)), size: gpui::size(px((self.width - x).max(0.0)), px(h)) };
            self.debug_pane_layout(tab_row, area, side)
        }).flatten();
        // Output: the program's terminal in the window's body (the Run panel's tab, which the core keeps off the bottom).
        self.debug_output_area = (debug_window && debug_tab == code_core::session::DebugTab::Output && self.session.state().run_hosted())
            .then(|| Bounds { origin: gpui::point(px(0.0), px(window_y)), size: gpui::size(px(self.width), px(window_body)) });
        // So are the tests of a debugged run.
        self.test_panel.area = (debug_window && matches!(debug_tab, code_core::session::DebugTab::Tests | code_core::session::DebugTab::TestDetails))
            .then(|| Bounds { origin: gpui::point(px(0.0), px(window_y)), size: gpui::size(px(self.width), px(window_body)) });
        self.sync_test_panel(cx);
        if let Some(l) = &debug_pane { (self.debug_pane_scroll, self.debug_pane_revealed) = (l.first, l.at); }
        self.debug_pane_drawn = debug_pane.clone();
        #[cfg(feature = "ai")]
        let agent_hot = self.agent_hover;
        // The panes: one, or two side by side or one above the other, split where the divider was dragged (half by
        // default). Rows split on whole lines; the lower pane has a tab bar of its own.
        let split = self.session.state().split();
        let (fx, fw) = (self.sidebar_w, (self.width - self.sidebar_w).max(0.0));
        let share = self.layout.split_permille.map_or(0.5, |k| (k as f32 / 1000.0).clamp(0.1, 0.9));
        let area = |x: f32, y: f32, w: f32, rows: usize| Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(rows as f32 * line_h())) };
        let geom = |pane, bar, text, rows| PaneGeom { pane, bar, text, rows, ann: 0.0, run: 0.0, hier: 0.0, dbg: false, rail: 0.0, notes: 0.0, head: 0.0, bar_strip: Bounds::default() };
        let mut panes = Vec::new();
        match split {
            None => panes.push(geom(0, (nav_end, self.width, self.bar_h()), area(fx, body_top, fw, text_rows), text_rows)),
            Some(Split::Columns) => {
                let x = if fw >= 120.0 { (fx + (fw * share).round()).clamp(fx + 60.0, self.width - 60.0) } else { fx + (fw / 2.0).floor() };
                self.split_at = x;
                panes.push(geom(0, (nav_end, x, self.bar_h()), area(fx, body_top, x - fx, text_rows), text_rows));
                panes.push(geom(1, (x + 1.0, self.width, self.bar_h()), area(x + 1.0, body_top, self.width - x - 1.0, text_rows), text_rows));
            }
            Some(Split::Rows) => {
                // Too short for two panes and a bar: the first pane alone, until there is room.
                let both = ((panel_top - body_top - tabs_h) / line_h()).floor().max(0.0) as usize;
                let top = if both >= 2 { ((both as f32 * share).round() as usize).clamp(1, both - 1) } else { text_rows };
                let y = body_top + top as f32 * line_h();
                self.split_at = y;
                panes.push(geom(0, (nav_end, self.width, self.bar_h()), area(fx, body_top, fw, top), top));
                if both >= 2 {
                    panes.push(geom(1, (fx, self.width, y), area(fx, y + tabs_h, fw, both - top), both - top));
                }
            }
        }
        // The breadcrumb bar: one row at the top of each pane showing a tab, taken from its text.
        let mut crumb_rows: Vec<(u8, f32, f32, f32)> = Vec::new();
        if self.session.state().breadcrumbs() {
            for g in &mut panes {
                if g.rows >= 2 && self.session.state().presentation_shown(g.pane).is_some_and(|t| !t.is_canvas()) {
                    crumb_rows.push((g.pane, f32::from(g.text.origin.x), f32::from(g.text.origin.y), f32::from(g.text.size.width)));
                    g.text.origin.y += px(crumb_h());
                    g.text.size.height -= px(crumb_h());
                    g.rows = (f32::from(g.text.size.height) / line_h() + 0.01).floor().max(1.0) as usize;
                    g.text.size.height = px(g.rows as f32 * line_h());
                }
            }
        }
        #[cfg(feature = "ai")]
        for g in &mut panes { walk::take_head(self.session.state(), g); }
        // The run controls' column, left of the gutter (and of the blame column), while the pane's tab has Ruby tests
        // and shows its text; none when it would leave the text less than 40 px. Other files' text never moves.
        // The blame column, left of the line numbers, while the pane's tab is annotated and shows its text; none when
        // it would leave the text less than 40 px.
        for g in &mut panes {
            let state = self.session.state();
            let Some(t) = state.presentation_shown(g.pane) else { continue };
            let text = state.csv(t.id()).is_none() && state.presentation_view(t.id()).is_some_and(|view| view.snapshot().image().is_none() || t.image_source()) && !matches!(state.presentation_view(t.id()).and_then(|v| v.rendering()), Some(Rendering::Preview(_) | Rendering::Pending));
            let run = run_w();
            if text && state.has_test_controls(t.id()) && f32::from(g.text.size.width) - run - num_w() - 16.0 >= 40.0 {
                g.run = run;
                g.text.origin.x += px(run);
                g.text.size.width -= px(run);
            }
            // Breakpoints, in Ruby files and any file with one, stand in the line numbers' place: no column of theirs.
            g.dbg = text && state.has_debug_column(t.id());
            // The hierarchy markers' column, left of the run controls', while the tab has markers (same 40 px rule).
            if text && state.has_hierarchy_marks(t.id()) && f32::from(g.text.size.width) - hier_w() - num_w() - 16.0 >= 40.0 {
                g.hier = hier_w();
                g.text.origin.x += px(hier_w());
                g.text.size.width -= px(hier_w());
            }
            let w = state.annotation_cols(t) as f32 * self.char_w + 12.0;
            if text && w > 12.0 && f32::from(g.text.size.width) - w - num_w() - 16.0 >= 40.0 {
                g.ann = w;
                g.text.origin.x += px(w);
                g.text.size.width -= px(w);
            }
            #[cfg(feature = "ai")]
            if text { walk::take_rail(state, t.id(), g); }
        }
        // The scrollbar: a strip at the right edge of a pane showing text, a preview or a table, taken from its text
        // (so lines wrap before it); none once the text right of the gutter (a preview or a table has none) would be
        // under two strips wide (the strip goes before the text does).
        let strip_w = 12.0 * font_size() / 13.0;
        for g in &mut panes {
            let state = self.session.state();
            let Some(t) = state.presentation_shown(g.pane) else { continue };
            let Some(view) = state.presentation_view(t.id()) else { continue };
            if view.snapshot().image().is_some() && !t.image_source() { continue }
            let gutter = if state.csv(t.id()).is_some() || matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { 0.0 } else { g.gutter() };
            if f32::from(g.text.size.width) - gutter - 16.0 >= 2.0 * strip_w {
                g.text.size.width -= px(strip_w);
                g.bar_strip = Bounds { origin: gpui::point(g.text.right(), g.text.origin.y), size: gpui::size(px(strip_w), g.text.size.height) };
            }
            #[cfg(feature = "ai")]
            walk::take_notes(g, self.char_w);
        }
        let (crumb_hits, crumb_cells) = self.layout_crumbs(&crumb_rows);
        self.crumb_hits = crumb_hits;
        // Its buttons keep the keys while another file opens, and lose them with the Walkthrough.
        #[cfg(feature = "ai")]
        if self.walk_focus.is_some() {
            match self.crumb_focus.filter(|&(pane, _)| panes.iter().any(|g| g.pane == pane && g.head > 0.0)) {
                Some((pane, _)) => self.crumb_focus = self.last_crumb(pane).or(self.crumb_focus),
                None => (self.walk_focus, self.crumb_focus) = (None, None),
            }
        }
        #[cfg(feature = "ai")]
        let kept = self.walk_focus.is_some();
        #[cfg(not(feature = "ai"))]
        let kept = false;
        if !kept && self.crumb_focus.is_some_and(|(pane, i)| !self.crumb_hits.iter().any(|h| h.pane == pane && h.crumb == Some(i))) {
            self.crumb_focus = None;
        }
        // A pane not shown (unsplit, or too short) keeps no preview or image.
        for i in 0..2 {
            if !panes.iter().any(|g| g.pane as usize == i) {
                self.markdown[i] = None;
                self.image[i] = None;
            }
        }
        let focused = self.session.state().focused_pane();
        let main = panes.iter().find(|g| g.pane == focused).or(panes.first()).copied();
        self.rows = main.map_or(0, |g| g.rows);
        self.text_bounds = main.map(|g| g.text);
        self.panes = panes.clone();
        // Manual strip scrolling stands until a different tab is activated; then reveal that tab.
        let mut hits = Vec::new();
        let mut bars: Vec<Vec<TabCell>> = Vec::new();
        for g in &panes {
            let state = self.session.state();
            let shown = state.presentation_shown(g.pane).map(|t| t.id());
            let mut x = g.bar.0;
            let mut row: Vec<TabCell> = state.pane_tabs(g.pane).map(|t| {
                let mut tab = TabCell {
                    id: t.id(), title: format!("{}{}", state.problem_badge(t.id()), t.title()), retained: t.retained(), shown: Some(t.id()) == shown, from: x, to: x,
                    dirty: state.tab_dirty(t.id()), status: state.tab_status(t.id()), recovered: t.recovered(), warned: state.host_warned(t), hover: self.tab_hover == Some(t.id()),
                };
                x += tab.layout(&self.ui, state.file_icons()).3;
                tab.to = x;
                tab
            }).collect();
            let right = self.tabs_end(g);
            let pane = usize::from(g.pane);
            let maximum = (x - right).max(0.0);
            self.tab_scroll_max[pane] = maximum;
            let mut shift = self.tab_scroll[pane].clamp(0.0, maximum);
            if self.tab_scroll_seen[pane] != shown { self.tab_scroll_manual[pane] = false; }
            if !self.tab_scroll_manual[pane] {
                if let Some(tab) = row.iter().find(|t| t.shown) {
                    if tab.from - shift < g.bar.0 { shift = tab.from - g.bar.0; }
                    else if tab.to - shift > right { shift = (tab.to - right).min(tab.from - g.bar.0).max(0.0); }
                }
                self.tab_scroll_seen[pane] = shown;
            }
            self.tab_scroll[pane] = shift.clamp(0.0, maximum);
            for t in &mut row {
                t.from -= shift;
                t.to -= shift;
            }
            hits.extend(row.iter().map(|t| (t.from, t.to, t.id)));
            bars.push(row);
        }
        self.tab_hits = hits;
        // The core places matches (and wraps lines) by each pane's text size.
        for g in &panes {
            if self.session.state().shown(g.pane).is_some_and(|t| self.session.state().csv(t.id()).is_some()) { continue; }
            let cols = ((f32::from(g.text.size.width) - g.gutter() - 16.0) / self.char_w).floor().max(1.0) as usize;
            if let Some(sent) = self.sent_size.get_mut(g.pane as usize).filter(|s| **s != (cols, g.rows)) {
                *sent = (cols, g.rows);
                let _ = self.session.dispatch(Command::SetTextSize { pane: g.pane, cols, rows: g.rows });
            }
        }
        // Where a dragged tab would land, drawn as a mark in that pane's bar.
        let drop_x = self.tab_drop.filter(|_| matches!(self.drag, Some(Drag::Tab { moved: true, .. }))).map(|(pane, _, x)| (pane, x));
        let (cursor, dragging) = (self.pointer(), self.drag.is_some());
        // Bring a newly highlighted tree row into view once; the wheel's scroll otherwise stands, within the rows.
        let (tree_len, tree_at) = (self.tree_len(), self.tree_at());
        let reveal = std::mem::take(&mut self.tree_reveal);
        self.tree_scroll = lenz_content::tree::scroll(self.tree_scroll, tree_at, tree_len, self.tree_rows, reveal);
        let tree = self.tree_lines(tree_at);
        let tree_bar = self.tree_bar();
        #[cfg(test)]
        {
            self.painted_badges.clear();
            let tabs = bars.iter().flatten().map(|t| (t.dirty, t.status));
            let rows = tree.iter().map(|l| (l.dirty, l.status));
            for (dirty, status) in tabs.chain(rows) {
                self.painted_badges.extend(dirty.then_some("●").into_iter().chain(status.map(|s| s.letter())));
            }
        }
        if self.icon_font.is_none() {
            self.icon_font = Some(icons::nerd_font(&window.text_system().all_font_names()));
        }
        let icon_font = self.icon_font.clone().flatten();
        // Logos shown in the tree and the tabs, drawn once per display scale; GPUI's atlas keeps every one drawn so far
        // (a few dozen at most), released with the window or when the scale changes.
        let logo_px = (icons::SIZE * window.scale_factor()).round() as u32;
        if logo_px != self.logo_px {
            self.logos.clear();
            self.logo_px = logo_px;
        }
        // New Scratch File's rows show their kinds' file-type icons, as the tree and the tabs do.
        let scratch_icons: Option<Vec<icons::Icon>> = match &self.modal {
            Some(Modal::NewScratch { query, .. }) if self.session.state().file_icons() => Some(code_core::scratch::matching(query).into_iter()
                .map(|i| icons::file(&format!("scratch.{}", code_core::scratch::KINDS[i].extension))).collect()),
            _ => None,
        };
        #[cfg(feature = "test-support")]
        { self.painted_modal_icons = scratch_icons.iter().flatten().map(|i| i.glyph).collect(); }
        // The agents' logos, for the buttons of their empty panel and for the menu of its +.
        let starts = self.terminal_layout(code_core::terminal::Panel::Agents).map_or_else(Vec::new, |l| l.start.into_iter().map(|(_, id)| id).collect());
        let menu: &[MenuEntry] = match &self.modal { Some(Modal::Context { entries, .. }) => entries, _ => &[] };
        let agents = menu.iter().filter_map(|e| match e { MenuEntry::Command(id) => Some(*id), _ => None }).chain(starts).filter_map(|id| id.agent()).map(|(icon, _)| icons::adapt(icon));
        // The languages of the Run/Debug Configurations dialog's tools.
        let tools = self.session.state().run_dialog().into_iter().flat_map(|d| d.tree()).filter_map(|r| r.file).map(icons::file);
        let shown = tree.iter().map(|l| l.icon).chain(bars.iter().flatten().map(|t| icons::file(&t.title))).chain(list.iter().filter_map(|r| r.node.map(|n| n.0))).chain(scratch_icons.iter().flatten().copied()).chain(agents).chain(tools);
        for logo in shown.filter_map(|i| i.logo) {
            if !self.logos.contains_key(logo.name)
                && let Some(pixels) = logo.rasterize(logo_px)
            {
                self.logos.insert(logo.name, lenz_gpui::image::texture(pixels));
            }
        }
        self.logo_uploads.keep(self.logos.values().cloned().collect(), window);
        // About's logo stays in the atlas only while About is open.
        let about = match &self.modal {
            Some(Modal::StatusDetails { logo: Some(logo), .. }) => vec![logo.0.clone()],
            _ => Vec::new(),
        };
        self.about_upload.keep(about, window);
        let logos = self.logos.clone();
        let file_icons = self.session.state().file_icons();
        let icon_w = icon_w(file_icons);
        let (sidebar_w, tree_focus) = (self.sidebar_w, self.tree_focus);
        // Clamp owned scroll to the current layout; a tab still loading keeps its position.
        self.prepare_source(&panes, window);
        self.sync_caret_blink(window, cx);
        // Each pane's content: an image, a Markdown preview laid out for its width, or its text rows.
        let mut frames = Vec::new();
        self.csv_ui.hits_clear();
        // Reused each frame (the test accessor): no allocation once warm.
        let mut drawn = PaneDrawn { folds: std::mem::take(&mut self.fold_marks_drawn), ..PaneDrawn::default() };
        drawn.folds.clear();
        for (g, tabs) in panes.iter().zip(bars) {
            let frame = self.pane_frame(g, tabs, &mut drawn, window, cx);
            frames.push(frame);
        }
        #[cfg(feature = "ai")]
        {
            self.walk = None;
            for frame in &mut frames {
                frame.walk = self.walk_layout(frame, window, cx);
                self.walk = self.walk.take().or_else(|| frame.walk.clone());
            }
        }
        let PaneDrawn { sticky_hits, start_hits, marks: marks_drawn, folds: folds_drawn, #[cfg(feature = "test-support")] markers: painted_markers, #[cfg(feature = "test-support")] runs: painted_runs, #[cfg(feature = "test-support")] debug: painted_debug, #[cfg(feature = "test-support")] marks_painted: painted_marks, #[cfg(feature = "test-support")] scrollbars: painted_scrollbars } = drawn;
        #[cfg(feature = "test-support")]
        { self.painted_markers = painted_markers; self.painted_runs = painted_runs; self.painted_debug = painted_debug; self.painted_marks = painted_marks; self.painted_scrollbars = painted_scrollbars; self.painted_inline = frames.iter().flat_map(|frame| frame.inline.iter().cloned().map(|annotation| (frame.geom.pane, annotation))).collect(); }
        self.source_geometry = [0, 1].map(|pane| self.session.state().presentation_shown(pane).filter(|tab| self.session.state().csv(tab.id()).is_none()).and_then(|tab| self.session.state().presentation_view(tab.id())).and_then(|view| SourceGeometry::new(&view, self)));
        self.sticky_hits = sticky_hits;
        self.value_hits = [true, false].iter().flat_map(|sticky| frames.iter().flat_map(move |f| f.inline.iter().filter(move |a| a.sticky == *sticky).map(move |a| (f.geom, a))))
            .filter_map(|(g, a)| Some((inline_diagnostics::chip(window, g.metrics(&self.font), g.text, a)?, g.pane, a.line))).collect();
        self.start_hits = start_hits;
        self.marks_drawn = marks_drawn;
        self.fold_marks_drawn = folds_drawn;
        self.uploads.keep(frames.iter().flat_map(|f| f.picture.iter().map(|(t, _)| t.clone()).chain(f.markdown.iter().flat_map(|m| m.2.iter().map(|(_, t)| t.clone())))).collect(), window);
        let navigation = self.navigation_frame();
        let form = self.form_layout();
        let run_dialog = self.run_dialog_layout();
        let tools = self.tools_layout();
        let evaluate = self.evaluate_layout();
        if let Some(l) = &evaluate { (self.evaluate_scroll.0, self.evaluate_scroll.1) = (l.first, l.at); }
        let search = self.search_layout();
        let modal = self.modal_layout();
        self.branch_hits_valid = matches!(self.modal, Some(Modal::Branches { .. })) && modal.is_some();
        let modal_field = self.popup_field_snapshot((self.width / self.char_w.max(1.0)) as usize);
        let theme_chooser = matches!(self.modal, Some(Modal::Themes { .. }));
        let branch_chooser = matches!(self.modal, Some(Modal::Branches { .. }));
        let menu_modal = matches!(self.modal, Some(Modal::AppMenu { .. } | Modal::CommandGroup { .. }));
        // The ☰ menu's icons, by row, in the column of its settings' check marks.
        let menu_signs: Vec<Option<char>> = match &self.modal {
            Some(m @ (Modal::AppMenu { .. } | Modal::CommandGroup { .. })) => self.session.menu(match m { Modal::CommandGroup { group, .. } => Some(*group), _ => None }).into_iter()
                .map(|r| match r.target { MenuTarget::Run(id) => menu_icons::command(id), MenuTarget::Group(group) if !r.label.starts_with('‹') => menu_icons::group(group), _ => None }).collect(),
            _ => Vec::new(),
        };
        let menu_signed = menu_signs.iter().any(Option::is_some);
        let recent_modal = matches!(self.modal, Some(Modal::Recent { .. }));
        // Command lists with section headings: bold, a rule above each.
        let commands_modal = matches!(self.modal, Some(Modal::Commands { .. } | Modal::LanguageServer { .. }));
        // The context menu: its box, and per row its top, label, key, whether it can run and is highlighted.
        let doc_frame = self.doc_frame(window);
        let completion_frame = self.completion_frame(window, cx);
        // Each suggestion list's length and highlighted row, for its scrollbar.
        let completion_list = self.session.state().completion().map(|c| (c.rows().len(), c.selected()));
        let code_actions_list = self.session.state().code_actions().map(|c| (c.actions.len(), c.selected));
        #[cfg(feature = "test-support")]
        { self.painted_completion_doc = completion_frame.as_ref().and_then(|f| f.2.as_ref()).and_then(|(_, layout, _)| layout.as_ref()).map(|layout| layout.preview.doc.text.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()); }
        let signature_frame = self.signature_frame(window);
        let code_actions_frame = self.code_actions_frame(window);
        self.clamp_context();
        let context = self.context_layout().map(|(b, rows)| {
            let lead = match &self.modal { Some(Modal::Context { entries, .. }) => context_lead(entries), _ => 0.0 };
            let at = self.modal.as_ref().map_or(0, Modal::at);
            let rows: Vec<_> = rows
                .into_iter()
                .enumerate()
                .map(|(i, (top, h, e))| match e {
                    MenuEntry::Command(id) => {
                        let (icon, label) = id.agent().map_or((None, id.label()), |(icon, name)| (Some(icons::adapt(icon)), name));
                        (top, h, Some((icon, menu_icons::command(id), label, self.key_hint(id), self.session.disabled(id).is_none(), i == at, false)))
                    }
                    e => (top, h, e.label().map(|l| {
                        let (sign, opens) = match e { MenuEntry::Submenu(menu) => (menu_icons::submenu(menu), true), _ => (None, false) };
                        (None, sign, l.trim_end_matches(" ›"), None, true, i == at, opens)
                    })),
                })
                .collect();
            (b, lead, rows)
        });
        let (font, char_w, split_at) = (self.font.clone(), self.char_w, self.split_at);
        let results_focus = self.results_focus;
        #[cfg(feature = "perf-probe")]
        if let Some(text) = probe::find()
            && frames.iter().any(|f| !f.rows.is_empty())
        {
            match probe::FIND_ASKED.get() {
                None => {
                    let _ = probe::FIND_ASKED.set(std::time::Instant::now());
                    self.session.dispatch(Command::Find(text));
                    window.request_animation_frame();
                }
                Some(_) => match self.session.state().active().and_then(|t| t.find()).filter(|f| !f.pending()) {
                    Some(f) if probe::found(f.matches().len()) => cx.quit(),
                    _ => window.request_animation_frame(),
                },
            }
        }
        #[cfg(feature = "perf-probe")]
        if probe::wrap() && !probe::WRAPPED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            self.session.dispatch(Command::SetSoftWrap(true));
        }
        #[cfg(feature = "perf-probe")]
        if let Some(seconds) = probe::scroll_seconds()
            && frames.iter().any(|f| !f.rows.is_empty())
            && (!probe::decor() || self.session.state().active().and_then(|t| self.session.state().presentation_view(t.id())).is_some_and(|v| v.inlay_hints().is_some_and(|h| !h.is_empty()) && v.tokens().is_some_and(|k| !k.is_empty())))
        {
            if probe::decor() && !probe::DECORATED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!("lenz-code: decorated {:.1} ms", probe::START.get().map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0));
            }
            if probe::frame(seconds) {
                cx.quit();
            } else {
                if probe::fold() && self.session.state().active().and_then(|t| self.session.state().presentation_view(t.id())).is_some_and(|v| v.folds().is_some()) && !probe::FOLDED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    self.session.dispatch(Command::CollapseAll);
                }
                // One row further each frame (over collapsed regions), wrapping at the end.
                let at_end = self.session.state().active().is_none_or(|t| { let Some(view) = self.session.state().presentation_view(t.id()) else { return true }; let v = view.visible(); v.rows_between(t.top_line(), v.last()) < self.rows });
                self.session.dispatch(if at_end { Command::Scroll(0) } else { Command::ScrollRows(1) });
                window.request_animation_frame();
            }
        }
        #[cfg(feature = "perf-probe")]
        let probe = {
            let state = self.session.state();
            let wanted = probe::files();
            (frames.iter().any(|f| !f.rows.is_empty() || f.markdown.is_some() || f.picture.is_some()), !wanted.is_empty() && state.loading().is_none() && state.active().is_some_and(|t| state.presentation_view(t.id()).is_some()) && state.tabs().len() >= wanted.len())
        };
        #[cfg(feature = "perf-probe")]
        if render_started.elapsed().as_millis() >= 30 {
            eprintln!("lenz-code: slow render {:.1} ms", render_started.elapsed().as_secs_f64() * 1000.0);
        }
        let details_kind = match self.modal { Some(Modal::StatusDetails { kind, .. }) => Some(kind), _ => None };
        let details_modal = details_kind.is_some();
        // The button Enter takes: the folder-trust dialog's focused choice, else the first.
        let details_primary = if details_kind == Some(Details::Trust) { self.session.trust_focus().and_then(|f| self.session.trust_choices().iter().position(|(_, c)| *c == f)).unwrap_or(0) } else { 0 };
        let checkout_danger: Vec<_> = if details_kind == Some(Details::Checkout) { self.session.checkout_choices().into_iter().map(|(_, c)| matches!(c, code_core::branches::CheckoutChoice::Force | code_core::branches::CheckoutChoice::ConfirmForce)).collect() } else { Vec::new() };
        let details_buttons = match &self.modal {
            Some(Modal::StatusDetails { kind, .. }) => self.details_labels(*kind),
            _ => Vec::new(),
        };
        let details_disabled = match &self.modal {
            Some(Modal::StatusDetails { kind: Details::External, .. }) => self.session.external_prompt()
                .map(|prompt| code_core::external::Choice::ALL.map(|choice| prompt.disabled(choice).is_some()).to_vec()),
            Some(Modal::StatusDetails { kind: Details::Reconcile, .. }) => self.reconcile_disabled(),
            Some(Modal::StatusDetails { kind: Details::Close, .. }) => self.session.close_prompt().map(|p| vec![p.save_disabled.is_some(), p.discard_disabled.is_some(), false]),
            Some(Modal::StatusDetails { kind: Details::Recovered, .. }) => self.session.recovery_prompt().map(|p| code_core::recovery::Choice::ALL.map(|c| p.disabled(c).is_some()).to_vec()),
            _ => None,
        };
        // The hovered annotation's commit, beside the pointer.
        let ann_tip = self.ann_hovered().zip(self.ann_hover).and_then(|((_, t, line), at)| {
            let a = self.session.annotation(t, line).filter(|a| a.shade.is_some())?;
            let c = a.commit;
            let lines = [format!("{} · {} · {}", c.sha.get(..7).unwrap_or(&c.sha), c.author, lenz_content::blame::date(c.author_time)), c.summary.clone()];
            let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * self.char_w + 16.0;
            let x = (f32::from(at.x) + 12.0).min(self.width - w - 4.0).max(0.0);
            Some((x, f32::from(at.y) + 16.0, w, lines))
        });
        // The hovered test run control's tooltip, beside the pointer, cut to the window's width.
        // A hierarchy marker's says what it leads to.
        // So does a button in the heading of a panel of terminals.
        let button = self.terminal_ui.tip.filter(|_| self.modal.is_none()).map(|(panel, id, at)| (self.session.panel_tooltip(panel, id), at));
        let run_tip = self.run_hover.and_then(|at| {
            let state = self.session.state();
            let tooltip = match (self.run_hovered(), self.mark_hovered()) {
                (Some((pane, control)), _) => state.test_control_tooltip(state.shown(pane)?.id(), control.line),
                (None, Some((pane, line, up))) => state.hierarchy_tooltip(state.shown(pane)?.id(), line, up),
                (None, None) => None,
            };
            tooltip.map(|tooltip| (tooltip, at))
        }).or(button).or_else(|| self.bar_tip.clone().filter(|_| self.modal.is_none())).map(|(tooltip, at)| {
            let (from, to) = self.span();
            let label = self.ui.fit(&tooltip, ui_size(), false, to - from - 24.0).into_owned();
            let w = self.ui.width(&label, ui_size(), false) + 16.0;
            let x = (f32::from(at.x) + 12.0).min(to - w - 4.0).max(from);
            // Over the status bar it stands above the pointer.
            let (y, h) = (f32::from(at.y) + 16.0, tree_h() + 4.0);
            (x, if y + h > self.height { f32::from(at.y) - h - 6.0 } else { y }, w, label)
        });
        #[cfg(feature = "test-support")]
        { self.painted_run_tip = run_tip.as_ref().map(|t| t.3.clone()); }
        let about_logo = match &self.modal {
            Some(Modal::StatusDetails { logo: Some(logo), .. }) => Some(logo.0.clone()),
            _ => None,
        };
        let preview_hover = self.preview_hover;
        let bars_paint = self.bars();
        let activity = self.activity_layout();
        #[cfg(feature = "ai")]
        let (canvas_tabs, canvas_inks) = (self.canvas_layouts(cx), self.canvas_inks(&palette));
        #[cfg(feature = "ai")]
        if canvas_tabs.is_empty() && self.walk.is_none() { self.agent_hover = None; }
        #[cfg(feature = "ai")]
        if canvas_tabs.iter().any(|l| l.moving.is_some()) { window.request_animation_frame(); }
        let activity_height = self.activity_height();
        let terminal_height = self.terminal_height();
        self.resize_terminal(cx);
        let terminals = code_core::terminal::Panel::ALL.map(|panel| self.terminal_paint(panel));
        let test_paint = self.test_panel_paint();
        let terminal_drop = cx.weak_entity();
        let above = (font.clone(), palette.clone(), bars_paint.ui.clone(), icon_font.clone(), logos.clone());
        let (beside, own_width, under) = (self.stripe - self.span().0, self.width, self.under);
        let stripe = self.stripe_paint();
        let text_input = {
            self.input_state.registered.set(false);
            ((self.field_target().is_some() || !self.log_focus && (self.terminal_active() && !self.session.test_view_has_keys() || self.draft_target().is_some() || self.csv_field().is_some())) && self.focus.is_focused(window)).then(|| (self.focus.clone(), cx.entity().clone(), self.input_state.registered.clone()))
        };
        #[cfg(feature = "test-support")]
        let painted_problem_bounds = { self.painted_problem_bounds.borrow_mut().clear(); self.painted_problem_bounds.clone() };
        div()
            .id("reader")
            .size_full()
            .bg(rgb(palette.bg))
            .track_focus(&self.focus)
            .on_drop(cx.listener(|v, paths: &gpui::ExternalPaths, window, cx| {
                if v.view_size(window) == gpui::size(px(v.width), px(v.height)) {
                    v.terminal_ui.external_paths = None;
                    let at = v.local(window.mouse_position());
                    v.terminal_drop_paths(paths.paths(), at, cx);
                }
            }))
            .on_drag_move(cx.listener(|v,event: &gpui::DragMoveEvent<gpui::ExternalPaths>,_,cx| {
                v.terminal_ui.external_paths = v.modal.is_none().then(|| event.drag(cx).paths().to_vec());
            }))
            .on_key_down(cx.listener(Self::on_key))
            // Pointer positions come in window coordinates: each handler sees them in this view's own.
            .on_scroll(cx.listener(|v, ev: &ScrollEvent, window, cx| { let ev = ScrollEvent { position: v.local(ev.position), ..ev.clone() }; v.on_wheel(&ev, window, cx) }))
            .on_mouse_down(MouseButton::Left, cx.listener(|v, ev: &MouseDownEvent, window, cx| { let ev = v.local_down(ev); v.on_mouse_down(&ev, window, cx) }))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, ev: &gpui::MouseUpEvent, window, cx| { let ev = v.local_up(ev); v.on_mouse_up(&ev, window, cx) }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, ev: &gpui::MouseUpEvent, window, cx| { let ev = v.local_up(ev); v.on_mouse_up(&ev, window, cx) }))
            .on_mouse_down(MouseButton::Middle, cx.listener(|v, ev: &MouseDownEvent, window, cx| { if v.modal.is_none() { let ev = v.local_down(ev); v.terminal_click(&ev, window, cx); } }))
            .on_mouse_up(MouseButton::Middle, cx.listener(|v, ev: &gpui::MouseUpEvent, window, cx| { let ev = v.local_up(ev); v.on_mouse_up(&ev, window, cx) }))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(|v, ev: &gpui::MouseUpEvent, window, cx| { let ev = v.local_up(ev); v.on_mouse_up(&ev, window, cx) }))
            .on_mouse_up(MouseButton::Right, cx.listener(|v, ev: &gpui::MouseUpEvent, window, cx| { let ev = v.local_up(ev); v.on_mouse_up(&ev, window, cx) }))
            .on_mouse_up_out(MouseButton::Right, cx.listener(|v, ev: &gpui::MouseUpEvent, window, cx| { let ev = v.local_up(ev); v.on_mouse_up(&ev, window, cx) }))
            .on_mouse_down(MouseButton::Right, cx.listener(|v, ev: &MouseDownEvent, window, cx| { let ev = v.local_down(ev); v.on_right_down(&ev, window, cx) }))
            // The mouse's back and forward side buttons, as Alt+Left and Alt+Right (a dialog open keeps them).
            .on_mouse_down(MouseButton::Navigate(gpui::NavigationDirection::Back), cx.listener(|v, _: &MouseDownEvent, window, cx| v.side_button(CommandId::Back, window, cx)))
            .on_mouse_down(MouseButton::Navigate(gpui::NavigationDirection::Forward), cx.listener(|v, _: &MouseDownEvent, window, cx| v.side_button(CommandId::Forward, window, cx)))
            .on_mouse_move(cx.listener(|v, ev: &MouseMoveEvent, window, cx| { let ev = MouseMoveEvent { position: v.local(ev.position), ..ev.clone() }; v.on_mouse_move(&ev, window, cx) }))
            .on_modifiers_changed(cx.listener(Self::on_modifiers))
            .child(
                canvas(
                    |full, window, _| window.insert_hitbox(full, gpui::HitboxBehavior::Normal),
                    move |full, over, window, cx| {
                        // The agents' panel at a side is drawn outside these, over the rest of the view.
                        let bounds = Bounds { origin: full.origin + gpui::point(px(beside), px(0.0)), size: gpui::size(px(own_width), full.size.height - px(under)) };
                        let terminal_drop = terminal_drop.clone();
                        window.on_mouse_event(move |event: &gpui::MouseUpEvent,phase,window,cx| {
                            // GPUI's hover filter suppresses on_drop after keyboard input, including native file drops.
                            if phase == gpui::DispatchPhase::Bubble && window.last_input_was_keyboard() && cx.has_active_drag() {
                                let handled = terminal_drop.update(cx,|view,cx| {
                                    view.terminal_ui.external_paths.take().is_some_and(|paths| { let at = view.local(event.position); view.terminal_drop_paths(&paths,at,cx) })
                                }).unwrap_or(false);
                                if handled {cx.stop_active_drag(window); cx.stop_propagation();}
                            }
                        });
                        if let Some((focus, entity, registered)) = &text_input {
                            window.handle_input(focus, gpui::ElementInputHandler::new(bounds, entity.clone()), cx);
                            registered.set(true);
                        }
                        #[cfg(feature = "perf-probe")]
                        let paint_started = std::time::Instant::now();
                        let m = metrics(&font);
                        let (x0, y0, w, h) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width), f32::from(bounds.size.height));
                        // Only over this view: a host's own panels keep theirs. A drag holds its shape everywhere.
                        match cursor {
                            Some(cursor) if dragging => window.set_window_cursor_style(cursor),
                            Some(cursor) => window.set_cursor_style(cursor, &over),
                            None => {}
                        }
                        let tabs = frames.iter().any(|f| !f.tabs.is_empty());
                        lenz_gpui::fill(window, x0 + sidebar_w, y0 + bars_paint.h, w - sidebar_w, tabs_h, if tabs { palette.header_bg } else { palette.bg });
                        let (ui, chrome) = (&bars_paint.ui, bars_paint.chrome);
                        bars_paint.paint_top(window, cx, &palette, x0, y0, w);
                        // Each pane's tabs: the shown one raised (with an accent on the focused pane's while split), a
                        // preview tab dim, each with its close mark; never over the buttons.
                        for f in &frames {
                            let (bx0, bx1, by) = f.geom.bar;
                            let y = y0 + by;
                            if by > 0.0 && tabs {
                                lenz_gpui::fill(window, x0 + bx0, y, bx1 - bx0, tabs_h, palette.header_bg);
                            }
                            if tabs { lenz_gpui::fill(window, x0 + bx0, y + tabs_h - 1.0, bx1 - bx0, 1.0, chrome.line); }
                            let tab_end = f.tab_end;
                            let bar = Bounds { origin: gpui::point(px(x0 + bx0), px(y)), size: gpui::size(px((tab_end - bx0).max(0.0)), px(tabs_h)) };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: bar }), |window| {
                                for tab in &f.tabs {
                                    if tab.to <= bx0 { continue; }
                                    if tab.from >= tab_end { break; }
                                    let (tx, tw, k) = (x0 + tab.from, tab.to - tab.from, ui_scale(1.0));
                                    // The shown tab joins its file below it.
                                    if tab.shown {
                                        lenz_gpui::fill(window, tx, y, tw, tabs_h, palette.bg);
                                        lenz_gpui::fill(window, tx + tw - 1.0, y, 1.0, tabs_h, chrome.line);
                                        lenz_gpui::fill(window, tx - 1.0, y, 1.0, tabs_h, chrome.line);
                                        if f.focused { lenz_gpui::fill(window, tx, y, tw, 2.0, palette.accent); }
                                    } else if tab.hover { lenz_gpui::fill(window, tx, y, tw, tabs_h - 1.0, chrome.hover); }
                                    let ink = if tab.shown { palette.ink(palette.bg) } else { chrome.ink };
                                    let ground = if tab.shown { palette.bg } else { chrome.bar };
                                    // A preview tab's name is dim, as a click elsewhere replaces it.
                                    let color = if tab.warned { palette.readable_on(palette.error, ground) } else if !tab.retained { ink.secondary } else if tab.shown { ink.strong } else { ink.normal };
                                    if file_icons { paint_icon(window, cx, icon_font.as_ref(), &logos, bar, &palette, icons::file(&tab.title), tx + 12.0 * k, y, tabs_h); }
                                    let (marks, title, letter, _) = tab.layout(ui, file_icons);
                                    // A recovered draft says so beside its unsaved mark.
                                    if tab.recovered { ui.icon(window, cx, tx + marks, y, tabs_h, lenz_gpui::icons::HISTORY, 14.0 * k, ink.secondary); }
                                    if tab.dirty { lenz_gpui::ui::round(window, tx + title - 13.0 * k, y + tabs_h / 2.0 - 3.5 * k, 7.0 * k, 7.0 * k, 3.5 * k, palette.accent); }
                                    ui.text(window, cx, tx + title, y, tabs_h, &tab.title, ui_size(), false, color);
                                    // The Git status letter after the name; its color is extra.
                                    if let Some(s) = tab.status { ui.text(window, cx, tx + letter, y, tabs_h, s.letter(), 12.0 * k, true, palette.readable_on(s.color(&palette), ground)); }
                                    if tab.shown || tab.hover { ui.icon(window, cx, tx + tw - 21.0 * k, y, tabs_h, lenz_gpui::icons::CLOSE, 14.0 * k, ink.secondary); }
                                }
                                if let Some((_, dx)) = drop_x.filter(|(p, _)| *p == f.geom.pane) {
                                    lenz_gpui::fill(window, x0 + dx - 1.0, y + 2.0, 2.0, tabs_h - 4.0, palette.accent);
                                }
                            });
                        }
                        bars_paint.paint_tab_buttons(window, cx, x0, y0);
                        // The status bar along the bottom, over the whole width.
                        if status_h > 0.0 { bars_paint.paint_status(window, cx, &palette, x0, y0 + h - status_h, w); }
                        if let Some(log) = &activity {
                            let top = y0 + f32::from(log.bounds.top());
                            lenz_gpui::fill(window, x0, top, w, f32::from(log.bounds.size.height), palette.sidebar_bg);
                            let title_width = log.buttons.first().map_or(w, |(b, _, _)| f32::from(b.left()));
                            bars_paint.paint_heading(window, cx, (x0, top, w, log.header), palette.sidebar_bg);
                            ui.text(window, cx, x0 + ui_scale(12.0), top, log.header, &ui.fit("Activity Log", ui_size(), true, title_width - ui_scale(20.0)), ui_size(), true, chrome.ink.strong);
                            for (b, id, label) in &log.buttons { bars_paint.paint_heading_button(window, cx, x0, y0, *b, *id, label, true); }
                            for (i, row) in log.rows.iter().skip(log.start).take(log.visible).enumerate() {
                                lenz_gpui::text(window, cx, m, x0 + ui_scale(12.0), top + log.header + i as f32 * line_h(), row, palette.fg);
                            }
                        }
                        let body_h = (h - body_top - status_h - activity_height - terminal_height).max(0.0);
                        let body = Bounds { origin: gpui::point(px(x0), px(y0 + body_top)), size: gpui::size(px(sidebar_w), px(body_h)) };
                        if sidebar_w > 0.0 {
                            // The explorer: its own panel from the top bar down, its heading painted with the bars.
                            lenz_gpui::fill(window, x0, y0 + body_top, sidebar_w, body_h, palette.sidebar_bg);
                            window.with_content_mask(Some(gpui::ContentMask { bounds: body }), |window| {
                                let frame = lenz_gpui::tree::Frame { x: x0, y: y0 + body_top, width: sidebar_w, char_w: tree_unit(), focus: tree_focus, icon_w, matched: match_colors(&palette) };
                                let rows = tree.iter().map(|line| tree_row(line, &palette));
                                let sans = Metrics { font: &ui.font, font_size: ui_size(), line_h: tree_h(), num_w: 0.0 };
                                lenz_gpui::tree::paint(window, cx, sans, &ui.icons, &palette, &frame, rows, |window, cx, icon, x, y| {
                                    paint_icon(window, cx, icon_font.as_ref(), &logos, body, &palette, icon, x, y, tree_h());
                                });
                                #[cfg(feature = "ai")]
                                for (i, line) in tree.iter().enumerate().filter(|(_, line)| line.steps > 0) {
                                    let row = tree_row(line, &palette);
                                    let at = lenz_gpui::tree::geometry(&row, &frame);
                                    let end = at.ends.iter().flatten().copied().reduce(f32::min).map_or(x0 + sidebar_w - 10.0, |x| x - tree_unit() / 2.0);
                                    let ground = lenz_gpui::tree::background(&row, tree_focus, &palette).unwrap_or(palette.sidebar_bg);
                                    walk::count(window, cx, &canvas_inks, m.font, line.steps, (at.label + ui.width(&line.name, ui_size(), false), end, frame.y + i as f32 * tree_h() + (tree_h() - line_h()) / 2.0), ground);
                                }
                            });
                            if let Some((top, h, list)) = tree_bar { lenz_gpui::popup::scrollbar(window, x0, y0 + top, sidebar_w - 1.0, h, list, &palette); }
                            lenz_gpui::fill(window, x0 + sidebar_w - 1.0, y0 + bars_paint.h, 1.0, body_h + tabs_h, palette.border);
                        }
                        // Breadcrumb bars: crumbs and the chevrons between them, the highlighted crumb on a selection box.
                        for c in &crumb_cells {
                            if let Some(bg) = c.bg { lenz_gpui::fill(window, x0 + c.x, y0 + c.y, c.w, crumb_h(), bg); }
                            if c.text == "›" { ui.icon(window, cx, x0 + c.x, y0 + c.y, crumb_h(), lenz_gpui::icons::CHEVRON_RIGHT, ui_scale(12.0), c.color); }
                            else { ui.text(window, cx, x0 + c.x + ui_scale(4.0), y0 + c.y, crumb_h(), &c.text, ui_scale(12.0), false, c.color); }
                        }
                        #[cfg(feature = "perf-probe")]
                        probe::painted(probe.0, probe.1);
                        for f in &frames {
                            #[cfg(feature = "test-support")]
                            let record_problem = |bounds, color| painted_problem_bounds.borrow_mut().push((f.geom.pane, bounds, color));
                            #[cfg(not(feature = "test-support"))]
                            let record_problem = |_: Bounds<Pixels>, _: u32| {};
                            paint_pane(window, cx, ui, m, &palette, (x0, y0), char_w, f, preview_hover, record_problem);
                        }
                        // A canvas in the place of its pane's text.
                        #[cfg(feature = "ai")]
                        for shown in &canvas_tabs { canvas::paint(window, cx, m.font, &canvas_inks, (x0, y0), shown, agent_hot); }
                        if let Some((tx, ty, tw, lines)) = &ann_tip {
                            let th = lines.len() as f32 * line_h() + 8.0;
                            lenz_gpui::popup::surface(window, x0 + tx, y0 + ty, *tw, th, &palette);
                            for (i, l) in lines.iter().enumerate() {
                                lenz_gpui::text(window, cx, m, x0 + tx + 8.0, y0 + ty + 4.0 + i as f32 * line_h(), l, if i == 0 { palette.accent } else { palette.fg });
                            }
                        }
                        // The split's divider.
                        match split {
                            Some(Split::Columns) => lenz_gpui::fill(window, x0 + split_at, y0 + bars_paint.h, 1.0, panel_top - bars_paint.h, palette.border),
                            Some(Split::Rows) if frames.len() > 1 => lenz_gpui::fill(window, x0 + sidebar_w, y0 + split_at, w - sidebar_w, 1.0, palette.border),
                            _ => {}
                        }
                        if let Some(status) = &status {
                            let (px0, pw) = (f32::from(bounds.origin.x), f32::from(bounds.size.width));
                            let top = y0 + panel_top;
                            lenz_gpui::fill(window, px0, top, pw, h - status_h - activity_height - terminal_height - panel_top, palette.sidebar_bg);
                            lenz_gpui::fill(window, px0, top, pw, 1.0, palette.border);
                            let panel = Bounds { origin: gpui::point(px(px0), px(top)), size: gpui::size(px(pw), px((h - status_h - activity_height - terminal_height - panel_top).max(0.0))) };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: panel }), |window| {
                                // What was asked in bold, then what was found; the keys at the right when they fit.
                                bars_paint.paint_heading(window, cx, (px0, top, pw, tabs_h), palette.sidebar_bg);
                                let (ink, small, k) = (palette.ink(palette.sidebar_bg), ui_scale(12.0), ui_scale(1.0));
                                let end = results_buttons.first().map_or(px0 + pw, |(b, _, _)| x0 + f32::from(b.left())) - 10.0 * k;
                                // The program's state as a dot before its words: paused, running or ended.
                                if let Some(color) = debug_state { lenz_gpui::ui::round(window, px0 + 12.0 * k, top + (tabs_h - 8.0 * k) / 2.0, 8.0 * k, 8.0 * k, 4.0, color); }
                                let from = px0 + if debug_state.is_some() { 28.0 } else { 12.0 } * k;
                                // The program's picker, while there are several, comes before the title.
                                let picker = results_buttons.last().filter(|(_, id, _)| *id == CommandId::ChooseDebugSession).map(|b| b.0);
                                let from = picker.map_or(from, |b| x0 + f32::from(b.right()) + 6.0 * k);
                                let title = ui.fit(&status.title, ui_size(), true, end - from);
                                ui.text(window, cx, from, top, tabs_h, &title, ui_size(), true, if status.error { palette.readable_on(palette.error, palette.sidebar_bg) } else { ink.strong });
                                let at = from + ui.width(&title, ui_size(), true) + 12.0 * k;
                                let detail = ui.fit(&status.detail, small, false, end - at);
                                ui.text(window, cx, at, top, tabs_h, &detail, small, false, ink.secondary);
                                let hint_w = ui.width(&status.hint, small, false);
                                if debug_list_rows.is_none() && at + ui.width(&detail, small, false) + 24.0 * k + hint_w < end { ui.text(window, cx, end - hint_w, top, tabs_h, &status.hint, small, false, ink.secondary); }
                                for (b, id, label) in &results_buttons {
                                    if *id == CommandId::ChooseDebugSession { bars_paint.paint_debug_picker(window, cx, x0, y0, *b, status.picker.as_deref().unwrap_or_default()); continue }
                                    match debug_tools.iter().find(|(i, ..)| i == id) {
                                        // The debugger's: an icon (its name and key in its tooltip), dimmed when it cannot run now.
                                        Some(&(_, tool, enabled, on)) => bars_paint.paint_debug_tool(window, cx, x0, y0, *b, *id, tool, enabled, on, &palette),
                                        None => bars_paint.paint_heading_button(window, cx, x0, y0, *b, *id, label, true),
                                    }
                                }
                                let list_pw = pw.min(list_w);
                                let list_area = Bounds { origin: gpui::point(px(px0), px(top)), size: gpui::size(px(list_pw), panel.size.height) };
                                // Below the heading, and below the Debug window's tabs.
                                let list_top = top + (list_y - panel_top);
                                if let Some(rows) = &debug_list_rows {
                                    window.with_content_mask(Some(gpui::ContentMask { bounds: list_area }), |window| for (i, (row, selected)) in rows.iter().enumerate() {
                                        let at = (px0, list_top + i as f32 * debug_panel::pane_row_h(), list_pw, debug_panel::pane_row_h());
                                        debug_panel::paint_list_row(window, cx, ui, m, char_w, &palette, at, row, selected.then_some(results_focus), i == 0);
                                        // The open list of threads ends where the frames start.
                                        let threads_end = i > 0 && matches!(rows[i - 1].0, code_core::session::DebugListRow::Thread { .. }) && !matches!(row, code_core::session::DebugListRow::Thread { .. });
                                        if threads_end { lenz_gpui::fill(window, px0 + 8.0 * k, at.1, list_pw - 16.0 * k, 1.0, palette.border); }
                                    });
                                } else { window.with_content_mask(Some(gpui::ContentMask { bounds: list_area }), |window| for (i, row) in list.iter().enumerate() {
                                    let y = list_top + i as f32 * line_h();
                                    if row.selected {
                                        lenz_gpui::fill(window, px0, y, list_pw, line_h(), if results_focus { palette.selected_bg } else { palette.fold_bg });
                                    }
                                    let fg = if row.stale { palette.dim } else { palette.fg };
                                    let bg: Vec<_> = row.highlights.iter().map(|r| (r.clone(), match_colors(&palette).0)).collect();
                                    // Indented by depth; a folder or file with its chevron and icon.
                                    let mut x = px0 + 8.0 + row.depth as f32 * 2.0 * char_w;
                                    if let Some((icon, open)) = row.node {
                                        lenz_gpui::text(window, cx, m, x, y, if open { "▾" } else { "▸" }, palette.dim);
                                        if file_icons {
                                            paint_icon(window, cx, icon_font.as_ref(), &logos, panel, &palette, icon, x + 1.5 * char_w, y, line_h());
                                        }
                                        x += 1.5 * char_w + icon_w;
                                    }
                                    let row_fg: &[_] = if row.stale { &[] } else { &row.fg };
                                    lenz_gpui::colored_text(window, cx, m, fg, x, y, &row.label, row_fg, &bg);
                                }); }
                                // Beside the list in a wide window, else below it: a line, then the preview.
                                let list_top = list_top - if debug_list_rows.is_some() { debug_panel::list_head() } else { 0.0 };
                                let (prev_x, prev_w, preview_top) = if list_w < pw {
                                    if list_w > 0.0 { lenz_gpui::fill(window, px0 + list_w, list_top, 1.0, f32::from(panel.size.height), palette.border); }
                                    (px0 + list_w + 1.0, pw - list_w - 1.0, list_top)
                                } else {
                                    let preview_top = list_top + list.len().max(1) as f32 * line_h();
                                    lenz_gpui::fill(window, px0, preview_top, pw, 1.0, palette.border);
                                    (px0, pw, preview_top)
                                };
                                let pane_h = (h - status_h - activity_height - terminal_height - (preview_top - y0)).max(0.0);
                                // The preview names its file and line; its rows start below that.
                                if let Some(title) = &preview_title && !preview.is_empty() {
                                    ui.text(window, cx, prev_x + 8.0, preview_top, line_h(), title, ui_scale(12.0), false, palette.ink(palette.sidebar_bg).secondary);
                                }
                                let pane = Bounds { origin: gpui::point(px(prev_x), px(preview_top + line_h())), size: gpui::size(px(prev_w), px((pane_h - line_h()).max(0.0))) };
                                window.with_content_mask(Some(gpui::ContentMask { bounds: pane }), |window| for row in &preview {
                                    lenz_gpui::paint_row(window, cx, m, &palette, pane, prev_x, prev_w, 0.0, row, palette.num_fg);
                                });
                                if let Some(d) = &debug_pane { d.paint(window, cx, ui, m, &palette, x0, y0); }
                            });
                        }
                        for terminal in terminals.iter().flatten() { terminal.paint(window, cx, m, &palette, x0, y0, icon_font.as_ref(), &logos, &bars_paint); }
                        if let Some(t) = &test_paint { t.paint(window, cx, m, &palette, x0, y0, &bars_paint); }
                        // The tool window stripe at the window's left edge.
                        if let Some(s) = &stripe { s.paint(window, cx, x0, y0); }
                        #[cfg(feature = "perf-probe")]
                        if paint_started.elapsed().as_millis() >= 30 {
                            eprintln!("lenz-code: slow paint {:.1} ms", paint_started.elapsed().as_secs_f64() * 1000.0);
                        }
                    },
                )
                .size_full(),
            )
            // What stands over the view is drawn after the rest of the window: a host's page or pane never covers it.
            .child(gpui::deferred(
                canvas(
                    |_, _, _| {},
                    move |full, _, window, cx| {
                        let (font, palette, ui, icon_font, logos) = above;
                        let (ui, m) = (&ui, metrics(&font));
                        let (x0, y0) = (f32::from(full.origin.x) + beside, f32::from(full.origin.y));
                        if let Some((tx, ty, tw, label)) = &run_tip {
                            lenz_gpui::popup::surface(window, x0 + tx, y0 + ty, *tw, tree_h() + 4.0, &palette);
                            ui.text(window, cx, x0 + tx + 8.0, y0 + ty, tree_h() + 4.0, label, ui_size(), false, palette.fg);
                        }
                        let pm = popup_metrics(ui);
                        if let Some(frame) = &navigation {
                            frame.paint(window, cx, pm, &palette, x0, y0, icon_font.as_ref(), &logos);
                        }
                        if let Some(dialog) = &search {
                            dialog.paint(window, cx, ui, &palette, x0, y0);
                        }
                        // A dialog that must be answered shades the window behind it.
                        if form.is_some() || run_dialog.is_some() || tools.is_some() || (modal.is_some() && details_modal) { lenz_gpui::popup::shade(window, full); }
                        if let Some(e) = &evaluate { e.paint(window, cx, ui, m, &palette, x0, y0); }
                        if let Some(form) = &form { form.paint(window, cx, ui, &palette, x0, y0); }
                        if let Some(d) = &run_dialog { d.paint(window, cx, ui, m, &palette, x0, y0, icon_font.as_ref(), &logos); }
                        if let Some(l) = &tools { l.paint(window, cx, ui, &palette, x0, y0); }
                        if let Some(l) = &modal {
                            let (mx, my) = (x0 + f32::from(l.bounds.origin.x), y0 + f32::from(l.bounds.origin.y));
                            let (mw, mh) = (f32::from(l.bounds.size.width), f32::from(l.bounds.size.height));
                            let (bg, border) = palette.raised();
                            let pop_w = char_w * pop_scale();
                            // A change's old and new lines are code.
                            let pm = Metrics { line_h: l.row_h, ..if matches!(details_kind, Some(Details::Change)) { m } else { pm } };
                            lenz_gpui::popup::surface(window, mx, my, mw, mh, &palette);
                            let menu = Bounds { origin: gpui::point(px(mx), px(my)), size: l.bounds.size };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: menu }), |window| {
                                if let Some(title) = &l.heading {
                                    let heading = Font { weight: gpui::FontWeight::BOLD, ..ui.font.clone() };
                                    lenz_gpui::text(window, cx, Metrics { font: &heading, line_h: pop_h(), ..pm }, mx + 12.0, my + 12.0, title, palette.fg);
                                    if let Some(_query) = &l.query {
                                        let fy = my + pop_h() + 20.0;
                                        let fw = (mw - 24.0).max(0.0);
                                        lenz_gpui::popup::field(window, mx + 12.0, fy, fw, pop_h() + 8.0, palette.accent, palette.bg);
                                        let cursor=modal_field.as_ref().map_or_else(Default::default, |f|f.cursor);
                                        let query=modal_field.as_ref().map_or("",|f|f.text.as_str());
                                        lenz_gpui::field::paint(lenz_gpui::field::View{text:query,cursor,bounds:Bounds{origin:gpui::point(px(mx+20.0),px(fy+4.0)),size:gpui::size(px((fw-20.0).max(0.0)),px(pop_h()))},char_w:pop_w,active:true},window, cx, pm,&palette);
                                        if query.is_empty() && recent_modal { lenz_gpui::text(window, cx, pm, mx + 22.0, fy + 4.0, "Filter projects…", palette.dim); }
                                    }
                                }
                                if details_modal {
                                    for (index,(b, &label)) in l.details_buttons(pop_w, &details_buttons).iter().zip(&details_buttons).enumerate() {
                                        let disabled = details_disabled.as_ref().is_some_and(|d| d.get(index).copied().unwrap_or(false));
                                        let destructive = match details_kind {
                                            Some(Details::Close | Details::Recovered | Details::Change) => index == 1,
                                            Some(Details::Reconcile) => matches!(index, 1 | 2),
                                            Some(Details::Replace | Details::Terminal { .. }) => index == 0,
                                            Some(Details::Checkout) => checkout_danger.get(index).copied().unwrap_or(false),
                                            _ => false,
                                        };
                                        let press = if disabled { lenz_gpui::ui::Press::Disabled } else if destructive { lenz_gpui::ui::Press::Destructive } else if index == details_primary { lenz_gpui::ui::Press::Main } else { lenz_gpui::ui::Press::Plain };
                                        lenz_gpui::ui::dialog_button(ui, window, cx, &palette, Bounds { origin: b.origin + gpui::point(px(x0), px(y0)), size: b.size }, label, pm.font_size, press);
                                    }
                                }
                                for (n, (row, line, disabled)) in l.lines.iter().enumerate().skip(l.first).take(l.visible) {
                                    let y = my + l.body_top + (n - l.first) as f32 * l.row_h;
                                    if n==0 && l.query.is_none() && let Some(field)=&modal_field {
                                        lenz_gpui::text(window, cx, pm,mx+12.0,y,"›",palette.dim);
                                        lenz_gpui::field::paint(lenz_gpui::field::View{text:&field.text,cursor:field.cursor,bounds:Bounds{origin:gpui::point(px(mx+12.0+2.0*pop_w),px(y+(l.row_h-pop_h())/2.0)),size:gpui::size(px((mw-24.0-2.0*pop_w).max(0.0)),px(pop_h()))},char_w:pop_w,active:true},window,cx,Metrics { line_h: pop_h(), ..pm },&palette);
                                        continue;
                                    }
                                    // A menu's separator: a line across, never highlighted.
                                    if (menu_modal || commands_modal || branch_chooser) && line.is_empty() {
                                        lenz_gpui::fill(window, mx + 8.0, y + l.row_h / 2.0, (mw - 16.0).max(0.0), 1.0, border);
                                        continue;
                                    }
                                    if !details_modal && *row != usize::MAX && *row == l.at {
                                        lenz_gpui::popup::row(window, mx, y, mw, l.row_h, palette.menu_selected(bg));
                                    }
                                    if (n == 0 || l.lines[n - 1].0 != *row) && let Some((_, key)) = l.shortcuts.iter().find(|(r, _)| r == row) {
                                        let kx = mx + mw - 12.0 - ui.width(key, pm.font_size, false);
                                        if lenz_content::wrap::width(key) + 3 < ((mw - 24.0) / pop_w).max(0.0) as usize / 2 { lenz_gpui::text(window, cx, pm, kx, y, key, palette.dim); }
                                    }
                                    let first_line = n == 0 || l.lines[n - 1].0 != *row;
                                    // A wrapped line keeps every character, so the space it broke at leads its next line: not drawn.
                                    let line = if details_modal && !first_line { line.strip_prefix(' ').unwrap_or(line) } else { line.as_str() };
                                    // A details text line: a section heading, a labelled line (label dimmer than its value), or text.
                                    let detail = if details_modal && first_line { code_core::chrome::detail_line(n.checked_sub(1).map(|p| l.lines[p].1.as_str()), line) } else { code_core::chrome::DetailLine::Plain };
                                    // Open Recent Project: a project's name in bold, its path and branch dim after their icons.
                                    if recent_modal && *row != usize::MAX && !*disabled {
                                        if let Some((icon, rest)) = line.strip_prefix(RECENT_PATH).map(|r| (true, r)).or_else(|| line.strip_prefix(RECENT_BRANCH).map(|r| (false, r))) {
                                            if icon { paint_folder_icon(window, mx + 14.0, y, palette.dim); } else { paint_branch_icon(window, mx + 14.0, y, palette.dim); }
                                            lenz_gpui::text(window, cx, pm, mx + 34.0, y, rest, palette.dim);
                                            continue;
                                        }
                                        if first_line {
                                            let bold = Font { weight: gpui::FontWeight::BOLD, ..ui.font.clone() };
                                            lenz_gpui::text(window, cx, Metrics { font: &bold, ..pm }, mx + 12.0, y, line, palette.fg);
                                            continue;
                                        }
                                    }
                                    let section = (branch_chooser || commands_modal) && *row == usize::MAX || detail == code_core::chrome::DetailLine::Heading;
                                    let heading = Font { weight: gpui::FontWeight::BOLD, ..ui.font.clone() };
                                    // A row with a file-type icon (New Scratch File's kinds): the icon, then its text.
                                    let icon = scratch_icons.as_ref().zip(row.checked_sub(FINDER_HEADER_ROWS)).and_then(|(icons, i)| icons.get(i).copied());
                                    if let Some(icon) = icon.filter(|_| first_line) {
                                        paint_icon(window, cx, icon_font.as_ref(), &logos, Bounds { origin: gpui::point(px(mx), px(my)), size: gpui::size(px(mw), px(mh)) }, &palette, icon, mx + 12.0, y, l.row_h);
                                    }
                                    let mx = if icon.is_some() { mx + icons::SIZE + ICON_GAP } else { mx };
                                    // Settings show their state as a check mark; every command sits right of that column.
                                    if first_line && l.marks.contains(&(*row, true)) { ui.icon(window, cx, mx + 10.0, y, l.row_h, lenz_gpui::icons::CHECK, ui_scale(14.0), palette.readable_on(palette.accent, bg)); }
                                    else if first_line && let Some(sign) = menu_signs.get(*row).copied().flatten() { ui.icon(window, cx, mx + 10.0, y, l.row_h, sign, ui_scale(14.0), if *disabled { palette.dim } else { palette.ink(bg).secondary }); }
                                    let mx = if *row == usize::MAX { mx } else if menu_signed { mx + ui_scale(20.0) } else if l.marks.is_empty() { mx } else { mx + 2.0 * pop_w };
                                    // A branch row: its mark in its own colour (the current one and a star in the accent) after its
                                    // folder's indent, its name in a column of its own; a Show more row a link.
                                    let (line, mx) = match (branch_chooser && *row != usize::MAX && *row >= FINDER_HEADER_ROWS && first_line).then_some(line) {
                                        Some(text) => {
                                            let trimmed = text.trim_start_matches(' ');
                                            let lead = text.len() - trimmed.len();
                                            let found = code_core::branches::MARKS.iter().find_map(|m| trimmed.strip_prefix(m).map(|rest| (*m, rest.strip_prefix(' ').unwrap_or(rest))));
                                            // a blank mark is two spaces of its own: the text after it lines up with the names
                                            let (mark, rest, indent) = match found { Some((m, rest)) => (m, rest, lead), None => ("", trimmed, lead.saturating_sub(2)) };
                                            let at = mx + 12.0 + indent as f32 * pop_w;
                                            if !mark.is_empty() {
                                                let tone = if matches!(mark, "●" | "★") { palette.readable_on(palette.accent, bg) } else { palette.readable_on(palette.dim, bg) };
                                                let icon = match mark { "●" => Some(lenz_gpui::icons::CHECK), "▸" => Some(lenz_gpui::icons::CHEVRON_RIGHT), "▾" => Some(lenz_gpui::icons::CHEVRON_DOWN), "⎇" => Some(lenz_gpui::icons::GIT_BRANCH), "◆" => Some(lenz_gpui::icons::TAG), "⧉" => Some(lenz_gpui::icons::FOLDER), _ => None };
                                                match icon {
                                                    Some(icon) => ui.icon(window, cx, at, y, pop_h(), icon, pm.font_size + 1.0, tone),
                                                    None => lenz_gpui::text(window, cx, m, at, y, mark, tone),
                                                }
                                            }
                                            if mark.is_empty() && rest.starts_with("Show ") && rest.ends_with(" more…") {
                                                lenz_gpui::text(window, cx, pm, at + 3.0 * pop_w, y, rest, palette.readable_on(palette.accent, bg));
                                                continue;
                                            }
                                            (rest, at + 3.0 * pop_w - 12.0)
                                        }
                                        None => (line, mx),
                                    };
                                    // A row that opens a further menu: its chevron at the right edge.
                                    let line = match line.strip_suffix(" ›").filter(|_| menu_modal) {
                                        Some(line) => { ui.icon(window, cx, f32::from(menu.right()) - 12.0 - ui_scale(14.0), y, l.row_h, lenz_gpui::icons::CHEVRON_RIGHT, ui_scale(14.0), palette.ink(bg).secondary); line }
                                        None => line,
                                    };
                                    // A details line's label, up to its colon, is dimmer than its value.
                                    let (label, line) = match detail { code_core::chrome::DetailLine::Labelled(end) => (line.get(..end).unwrap_or_default(), line.get(end..).unwrap_or(line)), _ => ("", line) };
                                    if !label.is_empty() { lenz_gpui::text(window, cx, pm, mx + 12.0, y, label, palette.readable_on(palette.dim, bg)); }
                                    let mx = mx + ui.width(label, pm.font_size, false);
                                    lenz_gpui::text(window, cx, if section { Metrics { font: &heading, ..pm } } else { pm }, mx + 12.0, y, line, if *row == usize::MAX { palette.readable_on(palette.dim, bg) } else if *disabled { palette.dim } else if theme_chooser && *row < THEME_HEADER_ROWS { palette.accent } else { palette.fg });
                                }
                                lenz_gpui::popup::scrollbar(window, mx, my + l.body_top, mw, l.visible as f32 * l.row_h, lenz_gpui::popup::Scrolled { total: l.lines.len(), first: l.first, visible: l.visible }, &palette);
                                if !l.footer.is_empty() {
                                    let y = my + l.body_top + l.visible as f32 * l.row_h + if l.heading.is_some() { 8.0 } else { 0.0 };
                                    lenz_gpui::fill(window, mx + 8.0, y, (mw - 16.0).max(0.0), 1.0, border);
                                    for (i, text) in l.footer.iter().enumerate() {
                                        lenz_gpui::text(window, cx, pm, mx + 12.0, y + 1.0 + i as f32 * l.row_h, text, palette.readable_on(palette.dim, bg));
                                    }
                                }
                                // About's logo, right of its short lines, when the box has room for it.
                                if let Some(logo) = about_logo.as_ref().filter(|_| mw >= 520.0 && mh >= 160.0) {
                                    let at = Bounds { origin: gpui::point(px(mx + mw - 112.0), px(my + 12.0)), size: gpui::size(px(96.0), px(96.0)) };
                                    let _ = window.paint_image(menu, at, Default::default(), logo.clone(), 0, false);
                                }
                            });
                        }
                        if let Some((b, layout, top)) = &doc_frame {
                            let (bx, by, bw, bh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                            lenz_gpui::popup::surface_on(window, bx, by, bw, bh, &palette, palette.sidebar_bg);
                            let area = Bounds { origin: gpui::point(px(bx), px(by)), size: b.size };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: area }), |window| layout.paint(window, cx, area, *top, None, None, |_, _, _| {}));
                        }
                        if let Some((b, lines)) = &signature_frame {
                            let (mx, my, mw, mh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                            let bg = palette.raised().0;
                            lenz_gpui::popup::surface(window, mx, my, mw, mh, &palette);
                            let clip = Bounds { origin: gpui::point(px(mx), px(my)), size: b.size };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                                for (i, (text, active, dim)) in lines.iter().enumerate() {
                                    let y = my + 2.0 + i as f32 * line_h();
                                    if let Some((before, param)) = active.as_ref().and_then(|r| Some((text.get(..r.start)?, text.get(r.clone())?))) {
                                        let start = before.chars().count() as f32;
                                        lenz_gpui::fill(window, mx + (start + 1.0) * char_w, y, param.chars().count() as f32 * char_w, line_h(), palette.menu_selected(bg));
                                    }
                                    lenz_gpui::text(window, cx, m, mx + char_w, y, text, if *dim { palette.dim } else { palette.fg });
                                }
                            });
                        }
                        if let Some((b, rows, doc)) = &completion_frame {
                            let (mx, my, mw, mh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                            let (bg, border) = palette.raised();
                            lenz_gpui::popup::surface(window, mx, my, mw, mh, &palette);
                            let clip = Bounds { origin: gpui::point(px(mx), px(my)), size: b.size };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                                for (i, ((label, detail, selected, unavailable), matches, kind, group)) in rows.iter().enumerate() {
                                    let y = my + 2.0 + i as f32 * line_h();
                                    if *group { lenz_gpui::fill(window, mx, y, mw, 1.0, border); }
                                    if *selected { lenz_gpui::popup::row(window, mx, y, mw, line_h(), palette.menu_selected(bg)); }
                                    let colors: Vec<_> = matches.iter().cloned().map(|range| (range, palette.accent)).collect();
                                    let label_x = mx + 2.0 * char_w;
                                    let kind = kind.unwrap_or("");
                                    let kind_width = (kind.chars().count() as f32 + 2.0) * char_w;
                                    let kind_x = (mx + mw - kind_width).max(mx + mw * 0.55);
                                    // a long label stops short of the kind column rather than running under it
                                    let label_w = if kind.is_empty() { mw } else { (kind_x - label_x).max(0.0) };
                                    let label_clip = Bounds { origin: gpui::point(px(label_x), px(y)), size: gpui::size(px(label_w), px(line_h())) };
                                    let shaped = window.with_content_mask(Some(gpui::ContentMask { bounds: label_clip }), |window| lenz_gpui::colored_text(window, cx, m, if *unavailable {palette.dim} else {palette.fg}, label_x, y, label, &colors, &[]));
                                    let end = label_x + shaped.map_or(label.chars().count() as f32 * char_w, |line| f32::from(line.width));
                                    if !kind.is_empty() {
                                        lenz_gpui::text(window, cx, m, kind_x + char_w, y, kind, palette.dim);
                                    }
                                    let right = mx + mw - kind_width;
                                    if !detail.is_empty() && end + 3.0 * char_w < right {
                                        let detail_clip = Bounds {origin:gpui::point(px(end+2.0*char_w),px(y)), size:gpui::size(px((right-end-2.0*char_w).max(0.0)),px(line_h()))};
                                        window.with_content_mask(Some(gpui::ContentMask{bounds:detail_clip}), |window| lenz_gpui::text(window,cx,m,end+2.0*char_w,y,detail,palette.dim));
                                    }
                                }
                            });
                            if let Some((total, selected)) = completion_list.filter(|(total, _)| *total > rows.len() && !rows.is_empty()) {
                                let first = selected.saturating_sub(rows.len() - 1).min(total - rows.len());
                                lenz_gpui::popup::scrollbar(window, mx, my + 2.0, mw, rows.len() as f32 * line_h(), lenz_gpui::popup::Scrolled { total, first, visible: rows.len() }, &palette);
                            }
                            if let Some((d, layout, top)) = doc {
                                let (dx, dy, dw, dh) = (x0 + f32::from(d.origin.x), y0 + f32::from(d.origin.y), f32::from(d.size.width), f32::from(d.size.height));
                                lenz_gpui::fill(window, dx - 1.0, dy - 1.0, dw + 2.0, dh + 2.0, border);
                                lenz_gpui::fill(window, dx, dy, dw, dh, bg);
                                let clip = Bounds { origin: gpui::point(px(dx), px(dy)), size: d.size };
                                window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                                    if let Some(layout)=layout {layout.paint(window, cx, clip, *top, None, None, |_, _, _| {});}
                                    else {lenz_gpui::text(window,cx,m,dx+char_w,dy+2.0,"Loading documentation…",palette.dim);}
                                });
                            }
                        }
                        if let Some((b, rows, reason)) = &code_actions_frame {
                            let (mx, my, mw, mh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                            let bg = palette.raised().0;
                            lenz_gpui::popup::surface(window, mx, my, mw, mh, &palette);
                            let clip = Bounds { origin: gpui::point(px(mx), px(my)), size: b.size };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                                for (i, (label, _, selected, unavailable)) in rows.iter().enumerate() {
                                    let y = my + 2.0 + i as f32 * line_h();
                                    if *selected { lenz_gpui::popup::row(window, mx, y, mw, line_h(), palette.menu_selected(bg)); }
                                    lenz_gpui::text(window, cx, m, mx + 2.0 * char_w, y, label, if *unavailable { palette.dim } else { palette.fg });
                                }
                                if let Some((total, selected)) = code_actions_list.filter(|(total, _)| *total > rows.len() && !rows.is_empty()) {
                                    let first = selected.saturating_sub(rows.len() - 1).min(total - rows.len());
                                    lenz_gpui::popup::scrollbar(window, mx, my + 2.0, mw, rows.len() as f32 * line_h(), lenz_gpui::popup::Scrolled { total, first, visible: rows.len() }, &palette);
                                }
                                if let Some(reason) = reason { lenz_gpui::text(window, cx, m, mx + 2.0 * char_w, my + 2.0 + rows.len() as f32 * line_h(), reason, palette.dim); }
                            });
                        }
                        if let Some((b, lead, rows)) = &context {
                            let (mx, my, mw, mh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                            let (bg, border) = palette.raised();
                            lenz_gpui::popup::surface(window, mx, my, mw, mh, &palette);
                            let clip = Bounds { origin: gpui::point(px(mx), px(my)), size: b.size };
                            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                                for (top, h, row) in rows {
                                    let y = y0 + top;
                                    match row {
                                        None => lenz_gpui::fill(window, mx + 8.0, y + h / 2.0, (mw - 16.0).max(0.0), 1.0, border),
                                        Some((icon, sign, label, key, enabled, highlighted, opens)) => {
                                            if *highlighted { lenz_gpui::popup::row(window, mx, y, mw, *h, palette.menu_selected(bg)); }
                                            if let Some(icon) = icon { paint_icon(window, cx, icon_font.as_ref(), &logos, clip, &palette, *icon, mx + ui_scale(16.0), y, *h); }
                                            let ink = palette.ink(if *highlighted { palette.menu_selected(bg) } else { bg });
                                            if let Some(sign) = sign { ui.icon(window, cx, mx + ui_scale(13.0), y, *h, *sign, ui_scale(15.0), if *enabled { ink.secondary } else { ink.disabled }); }
                                            ui.text(window, cx, mx + ui_scale(16.0) + lead, y, *h, label, ui_size(), false, if *enabled { ink.strong } else { ink.disabled });
                                            if let Some(key) = key { ui.text(window, cx, mx + mw - ui_scale(16.0) - ui.width(key, ui_scale(12.0), false), y, *h, key, ui_scale(12.0), false, ink.secondary); }
                                            if *opens { ui.icon(window, cx, mx + mw - ui_scale(26.0), y, *h, lenz_gpui::icons::CHEVRON_RIGHT, ui_scale(14.0), ink.secondary); }
                                        }
                                    }
                                }
                            });
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            ))
    }
}

fn wanted_image(view: &code_core::session::View<'_>) -> Option<Arc<lenz_content::image::Pixels>> {
    let image = view.snapshot().image()?;
    let pixels = image.pixels.as_ref().ok()?;
    (image.format != lenz_content::image::Format::Svg || !view.tab().image_source()).then(|| pixels.clone())
}

/// Why `tab`'s raster image cannot be shown, when it cannot (an SVG that cannot be rendered shows its source
/// instead, with the reason in the status bar), or the note a binary file shows instead of its bytes.
fn unshowable_image(view: &code_core::session::View<'_>) -> Option<String> {
    if let Some(note) = view.snapshot().source_meta().binary_note() { return Some(note); }
    let image = view.snapshot().image()?;
    if image.format == lenz_content::image::Format::Svg {
        return None;
    }
    image.pixels.as_ref().err().map(|e| format!("This {} image cannot be shown: {e}", image.format.name()))
}

/// A control of a Markdown preview under the pointer.
enum PreviewHit {
    /// An outline heading: where its section starts in the layout.
    Section(f32),
    /// A code block's Copy: the block, and the rendered byte its code starts at.
    Copy(usize, usize),
    /// The outline rail's scrollbar thumb, taken this far below its top.
    RailThumb(f32),
}

/// A Markdown preview's layout, its scroll and its visible images' textures.
type PreviewFrame = (Arc<preview::Layout>, f32, Vec<(usize, Arc<gpui::RenderImage>)>, Option<std::ops::Range<usize>>, Option<usize>, Option<preview::RailScroll>);
/// The close mark's part of a tab, at its right end, at a 13 px interface font.
const TAB_CLOSE: f32 = 26.0;

/// A tab in its bar.
struct TabCell {
    id: TabId,
    title: String,
    /// Kept: a preview tab's title is dim.
    retained: bool,
    shown: bool,
    from: f32,
    to: f32,
    dirty: bool,
    status: Option<lenz_content::branches::FileStatus>,
    recovered: bool,
    /// The host's warning (Lenz SQL's Production connections) colours the title.
    warned: bool,
    hover: bool,
}

impl TabCell {
    /// From its left edge: its marks (recovered, unsaved), its title, its Git letter, and its width.
    fn layout(&self, ui: &lenz_gpui::ui::Ui, file_icons: bool) -> (f32, f32, f32, f32) {
        let k = ui_scale(1.0);
        let marks = 12.0 * k + icon_w(file_icons);
        let title = marks + if self.recovered { 18.0 * k } else { 0.0 } + if self.dirty { 13.0 * k } else { 0.0 };
        let letter = title + ui.width(&self.title, ui_size(), false) + 8.0 * k;
        let end = self.status.map_or(letter - 4.0 * k, |s| letter + ui.width(s.letter(), ui_scale(12.0), true) + 3.0 * k);
        (marks, title, letter, end + TAB_CLOSE * k)
    }
}

/// One pane's frame to paint: where it is, its tabs (title, kept, shown, x range), and what it shows.
/// A piece of a breadcrumb bar to paint.
struct CrumbCell {
    x: f32,
    y: f32,
    w: f32,
    text: String,
    color: u32,
    bg: Option<u32>,
}

/// What painting the panes adds beside their frames: click targets and marks the view keeps for input and tests.
#[derive(Default)]
struct PaneDrawn {
    sticky_hits: Vec<(Bounds<Pixels>, u8, usize)>,
    start_hits: Vec<(Bounds<Pixels>, usize)>,
    marks: Vec<(f32, std::ops::Range<usize>, u32, u8)>,
    folds: Vec<(f32, bool)>,
    #[cfg(feature = "test-support")]
    markers: Vec<(char, u32)>,
    #[cfg(feature = "test-support")]
    runs: Vec<(u8, usize, char, u32)>,
    #[cfg(feature = "test-support")]
    debug: Vec<(u8, usize, char, u32)>,
    #[cfg(feature = "test-support")]
    marks_painted: Vec<(u8, code_core::index::Mark)>,
    #[cfg(feature = "test-support")]
    scrollbars: Vec<PaintedScrollbar>,
}

struct PaneFrame {
    relative_caret: Option<usize>,
    /// The row of the pointer of a canvas's stop, in lines from the pane's top.
    pointer: Option<f32>,
    inline: Vec<inline_diagnostics::Annotation>,
    csv: Option<csv::Frame>,
    geom: PaneGeom,
    preview_button: Option<(Bounds<Pixels>, code_core::session::Action)>,
    /// The pane's find box, when its tab has a find.
    find: Option<FindBox>,
    /// The focused pane while split (its shown tab is marked).
    focused: bool,
    tabs: Vec<TabCell>,
    /// Where the tabs end: at the buttons right of them.
    tab_end: f32,
    rows: Vec<TextRow>,
    /// Sticky lines over the top rows (syntax colours only), each with its fold mark (collapsed) when it starts one.
    sticky: Vec<(TextRow, Option<bool>)>,
    /// The sticky lines' underlines and strikethroughs: row, display range, colour, modifier bits.
    sticky_decor: Vec<(f32, std::ops::Range<usize>, u32, u8)>,
    /// Fold marks: row, collapsed, drawn bright.
    marks: Vec<(usize, bool, bool)>,
    /// Bookmarks on text rows and on sticky lines: row (in lines from the top) and key.
    bookmarks: Vec<(f32, Option<char>)>,
    sticky_bookmarks: Vec<(f32, Option<char>)>,
    comparison_marks: Vec<(f32, Option<char>)>,
    /// The marks of a canvas's stop or of the Walkthrough in the pane's tab, and the rows of their lit lines.
    agent: code_core::agent_marks::AgentMarks,
    lit: Vec<f32>,
    /// The draft's change markers on text rows: row, its letter, and the letter's colour.
    change_marks: Vec<(f32, char, u32)>,
    /// The same on the sticky lines pinned over them.
    sticky_change: Vec<(f32, char, u32)>,
    /// Test run controls: row (in lines from the top, sticky lines included), 0-based line, glyph and colour.
    runs: Vec<(f32, usize, code_core::test_results::Mark, u32)>,
    /// Breakpoints and the execution point: row (as `runs`), mark and colour.
    debug: Vec<(f32, code_core::session::DebugMark, u32)>,
    /// The row of the line under the pointer, where a click would add a breakpoint (none: no pointer there, or the
    /// line has one).
    debug_ghost: Option<f32>,
    /// Hierarchy markers: row (as `runs`) and the line's arrows.
    hier: Vec<(f32, code_core::index::Mark)>,
    /// The linked identifier's row and display range.
    link: Option<(f32, std::ops::Range<usize>)>,
    /// Underlines (mutable) and strikethroughs (deprecated): row, display range, colour, modifier bits.
    decor: Vec<(f32, std::ops::Range<usize>, u32, u8)>,
    hscroll: f32,
    row_parts: Vec<Vec<(std::ops::Range<usize>, f32)>>,
    sticky_parts: Vec<Vec<(std::ops::Range<usize>, f32)>>,
    picture: Option<(Arc<gpui::RenderImage>, (u32, u32))>,
    markdown: Option<PreviewFrame>,
    pending: bool,
    unshowable: Option<String>,
    hint: Option<&'static str>,
    /// The welcome screen's rows, in pixels from the text area's corner.
    start: Vec<StartRow>,
    ui: lenz_gpui::ui::Ui,
    /// Blame annotations: row, label, age shade (`None`: not committed), of the hovered commit.
    ann: Vec<(f32, String, Option<f32>, bool)>,
    /// The scrollbar's thumb (start, size) and each marked track cell with its mark's kind.
    scrollbar: DrawnBar,
    /// The Walkthrough, in its pane.
    #[cfg(feature = "ai")]
    walk: Option<std::rc::Rc<walk::WalkLayout>>,
}

/// A scrollbar as drawn: its thumb (start, size) and each marked track cell with its mark's kind.
type DrawnBar = (Option<(f32, f32)>, Vec<(usize, MarkKind)>);
/// For tests: a pane's scrollbar as painted: its pane, thumb (start, size) and mark kinds top to bottom.
#[cfg(feature = "test-support")]
pub type PaintedScrollbar = (u8, Option<(f32, f32)>, Vec<MarkKind>);

/// One pane's content, as [`ReaderView::pane_frame`] prepared it, in a view whose corner is at `(x0, y0)`: its blame,
/// run-control and hierarchy columns, scrollbar, text rows and their marks, an image or a preview, the sticky lines,
/// the find box and the Preview switch. Nothing outside the pane: no tab bar, breadcrumbs or status bar.
#[allow(clippy::too_many_arguments)]
fn paint_pane(window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, m: Metrics<'_>, palette: &lenz_content::theme::Palette, (x0, y0): (f32, f32), char_w: f32, f: &PaneFrame, preview_hover: Option<(u8, usize)>, mut record_problem: impl FnMut(Bounds<Pixels>, u32)) {
    let g = &f.geom;
    let m = Metrics { num_w: g.gutter(), ..m };
    let text = Bounds { origin: gpui::point(px(x0) + g.text.origin.x, px(y0) + g.text.origin.y), size: g.text.size };
    let (tx, ty, tw) = (f32::from(text.origin.x), f32::from(text.origin.y), f32::from(text.size.width));
    if g.ann > 0.0 {
        // The blame column: each line's date and author on its commit's age shade.
        let (ax, aw) = (tx - g.ann, g.ann - 2.0);
        lenz_gpui::fill(window, ax, ty, g.ann, f32::from(text.size.height), palette.gutter_bg);
        let column = Bounds { origin: gpui::point(px(ax), px(ty)), size: gpui::size(px(aw), text.size.height) };
        window.with_content_mask(Some(gpui::ContentMask { bounds: column }), |window| {
            for (y, label, shade, hot) in &f.ann {
                let bg = match (shade, hot) {
                    (_, true) => palette.blame_new,
                    (Some(s), false) => lenz_content::theme::mix(palette.gutter_bg, palette.blame_new, *s * 0.6),
                    (None, false) => palette.gutter_bg,
                };
                lenz_gpui::fill(window, ax, ty + y * m.line_h, aw, m.line_h, bg);
                lenz_gpui::text(window, cx, m, ax + 6.0, ty + y * m.line_h, label, if *hot || shade.is_some() { palette.fg } else { palette.dim });
            }
        });
    }
    if g.run > 0.0 {
        // The test run controls' column, left of the blame column (when shown) and the gutter.
        let rx = tx - g.ann - g.run;
        let column = Bounds { origin: gpui::point(px(rx), px(ty)), size: gpui::size(px(g.run), text.size.height) };
        let cx_ = rx + g.run / 2.0;
        window.with_content_mask(Some(gpui::ContentMask { bounds: column }), |window| {
            for &(row, _, mark, color) in &f.runs {
                paint_run_mark(window, cx_, ty + (row + 0.5) * m.line_h, m.line_h, mark, color);
            }
        });
    }
    if g.hier > 0.0 {
        // The hierarchy markers' column, left of the run controls': ↑ in its left half, ↓ in its right.
        let hx = tx - g.ann - g.run - g.hier;
        let column = Bounds { origin: gpui::point(px(hx), px(ty)), size: gpui::size(px(g.hier), text.size.height) };
        let glyph_x = |half: f32| hx + g.hier * half - char_w / 2.0;
        window.with_content_mask(Some(gpui::ContentMask { bounds: column }), |window| {
            for &(row, mark) in &f.hier {
                if mark.up { lenz_gpui::text(window, cx, m, glyph_x(0.25), ty + row * m.line_h, "↑", palette.accent); }
                if mark.down { lenz_gpui::text(window, cx, m, glyph_x(0.75), ty + row * m.line_h, "↓", palette.accent); }
            }
        });
    }
    if g.bar_strip.size.width > px(0.0) {
        // The scrollbar: its track, the thumb, and over both each marked cell (the caret a 1 px line).
        let (sx, sy, sw, sh) = (x0 + f32::from(g.bar_strip.origin.x), y0 + f32::from(g.bar_strip.origin.y), f32::from(g.bar_strip.size.width), f32::from(g.bar_strip.size.height));
        lenz_gpui::fill(window, sx, sy, sw, sh, scrollbar::track_color(palette));
        if let Some((start, size)) = f.scrollbar.0 { lenz_gpui::fill(window, sx + 2.0, sy + start, sw - 4.0, size, scrollbar_thumb_color(palette)); }
        let cell_h = sh / track_cells(sh).max(1) as f32;
        for &(cell, kind) in &f.scrollbar.1 {
            let (y, h) = if kind == MarkKind::Caret { (sy + cell as f32 * cell_h + 1.0, 1.0) } else { (sy + cell as f32 * cell_h, 3.0) };
            lenz_gpui::fill(window, sx + 1.0, y, sw - 2.0, h, scrollbar_mark_color(kind, palette));
        }
    }
    window.with_content_mask(Some(gpui::ContentMask { bounds: text }), |window| {
        if let Some(csv) = &f.csv { csv.paint(window, cx, m, palette); }
        if let Some(hint) = f.hint {
            lenz_gpui::text(window, cx, m, tx + 24.0, ty + 24.0, hint, palette.dim);
        }
        paint_start(window, cx, popup_metrics(&f.ui), &f.ui, palette, tx, ty, &f.start);
        for y in &f.lit { lenz_gpui::fill(window, tx, ty + y * m.line_h, tw, m.line_h, f.agent.ground); }
        // The line the program is stopped on, the full width on the accent's tint; a breakpoint's faintly in red.
        use code_core::session::debug_text;
        for &(row, mark, _) in &f.debug {
            let tint = match mark {
                code_core::session::DebugMark::Execution { .. } => Some(debug_text::execution_ground(palette)),
                code_core::session::DebugMark::Breakpoint { enabled: true, muted: false, .. } => Some(debug_text::breakpoint_ground(palette)),
                _ => None,
            };
            if let Some(tint) = tint { lenz_gpui::fill(window, tx, ty + row * m.line_h, tw, m.line_h, tint); }
        }
        // The line a canvas or the Walkthrough is at has its number in the text's colour.
        let bright = lenz_content::theme::Palette { num_fg: palette.fg, ..*palette };
        // A breakpoint, the stop, or where a click would add a breakpoint stands in its line number's place.
        let marked = |y: f32| f.debug_ghost == Some(y) || f.debug.iter().any(|(row, ..)| *row == y);
        for (i, row) in f.rows.iter().enumerate() {
            paint_source_row(window, cx, m, if f.lit.contains(&row.y) { &bright } else { palette }, text, tx, tw, f.hscroll, row, !marked(row.y), f.relative_caret, f.row_parts.get(i).map_or(&[], Vec::as_slice));
        }
        for &(row, collapsed, bright) in &f.marks {
            let color = if bright { palette.fg } else { palette.num_fg };
            lenz_gpui::text(window, cx, m, tx + m.num_w - fold_w() + 1.0, ty + row as f32 * m.line_h, if collapsed { "▸" } else { "▾" }, color);
        }
        paint_bookmarks(window, cx, m, tx + 2.0, ty, &f.bookmarks, palette.accent);
        paint_bookmarks(window, cx, m, tx, ty, &f.comparison_marks, palette.edge[2]);
        if let Some(row) = f.pointer { paint_pointer(window, tx + 1.0, ty + (row + 0.5) * m.line_h, m.font_size / 13.0, f.agent.pointer); }
        paint_change_marks(window, m, tx, ty, &f.change_marks);
        if let Some((ry, shown)) = &f.link
            && let Some(row) = f.rows.iter().find(|r| r.y == *ry)
        {
            let parts = f.rows.iter().position(|row| row.y == *ry).and_then(|i| f.row_parts.get(i)).map_or(&[][..], Vec::as_slice);
            let (a, b) = (native_x(window, m, row, parts, shown.start), native_x(window, m, row, parts, shown.end));
            let lx = lenz_gpui::text_x(m, tx, f.hscroll);
            window.with_content_mask(Some(lenz_gpui::clip(text, tx + m.num_w + 4.0, tw - m.num_w - 4.0)), |window| {
                lenz_gpui::fill(window, lx + a, ty + ry * m.line_h + m.line_h - 3.0, b - a, 1.0, palette.syntax.link);
            });
        }
        window.with_content_mask(Some(lenz_gpui::clip(text, tx + m.num_w + 4.0, tw - m.num_w - 4.0)), |window| {
            paint_decor(window, m, lenz_gpui::text_x(m, tx, f.hscroll), ty, |y| f.rows.iter().enumerate().find(|(_, r)| r.y == y).map(|(i, row)| (row, f.row_parts.get(i).map_or(&[][..], Vec::as_slice))), &f.decor, &mut record_problem);
        });
        inline_diagnostics::paint(window, cx, m, text, &f.inline, false);
        if let Some((texture, (iw, ih))) = &f.picture {
            // Fitted to the view, never enlarged, centred, over a checkerboard.
            let (aw, ah) = ((tw - 16.0).max(1.0), (f32::from(text.size.height) - 16.0).max(1.0));
            let scale = (aw / *iw as f32).min(ah / *ih as f32).min(1.0);
            let (dw, dh) = (*iw as f32 * scale, *ih as f32 * scale);
            let (ix, iy) = (tx + (tw - dw) / 2.0, ty + (f32::from(text.size.height) - dh) / 2.0);
            lenz_gpui::image::checker(window, text, (ix, iy, dw, dh));
            let area = Bounds { origin: gpui::point(px(ix), px(iy)), size: gpui::size(px(dw), px(dh)) };
            let _ = window.paint_image(text, area, Default::default(), texture.clone(), 0, false);
        }
        if let Some((layout, top, textures, selection, copied, rail)) = &f.markdown {
            layout.paint(window, cx, text, *top, selection.clone(), *copied, |window, b, at| {
                if let Some((_, t)) = textures.iter().find(|(i, _)| *i == b) {
                    let _ = window.paint_image(text, at, Default::default(), t.clone(), 0, false);
                }
            });
            layout.paint_rail(window, cx, text, *top, *rail);
        } else if f.pending {
            lenz_gpui::text(window, cx, m, tx + 24.0, ty + 24.0, "Rendering the preview…", palette.dim);
        }
        if let Some(why) = &f.unshowable {
            lenz_gpui::text(window, cx, m, tx + 24.0, ty + 24.0, why, palette.dim);
        }
        if let Some(n) = f.sticky.iter().map(|(r, _)| r.y + 1.0).reduce(f32::max) {
            lenz_gpui::fill(window, tx, ty, tw, n * m.line_h, palette.header_bg);
            for (i, (row, _)) in f.sticky.iter().enumerate() {
                paint_source_row(window, cx, m, palette, text, tx, tw, f.hscroll, row, !marked(row.y), f.relative_caret, f.sticky_parts.get(i).map_or(&[], Vec::as_slice));
            }
            window.with_content_mask(Some(lenz_gpui::clip(text, tx + m.num_w + 4.0, tw - m.num_w - 4.0)), |window| {
                paint_decor(window, m, lenz_gpui::text_x(m, tx, f.hscroll), ty, |y| f.sticky.iter().enumerate().find(|(_, (r, _))| r.y == y).map(|(i, (row, _))| (row, f.sticky_parts.get(i).map_or(&[][..], Vec::as_slice))), &f.sticky_decor, &mut record_problem);
            });
            inline_diagnostics::paint(window, cx, m, text, &f.inline, true);
            // Their own fold marks, over the marks of the rows the band hides (those are not drawn).
            for (row, fold) in &f.sticky {
                if let Some(collapsed) = fold {
                    lenz_gpui::text(window, cx, m, tx + m.num_w - fold_w() + 1.0, ty + row.y * m.line_h, if *collapsed { "▸" } else { "▾" }, palette.num_fg);
                }
            }
            lenz_gpui::fill(window, tx, ty + n * m.line_h - 1.0, tw, 1.0, palette.border);
            paint_bookmarks(window, cx, m, tx + 2.0, ty, &f.sticky_bookmarks, palette.accent);
            paint_change_marks(window, m, tx, ty, &f.sticky_change);
        }
        // Over the middle of a three-digit number's place, on every line the same.
        let mark_x = tx + 6.0 + 4.5 * char_w;
        for &(row, mark, color) in &f.debug { paint_debug_mark(window, mark_x, ty + (row + 0.5) * m.line_h, m.line_h, mark, color, palette.error); }
        if let Some(row) = f.debug_ghost {
            let mark = code_core::session::DebugMark::Breakpoint { verified: None, enabled: true, conditional: false, muted: false };
            paint_debug_mark(window, mark_x, ty + (row + 0.5) * m.line_h, m.line_h, mark, code_core::chrome::mix(palette.bg, palette.error, 0.45), palette.error);
        }
    });
    #[cfg(feature = "ai")]
    if let Some(walk) = &f.walk { walk.paint(window, cx, m.font, (x0, y0)); }
    // What floats over the text.
    window.with_content_mask(Some(gpui::ContentMask { bounds: text }), |window| {
        if let Some(b) = &f.find {
            b.paint(window, cx, m, palette, gpui::point(px(x0), px(y0)), char_w, ui);
        }
        if let Some((b, action)) = &f.preview_button {
            let hover = preview_hover.filter(|(pane, _)| *pane == f.geom.pane).map(|(_, i)| i);
            paint_switch(window, cx, m, palette, gpui::point(px(x0), px(y0)), *b, action, hover, char_w);
        }
    });
}

fn native_x(window: &Window, metrics: Metrics<'_>, row: &TextRow, parts: &[(std::ops::Range<usize>, f32)], at: usize) -> f32 {
    let Some((range, origin)) = parts.iter().rev().find(|(r, _)| r.start <= at && at <= r.end) else { return 0.0 };
    let Some(text) = row.text.get(range.clone()) else { return *origin };
    debug_assert!(text.len() <= 6144);
    let run = gpui::TextRun { len: text.len(), font: metrics.font.clone(), color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None };
    origin + f32::from(window.text_system().shape_line(text.to_owned().into(), px(metrics.font_size), &[run], None).x_for_index(at - range.start))
}

/// Open Recent Project's line markers: a project's path line and its git branch line, painted after their icons.
const RECENT_PATH: char = '\u{E000}';
const RECENT_BRANCH: char = '\u{E001}';

/// A small folder outline in a text line at (`x`, `y`): a tab over a rounded body.
fn paint_folder_icon(window: &mut Window, x: f32, y: f32, color: u32) {
    let top = y + (line_h() - 11.0) / 2.0;
    window.paint_quad(gpui::fill(Bounds { origin: gpui::point(px(x), px(top)), size: gpui::size(px(6.0), px(3.0)) }, rgb(color)).corner_radii(px(1.0)));
    window.paint_quad(gpui::outline(Bounds { origin: gpui::point(px(x), px(top + 2.0)), size: gpui::size(px(14.0), px(9.0)) }, rgb(color), gpui::BorderStyle::Solid).corner_radii(px(2.0)));
}

/// A small git-branch mark in a text line at (`x`, `y`): a trunk between two commits, and a branch joining it.
fn paint_branch_icon(window: &mut Window, x: f32, y: f32, color: u32) {
    let top = y + (line_h() - 13.0) / 2.0;
    let dot = |window: &mut Window, cx: f32, cy: f32| window.paint_quad(gpui::fill(Bounds { origin: gpui::point(px(cx - 2.0), px(cy - 2.0)), size: gpui::size(px(4.0), px(4.0)) }, rgb(color)).corner_radii(px(2.0)));
    dot(window, x + 3.0, top + 2.0);
    dot(window, x + 3.0, top + 11.0);
    dot(window, x + 11.0, top + 3.0);
    lenz_gpui::fill(window, x + 2.5, top + 2.0, 1.0, 9.0, color);
    lenz_gpui::fill(window, x + 10.5, top + 3.0, 1.0, 4.0, color);
    lenz_gpui::fill(window, x + 3.0, top + 7.0, 8.0, 1.0, color);
}

/// A command or a recent place on the welcome screen.
fn start_row_h() -> f32 { pop_h() + 14.0 }

/// What a welcome-screen row is.
#[derive(Clone, Debug, PartialEq)]
enum StartKind {
    Title,
    Text,
    Heading,
    /// A command or recent place: its badge (a glyph, or the name's initials on `tint`), raised when chosen.
    Item { selected: bool, hover: bool, badge: String, tint: Option<usize> },
}

/// A welcome-screen row: where it sits (pixels from the text area's corner), its text and its quieter detail (a
/// shortcut or a location, right-aligned).
#[derive(Clone, Debug, PartialEq)]
struct StartRow { kind: StartKind, x: f32, y: f32, w: f32, label: String, detail: String }

/// Paint the welcome screen: the name large, the tagline and tip dim, each section's heading over a rule, and each
/// row with its badge, its label and its detail at the right edge.
#[allow(clippy::too_many_arguments)]
fn paint_start(window: &mut Window, cx: &mut App, m: Metrics<'_>, ui: &lenz_gpui::ui::Ui, p: &lenz_content::theme::Palette, tx: f32, ty: f32, rows: &[StartRow]) {
    let ink = p.ink(p.bg);
    for row in rows {
        let (x, y) = (tx + row.x, ty + row.y);
        match &row.kind {
            StartKind::Title => {
                let big = Metrics { font: &ui.strong, font_size: m.font_size * 1.9, line_h: m.line_h * 1.9, num_w: m.num_w };
                lenz_gpui::text(window, cx, big, x, y, &row.label, p.fg);
            }
            StartKind::Text => lenz_gpui::text(window, cx, m, x, y, &row.label, ink.secondary),
            StartKind::Heading => {
                ui.text(window, cx, x + 8.0, y, m.line_h, &row.label, ui_scale(12.0), true, ink.secondary);
            }
            StartKind::Item { selected, hover, badge, tint } => {
                let h = start_row_h();
                if *selected || *hover {
                    let bg = if *selected { p.selected_bg } else { p.header_bg };
                    window.paint_quad(gpui::fill(Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(row.w), px(h)) }, rgb(bg)).corner_radii(px(6.0)));
                }
                // The badge: the name's initials on a colour of its own, or a command's glyph in an outline.
                let (bx, by, bs) = (x + 8.0, y + (h - 22.0) / 2.0, 22.0);
                let badge_bounds = Bounds { origin: gpui::point(px(bx), px(by)), size: gpui::size(px(bs), px(bs)) };
                let fg = match tint {
                    Some(k) => {
                        let colors = code_core::start::badge_colors(p);
                        window.paint_quad(gpui::fill(badge_bounds, rgb(colors[k % colors.len()])).corner_radii(px(5.0)));
                        p.bg
                    }
                    None => ink.secondary,
                };
                let top = y + (h - m.line_h) / 2.0;
                if tint.is_none() { ui.icon(window, cx, bx + 3.0, y, h, badge.chars().next().unwrap_or(' '), 16.0, fg); }
                else { ui.text(window, cx, bx + (bs - ui.width(badge, ui_scale(11.0), true)) / 2.0, y, h, badge, ui_scale(11.0), true, fg); }
                lenz_gpui::text(window, cx, m, x + 40.0, top, &row.label, ink.strong);
                let small = ui_scale(12.0);
                ui.text(window, cx, x + row.w - 12.0 - ui.width(&row.detail, small, false), y, h, &row.detail, small, false, ink.secondary);
            }
        }
    }
}

fn display_number(number: u32, relative_caret: Option<usize>) -> u32 {
    relative_caret.filter(|&caret| number > 0 && number as usize != caret.saturating_add(1))
        .map_or(number, |caret| number.abs_diff(caret.saturating_add(1).min(u32::MAX as usize) as u32))
}

#[allow(clippy::too_many_arguments)]
fn paint_source_row(window: &mut Window, cx: &mut App, metrics: Metrics<'_>, palette: &lenz_content::theme::Palette, bounds: Bounds<Pixels>, x: f32, width: f32, scroll: f32, row: &TextRow, numbered: bool, relative_caret: Option<usize>, parts: &[(std::ops::Range<usize>, f32)]) {
    for (i, (part, origin)) in parts.iter().enumerate() {
        let cut = |range: &std::ops::Range<usize>| {
            let (start, end) = (range.start.max(part.start), range.end.min(part.end));
            (start < end).then(|| start - part.start..end - part.start)
        };
        let fragment = TextRow {
            y: row.y, number: if i == 0 && numbered { display_number(row.number, relative_caret) } else { 0 },
            text: row.text.get(part.clone()).unwrap_or_default().to_owned(),
            fg: row.fg.iter().filter_map(|(r, c)| Some((cut(r)?, *c))).collect(),
            bg: row.bg.iter().filter_map(|(r, c)| Some((cut(r)?, *c))).collect(),
            selected: row.selected.as_ref().and_then(cut),
            caret: row.caret.filter(|at| part.start <= *at && (*at < part.end || i + 1 == parts.len() && *at == part.end)).map(|at| at - part.start),
            extra: row.extra.iter().filter_map(|(range, caret)| {
                let range = cut(range).unwrap_or(0..0);
                let caret = caret.filter(|at| part.start <= *at && (*at < part.end || i + 1 == parts.len() && *at == part.end)).map(|at| at - part.start);
                (caret.is_some() || !range.is_empty()).then_some((range, caret))
            }).collect(),
        };
        debug_assert!(fragment.text.len() <= 6144);
        lenz_gpui::paint_row(window, cx, metrics, palette, bounds, x, width, scroll - origin, &fragment, palette.num_fg);
    }
}

/// The pointer of a canvas's stop, an arrow with its left end at `x` and its middle at `y`.
fn paint_pointer(window: &mut Window, x: f32, y: f32, scale: f32, color: u32) {
    let at = |dx: f32, dy: f32| gpui::point(px(x + dx * scale), px(y + dy * scale));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(at(0.0, -3.5));
    for (dx, dy) in [(6.0, -3.5), (6.0, -5.5), (12.5, 0.0), (6.0, 5.5), (6.0, 3.5), (0.0, 3.5)] { path.line_to(at(dx, dy)); }
    path.close();
    if let Ok(path) = path.build() { window.paint_path(path, lenz_gpui::color(color)); }
}

/// Bookmark marks at the gutter's left edge (line numbers are right-aligned): the key, or a dot when it has none.
fn paint_bookmarks(window: &mut Window, cx: &mut App, m: Metrics, x: f32, ty: f32, marks: &[(f32, Option<char>)], color: u32) {
    for &(row, key) in marks {
        let glyph = key.map_or_else(|| "●".to_string(), String::from);
        lenz_gpui::text(window, cx, m, x, ty + row * m.line_h, &glyph, color);
    }
}

/// The draft change markers at the gutter's left edge: a bar beside a changed line, a wedge where lines were deleted
/// above it. Bookmarks keep the third cell, so a changed bookmarked line shows both.
fn paint_change_marks(window: &mut Window, m: Metrics, tx: f32, ty: f32, marks: &[(f32, char, u32)]) {
    let k = ui_scale(1.0);
    for &(row, glyph, color) in marks {
        let y = ty + row * m.line_h;
        if glyph == 'D' { lenz_gpui::fill(window, tx + 2.0 * k, y - 1.0, 12.0 * k, 3.0 * k, color); }
        else { lenz_gpui::fill(window, tx + 2.0 * k, y, 3.0 * k, m.line_h, color); }
    }
}

/// Underlines (mutable) and strikethroughs (deprecated) on the rows `row_at` finds by their y, drawn from `lx` (the
/// text's left edge after scrolling) under the pane top `ty`: row, display range, colour and modifier bits each.
fn paint_decor<'a>(window: &mut Window, m: Metrics, lx: f32, ty: f32, row_at: impl Fn(f32) -> Option<(&'a TextRow, &'a [(std::ops::Range<usize>, f32)])>, decor: &[(f32, std::ops::Range<usize>, u32, u8)], mut record_problem: impl FnMut(Bounds<Pixels>, u32)) {
    for (ry, r, color, mods) in decor {
        let Some((row, parts)) = row_at(*ry) else { continue };
        let x = |b: usize| native_x(window, m, row, parts, b);
        let (a, w, y) = (x(r.start), x(r.end) - x(r.start), ty + ry * m.line_h);
        if mods & code_core::decor::MUTABLE != 0 {
            lenz_gpui::fill(window, lx + a, y + m.line_h - 2.0, w, 1.0, *color);
        }
        if mods & code_core::decor::DEPRECATED != 0 {
            lenz_gpui::fill(window, lx + a, y + m.line_h / 2.0, w, 1.0, *color);
        }
        if mods & code_core::decor::PROBLEM != 0 {
            lenz_gpui::fill(window, lx + a, y + m.line_h - 2.0, w.max(2.0), 2.0, *color);
            record_problem(Bounds { origin: gpui::point(px(lx + a), px(y + m.line_h - 2.0)), size: gpui::size(px(w.max(2.0)), px(2.0)) }, *color);
        }
    }
}

/// A runtime row in `cols` cells: its name (cut in the middle past three fifths of the row), and where it lives in
/// the room left (under half the row, where a list draws a detail), giving up its start. The location goes when
/// under eight cells remain.
fn fit_runtime(name: &str, path: &str, cols: usize) -> (String, String) {
    use lenz_content::wrap::width;
    let name = code_core::branches::middle_ellipsis(name, (cols * 3 / 5).max(1));
    let room = cols.saturating_sub(width(&name) + 3).min((cols / 2).saturating_sub(4));
    let path = if room < 8 || path.is_empty() { String::new() } else if width(path) <= room { path.to_owned() } else {
        let (mut tail, mut used) = (Vec::new(), 0);
        for c in path.chars().rev() {
            let w = width(c.encode_utf8(&mut [0; 4]));
            if used + w > room - 1 { break; }
            tail.push(c);
            used += w;
        }
        std::iter::once('…').chain(tail.into_iter().rev()).collect()
    };
    (name, path)
}

/// How long a Copy button says "Copied" after copying.
const COPIED_SHOWN: std::time::Duration = std::time::Duration::from_millis(1500);

/// One segment's width in the file's source/preview switch.
const SWITCH_W: f32 = 26.0;

/// The switch's source and preview (or table) segments, either side of a 1px divider.
fn switch_segments(b: Bounds<Pixels>) -> [Bounds<Pixels>; 2] {
    let (x, y, h) = (f32::from(b.left()), b.top(), b.size.height);
    [Bounds { origin: gpui::point(px(x), y), size: gpui::size(px(SWITCH_W), h) }, Bounds { origin: gpui::point(px(x + SWITCH_W + 1.0), y), size: gpui::size(px(SWITCH_W), h) }]
}

/// Whether the rendering (the Markdown preview or the CSV table) is shown: the switch's action goes back to the source.
fn switch_rendered(action: &code_core::session::Action) -> bool {
    action.label == "Source"
}

/// The file's switch, framed like the find box: the shown mode's segment filled, the other's icon dimmer until the
/// pointer is on it, and the hovered segment's name in a small label under it.
#[allow(clippy::too_many_arguments)]
fn paint_switch(window: &mut Window, cx: &mut App, m: lenz_gpui::Metrics, palette: &lenz_content::theme::Palette, offset: gpui::Point<Pixels>, b: Bounds<Pixels>, action: &code_core::session::Action, hover: Option<usize>, char_w: f32) {
    let (ox, oy) = (f32::from(offset.x), f32::from(offset.y));
    let (x, y, w, h) = (ox + f32::from(b.left()), oy + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
    let (rendered, table, enabled) = (switch_rendered(action), action.id == CommandId::CsvTable, action.disabled.is_none());
    let shown = usize::from(rendered);
    lenz_gpui::fill(window, x, y, w, h, if hover.is_some() && enabled { palette.accent } else { palette.border });
    lenz_gpui::fill(window, x + 1.0, y + 1.0, w - 2.0, h - 2.0, palette.header_bg);
    for (i, s) in switch_segments(b).into_iter().enumerate() {
        let (sx, sw) = (ox + f32::from(s.left()), f32::from(s.size.width));
        // Inside the frame and off the divider: x+1..x+SWITCH_W, then x+SWITCH_W+1..x+w-1.
        if i == shown { lenz_gpui::fill(window, x + 1.0 + i as f32 * SWITCH_W, y + 1.0, SWITCH_W - 1.0, h - 2.0, palette.selected_bg); }
        let color = if !enabled { palette.dim } else if i == shown || hover == Some(i) { palette.fg } else { palette.dim };
        paint_switch_icon(window, i, table, sx + sw / 2.0, y + h / 2.0, color);
    }
    lenz_gpui::fill(window, x + SWITCH_W, y + 1.0, 1.0, h - 2.0, palette.border);
    if let Some(i) = hover {
        let name = match (i, table) { (0, _) => "Source", (_, true) => "Table", (_, false) => "Preview" };
        let label = match (enabled, action.disabled) { (false, Some(why)) => format!("{name}: {why}"), _ if i == shown => format!("{name} (shown)"), _ => format!("Show {}", name.to_lowercase()) };
        let lw = (label.chars().count() as f32 + 2.0) * char_w;
        let (lx, ly) = (x + w - lw, y + h + 4.0);
        lenz_gpui::popup::surface(window, lx, ly, lw, m.line_h + 4.0, palette);
        lenz_gpui::text(window, cx, m, lx + char_w, ly + 2.0, &label, palette.fg);
    }
}

/// The switch's icons, drawn on whole pixels about `(cx, cy)`: source as lines of text, the preview as a page with a
/// heading, the table as a grid.
fn paint_switch_icon(window: &mut Window, segment: usize, table: bool, cx: f32, cy: f32, color: u32) {
    let fill = |window: &mut Window, x: f32, y: f32, w: f32, h: f32| lenz_gpui::fill(window, (cx + x).round(), (cy + y).round(), w, h, color);
    let rects: &[(f32, f32, f32, f32)] = match (segment, table) {
        (0, _) => &[(-6.0, -5.0, 9.0, 1.0), (-3.0, -2.0, 9.0, 1.0), (-3.0, 1.0, 6.0, 1.0), (-6.0, 4.0, 5.0, 1.0)],
        (_, false) => &[(-5.0, -6.0, 10.0, 1.0), (-5.0, 6.0, 10.0, 1.0), (-5.0, -6.0, 1.0, 13.0), (4.0, -6.0, 1.0, 13.0), (-3.0, -4.0, 6.0, 2.0), (-3.0, 0.0, 6.0, 1.0), (-3.0, 2.0, 6.0, 1.0), (-3.0, 4.0, 4.0, 1.0)],
        (_, true) => &[(-6.0, -5.0, 13.0, 1.0), (-6.0, 5.0, 13.0, 1.0), (-6.0, -5.0, 1.0, 11.0), (6.0, -5.0, 1.0, 11.0), (-6.0, -2.0, 13.0, 2.0), (-6.0, 2.0, 13.0, 1.0), (-2.0, -5.0, 1.0, 11.0), (2.0, -5.0, 1.0, 11.0)],
    };
    for &(x, y, w, h) in rects { fill(window, x, y, w, h); }
}

/// One visible line of the project tree.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeLine {
    /// The row's stable identity.
    pub path: Arc<str>,
    pub depth: usize,
    /// `Some(expanded)` for a folder.
    pub expanded: Option<bool>,
    pub icon: icons::Icon,
    pub name: String,
    pub highlight: Vec<std::ops::Range<usize>>,
    pub error: bool,
    pub selected: bool,
    /// Selected with others (Ctrl+click, Shift+click).
    pub marked: bool,
    /// A dotfile, or inside a dot-folder.
    pub hidden: bool,
    /// Its name's colour, as the core decides it (problems, untracked, ignored, hidden).
    pub tone: code_core::project::NameTone,
    /// Its Git status against HEAD, shown as a letter.
    pub status: Option<lenz_content::branches::FileStatus>,
    /// Unsaved changes in a tab: a mark independent of the Git status.
    pub dirty: bool,
    /// The steps of the Walkthrough in the file.
    #[cfg(feature = "ai")]
    pub steps: usize,
}

/// A line of the project tree as the shared tree paints it. At the row's end, right to left: the selection's check, the
/// Git status letter (its color is extra), the unsaved-draft mark and the problems mark.
fn tree_row<'a>(line: &'a TreeLine, palette: &lenz_content::theme::Palette) -> lenz_content::tree::Row<'a, icons::Icon> {
    lenz_content::tree::Row {
        id: &line.path, depth: line.depth, label: &line.name, icon: line.icon, expanded: line.expanded,
        tone: line.tone.color(palette), highlight: &line.highlight, selected: line.selected, marked: line.marked,
        ends: [line.marked.then_some(("✓", palette.fg)), line.status.map(|s| (s.letter(), s.color(palette))), line.dirty.then_some(("●", palette.accent)), line.error.then_some(("•", palette.error))],
        disabled: None,
    }
}

/// Space between an icon and the name after it.
const ICON_GAP: f32 = 6.0;

/// The logos drawn so far, by name.
type Logos = std::collections::HashMap<&'static str, Arc<gpui::RenderImage>>;

/// The width a file-type icon and its gap take before a name (none with File Icons off).
fn icon_w(file_icons: bool) -> f32 {
    if file_icons { icons::SIZE + ICON_GAP } else { 0.0 }
}

/// A file or folder icon in the [`icons::SIZE`] square at `x` on the row at `y`: its logo, else its Nerd Font glyph,
/// else a shape in its colour (a folder with a tab, a page for a file).
#[allow(clippy::too_many_arguments)]
fn paint_icon(window: &mut Window, cx: &mut App, nerd: Option<&gpui::Font>, logos: &Logos, clip: Bounds<Pixels>, p: &lenz_content::theme::Palette, icon: icons::Icon, x: f32, y: f32, h: f32) {
    let top = y + (h - icons::SIZE) / 2.0;
    if let Some(texture) = icon.logo.and_then(|l| logos.get(l.name)) {
        let at = Bounds { origin: gpui::point(px(x), px(top)), size: gpui::size(px(icons::SIZE), px(icons::SIZE)) };
        let _ = window.paint_image(clip, at, Default::default(), texture.clone(), 0, false);
        return;
    }
    let color = icon.color(p);
    match nerd {
        Some(font) => lenz_gpui::text(window, cx, Metrics { font, font_size: icons::glyph_size(icon, &font.family), line_h: h, num_w: num_w() }, x, y, &icon.glyph.to_string(), color),
        None if icon.folder => {
            lenz_gpui::fill(window, x, top + 2.0, icons::SIZE * 0.45, 3.0, color);
            lenz_gpui::fill(window, x, top + 4.0, icons::SIZE, icons::SIZE - 6.0, color);
        }
        None => lenz_gpui::fill(window, x + 2.0, top + 1.0, icons::SIZE - 4.0, icons::SIZE - 2.0, color),
    }
}

/// One visible row of the results panel: a result, or a folder or file of a project's matches.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultRow {
    pub label: String,
    /// The matches within `label`.
    pub highlights: Vec<std::ops::Range<usize>>,
    pub selected: bool,
    /// Its file changed after the search read it.
    pub stale: bool,
    /// Text colours within `label` (the first covering one wins): the match, then syntax.
    pub fg: Vec<(std::ops::Range<usize>, u32)>,
    /// Tree depth.
    pub depth: usize,
    /// A folder or file: its icon and whether it is unfolded.
    pub node: Option<(icons::Icon, bool)>,
    /// The result it shows.
    pub hit: Option<usize>,
}

fn metrics(font: &Font) -> Metrics<'_> {
    Metrics { font, font_size: font_size(), line_h: line_h(), num_w: num_w() }
}

/// Popups count their text in the code's cells, a little wider than the interface font's letters; where that font is set
/// more than a tenth larger than the code's, the cells grow with it.
fn pop_scale() -> f32 { (ui_size() / (font_size() * 1.1)).max(1.0) }
fn pop_h() -> f32 { line_h() * pop_scale() }
fn popup_metrics(ui: &lenz_gpui::ui::Ui) -> Metrics<'_> { Metrics { font: &ui.font, font_size: ui_size(), line_h: pop_h(), num_w: num_w() } }

/// The room of a right-click menu's icons, before every label; none when no entry has one.
fn context_lead(entries: &[MenuEntry]) -> f32 {
    let signed = entries.iter().any(|e| match e {
        MenuEntry::Command(id) => id.agent().is_some() || menu_icons::command(*id).is_some(),
        MenuEntry::Submenu(menu) => menu_icons::submenu(*menu).is_some(),
        _ => false,
    });
    if signed { icon_w(true).max(ui_scale(20.0)) } else { 0.0 }
}

/// A context menu row: its top, height and entry.
type MenuRow = (f32, f32, MenuEntry);
fn context_row_height(entry: MenuEntry) -> f32 { ui_scale(if matches!(entry, MenuEntry::Separator) { 9.0 } else { 26.0 }) }

/// The word (letters, digits, `_`) around byte `at` of `text`, as (start, end); the byte itself when none.
fn word_around(text: &str, at: usize) -> (usize, usize) {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let (before, after) = (text.get(..at).unwrap_or_default(), text.get(at..).unwrap_or_default());
    let start = before.char_indices().rev().take_while(|(_, c)| word(*c)).last().map_or(at, |(i, _)| i);
    let end = after.char_indices().take_while(|(_, c)| word(*c)).last().map_or(at, |(i, c)| at + i + c.len_utf8());
    (start, end)
}

fn menu_width(window_w: f32) -> f32 {
    (window_w - 32.0).clamp(0.0, 480.0 * pop_scale())
}

/// `text` in lines of at most `cols` characters, breaking between words where it can.
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let (mut lines, mut line, mut n) = (Vec::new(), String::new(), 0);
    for word in text.split_inclusive(' ') {
        if n > 0 && n + lenz_content::wrap::width(word.trim_end()) > cols {
            lines.push(std::mem::take(&mut line));
            n = 0;
        }
        for c in word.chars() {
            let width = lenz_content::wrap::width(c.encode_utf8(&mut [0; 4]));
            if n > 0 && n + width > cols {
                lines.push(std::mem::take(&mut line));
                n = 0;
            }
            line.push(c);
            n += width;
        }
    }
    lines.push(line);
    lines
}

impl Modal {
    fn is_form(&self) -> bool {
        matches!(self, Self::OpenPath { .. } | Self::Create { .. } | Self::SaveAs { .. } | Self::RenameTerminal { .. } | Self::CreateTest { .. } | Self::WorkspaceInput { .. } | Self::Relocate { .. } | Self::PasteEntry { .. } | Self::ConfirmDelete { .. } | Self::NewBranch { .. } | Self::Revision { .. } | Self::GoTo { .. } | Self::Root { .. } | Self::SqlMetadata { .. } | Self::MavenProfiles { .. })
    }

    /// The highlighted row of [`ReaderView::modal_rows`].
    pub fn at(&self) -> usize {
        match self {
            Modal::Navigation { at, .. } => *at,
            Modal::Commands { at } | Modal::AppMenu { at } | Modal::CommandGroup { at, .. } | Modal::LanguageServer { at } => *at,
            Modal::Recent { at, .. } => *at + FINDER_HEADER_ROWS,
            Modal::Themes { at, .. } => *at + THEME_HEADER_ROWS,
            Modal::ServerRuntime { at, .. } | Modal::Siblings { at, .. } | Modal::Places { at, .. } | Modal::NewScratch { at, .. } | Modal::ScratchFiles { at, .. } => *at + FINDER_HEADER_ROWS,
            Modal::Search { in_files, .. } => *in_files as usize,
            Modal::StatusDetails { .. } | Modal::Declarations { .. } | Modal::Root { .. } | Modal::SqlMetadata { .. } | Modal::MavenProfiles { .. } | Modal::OpenPath { .. } | Modal::GoTo { .. } | Modal::Mnemonic | Modal::NewBranch { .. } | Modal::Revision { .. } | Modal::Create { .. } | Modal::PasteEntry { .. } | Modal::SaveAs { .. } | Modal::RenameTerminal { .. } | Modal::CreateTest { .. } | Modal::WorkspaceInput { .. } | Modal::Relocate { .. } | Modal::ConfirmDelete { .. } => 0,
            Modal::Context { at, .. } => *at,
            Modal::Branches { at, .. } => *at + FINDER_HEADER_ROWS,
            Modal::BranchMenu { at, .. } => *at + 1,
            Modal::Keymap { at, .. } => *at + 1,
            Modal::RunDialog { .. } | Modal::Evaluate { .. } | Modal::Tools { .. } => 0,
        }
    }
}

fn dark(window: &Window) -> bool {
    matches!(window.appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark)
}

#[cfg(all(test, feature = "test-support"))]
mod tests;

impl Drop for ReaderView {
    fn drop(&mut self) { self.remember_explorer(); }
}

/// A list's first row after a wheel event: whole rows move it, the fraction waits for the next event (a trackpad's
/// small movements add up, as in the text) and is dropped at an edge so reversing responds at once.
fn list_wheel(fraction: &mut f32, delta: ScrollDelta, first: usize, max: usize) -> usize {
    if matches!(delta, ScrollDelta::Lines(_)) {
        *fraction = 0.0;
    }
    let rows = lenz_gpui::scroll::steps(fraction, lenz_gpui::scroll::pixels(delta, line_h(), 1.0).y / line_h());
    let first = first.saturating_add_signed(rows).min(max);
    lenz_gpui::scroll::clamp(fraction, first == 0, first == max);
    first
}
