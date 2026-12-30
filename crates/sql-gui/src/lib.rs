//! Lenz SQL's GPUI window: Lenz Code's whole view on the consoles folder above a resizable results pane. Lenz SQL's
//! keys reach `sql-core` first (after any open dialog of Lenz Code's or Lenz SQL's); the rest go on to Lenz Code's
//! view. The `lenz-sql` binary runs [`run`].
#![forbid(unsafe_code)]

use std::{path::PathBuf, time::Duration};

use code_core::session::{Command as Code, CommandId, Session};
use code_gui::{ReaderView, icons};
use gpui::{
    App, ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ScrollEvent, ScrollHandle, SharedString, Stateful, Subscription, Task, TitlebarOptions, Window,
    WindowHandle, WindowOptions, div, point, prelude::*, px,
};
use lenz_content::{appearance::FontPreferences, theme::{Palette, mix}, tree::Row};
use sql_core::{PickKind, colors::Inks};
use lenz_gpui::{color, tree, ui::{self, Look}};
use lenz_content::field_edit::{Command as FieldEdit, Cursor};
use sql_core::{Area, Command, Config, Dialog, Editor, Effect, Field, Form, GridMove, Move, Probe, Results, Sql, State, Statement, Stop, TextField, Tx, connections::Kind, panel::Item};

mod chart;
mod dash;
mod diagram;
mod dots;
mod frame;
mod glyphs;
#[cfg(test)]
mod tests;

/// The line between Lenz Code's view, the results pane and the Database panel; [`frame::GRIP`] is what a pointer drags.
pub(crate) const EDGE: f32 = 1.0;
/// The text fields a paint drew: each with its bounds and the caret it was drawn with.
type FieldBoxes = std::rc::Rc<std::cell::RefCell<Vec<(TextField, gpui::Bounds<gpui::Pixels>, Cursor)>>>;
/// The grid's statement, first shown row and the cursor then.
type GridScroll = (u64, usize, (usize, usize));
/// How often the run timer repaints while something runs; never when idle.
const TICK: Duration = Duration::from_millis(100);

/// A connection row's Edit mark (codicon `edit`, in Lenz Icons).
pub(crate) const EDIT_GLYPH: &str = "\u{ea73}";

/// A tooltip's text in the theme's popup: a button's keys, or a text field's whole value where its box cuts it.
struct Tip(SharedString, Palette);

impl SqlWindow {
    /// The pointer moved while it drags an edge, a column or a field's selection. The pane covers Lenz Code's view and so
    /// takes the pointer from the window's root: both listen.
    fn dragged(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field_drag_to(ev, window, cx) { return; }
        if let Some((from, cells)) = self.panel_drag {
            // The edge is the panel's left side: a drag to the left widens it.
            let by = ((from - f32::from(ev.position.x)) / lenz_gpui::cell_w(self.font_size)).round() as i32;
            let width = (i32::from(cells) + by).clamp(0, i32::from(u16::MAX)) as u16;
            if width != self.sql.panel().width { self.command(Command::PanelWidth(width), window, cx); }
            return;
        }
        if let Some((id, column, from, w)) = self.column_drag {
            self.widths.insert((id, column), (w + f32::from(ev.position.x) - from).max(3.0 * self.font_size * 0.6));
            return cx.notify();
        }
        if let Some((from, cells)) = self.bar_drag {
            // The edge is the bar's left side: a drag to the left widens it.
            let by = ((from - f32::from(ev.position.x)) / lenz_gpui::cell_w(self.font_size)).round() as i32;
            let width = (i32::from(cells) + by).clamp(0, i32::from(u16::MAX)) as u16;
            if width != self.sql.layout().bar { self.command(Command::ChartBarWidth(width), window, cx); }
            return;
        }
        let Some((from, h)) = self.resizing else { return };
        let line = self.line_h();
        let share = sql_core::layout::Layout::share_of((h + from - f32::from(ev.position.y)) / line, self.pane_room / line);
        if self.sql.layout().share != Some(share) { self.command(Command::PaneShare(share), window, cx); }
    }

    fn dropped(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.resizing = None;
        self.bar_drag = None;
        self.selecting = false;
        self.column_drag = None;
        self.panel_drag = None;
        // A click on the pane's background took the keys from where the core says they are.
        if self.focus.is_focused(window) { self.settle_focus(window, cx); }
    }
}

impl Render for Tip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        lenz_gpui::popup::dialog(div(), &self.1).debug_selector(|| "tip".into()).max_w(px(360.0)).px_2().py_1().font(gpui::font(ui::FAMILY)).text_color(color(self.1.fg)).text_size(px(12.0)).child(self.0.clone())
    }
}

/// A builder of the tooltip showing `text`.
fn tip(text: &'static str, palette: Palette) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(text.into(), palette)).into()
}

/// A connection's logo by its name, rasterized.
type Logo = (&'static str, std::sync::Arc<gpui::RenderImage>);

/// A shown row of the Database panel, owned for its paint.
struct PanelRow {
    id: String,
    depth: usize,
    label: String,
    /// A column's type, dimmed at the row's end.
    detail: String,
    /// The connection's logo, else the glyph and its colour.
    icon: Option<(Option<Logo>, String, u32)>,
    expanded: Option<bool>,
    highlight: Vec<std::ops::Range<usize>>,
    selected: bool,
    problem: bool,
    note: bool,
    tone: u32,
    /// The connection's Edit mark is shown.
    edit: bool,
}

/// Lenz SQL's keys, looked at before Lenz Code's view gets a key ([`Command::key`]).
const KEYS: [Command; 7] = [Command::ShowCommands, Command::Run, Command::RunFile, Command::Stop, Command::SwitchArea, Command::FocusPanel, Command::AskAgent];

/// Run Lenz SQL until its window closes, opening `path` (an SQL file) in it when given.
pub fn run(path: Option<PathBuf>) {
    let (fonts, notices) = lenz_content::appearance::load();
    for notice in notices { eprintln!("lenz-sql: {notice}"); }
    code_gui::use_fonts(fonts.clone());
    // Results and connection picks are kept by the file's path as Lenz Code reports it.
    let path = path.map(|p| std::path::absolute(&p).unwrap_or(p));
    gpui_platform::application().run(move |cx: &mut App| {
        let opening = open_window(cx, Config::from_env, fonts, path);
        cx.spawn(async move |cx| {
            if let Err(e) = opening.await {
                eprintln!("lenz-sql: cannot open a window: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Opening windows is asynchronous; tests wait with these.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub use lenz_gpui::testing;

/// Open Lenz SQL's window, with `path` open in Lenz Code's view; `make` builds its settings for the desktop's
/// appearance.
pub fn open_window(cx: &mut App, make: impl FnOnce(bool) -> Config + 'static, fonts: FontPreferences, path: Option<PathBuf>) -> gpui::Task<gpui::Result<WindowHandle<SqlWindow>>> {
    let options = WindowOptions {
        app_id: Some(sql_core::APP_ID.into()),
        focus: true,
        titlebar: Some(TitlebarOptions { title: Some(sql_core::APP_NAME.into()), ..Default::default() }),
        ..Default::default()
    };
    let (font, notice) = lenz_gpui::pick_mono(cx, fonts.font_family.as_deref());
    if let Some(notice) = notice { eprintln!("lenz-sql: {notice}"); }
    ui::prewarm(cx, &font);
    cx.open_window(options, move |window, cx| {
        let dark = matches!(window.appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark);
        let view = cx.new(|cx| {
            let (sql, session) = Sql::new(make(dark));
            let root = sql.consoles().to_path_buf();
            let editor = cx.new(|cx| ReaderView::new(session, Some(root), cx));
            if let Some(path) = path { editor.update(cx, |v, cx| v.host_dispatch(Code::Open(path), cx)); }
            // Every change of Lenz Code's view (a key, a click, a file opened or closed) reaches the core.
            let observed = cx.observe_in(&editor, window, |w: &mut SqlWindow, _, window, cx| {
                w.sync(cx);
                // A question that Lenz Code opened by itself (its window's close button) takes the keys.
                if w.sql.dialog().is_none() && w.editor.read(cx).modal.is_some() && w.focus.is_focused(window) { w.editor.read(cx).focus_handle().focus(window, cx); }
                // Lenz SQL's own command, chosen in Lenz Code's Search Everywhere.
                if let Some(command) = w.with_editor(cx, |sql, editor| sql.take_chosen(editor.session())) { w.command(command, window, cx); }
            });
            let replies = replies(&sql, cx);
            let line = (fonts.font_size * 1.4).round();
            let mut w = SqlWindow {
                ui: ui::Ui::new(cx),
                ui_size: fonts.ui_size(),
                sql,
                editor,
                focus: cx.focus_handle(),
                grid: (0, 0, (0, 0)),
                columns: ScrollHandle::new(),
                tabs: (ScrollHandle::new(), None),
                about: ScrollHandle::new(),
                menu: ScrollHandle::new(),
                pane_h: line * 12.0,
                pane_room: line * 30.0,
                resizing: None,
                window_h: 0.0,
                area_seen: Area::Editor,
                bar_drag: None,
                selecting: false,
                widths: Default::default(),
                column_drag: None,
                panel_top: 0,
                panel_seen: 0,
                panel_page: 1,
                panel_drag: None,
                panel_x: 0.0,
                panel_w: 0.0,
                panel_hover: None,
                menu_at: None,
                logos: Default::default(),
                logo_px: 0,
                logo_uploads: Default::default(),
                #[cfg(any(test, feature = "test-support"))]
                painted_logos: Default::default(),
                ticker: None,
                #[cfg(any(test, feature = "test-support"))]
                launched: Vec::new(),
                _replies: replies,
                _observed: observed,
                font,
                font_size: fonts.font_size,
                chart_frame: Default::default(),
                dots: Default::default(),
                chart_hover: None,
                marking: false, page: dash::Page::default(),
                field_boxes: Default::default(),
                field_drag: None,
                double_shift: Default::default(),
                diagram: Default::default(),
                kind_logos: Default::default(),
                kind_uploads: Default::default(),
                spans: Default::default(),
            };
            w.sync(cx);
            w
        });
        let editor = view.read(cx).editor.clone();
        ReaderView::host_in(&editor, window, cx);
        let focus = editor.read(cx).focus_handle();
        focus.focus(window, cx);
        view
    })
}

/// Database replies, applied as they come; Lenz Code's view takes its own session's. The test executor refuses
/// wakes from the database thread, so tests apply replies with `SqlWindow::poll`.
fn replies(sql: &Sql, cx: &mut Context<SqlWindow>) -> Task<()> {
    let events = sql.events();
    if cfg!(any(test, feature = "test-support")) { return Task::ready(()); }
    cx.spawn(async move |this, cx| {
        while let Ok(event) = events.recv().await {
            if this.update(cx, |w: &mut SqlWindow, cx| {
                w.with_editor(cx, |sql, editor| sql.receive(event, editor));
                w.tick(cx);
                cx.notify();
            }).is_err() { break; }
        }
    })
}

/// Lenz Code's view as the core sees it: commands go through the view, which keeps itself in step.
struct Hosted<'a, 'b> {
    view: &'a mut ReaderView,
    cx: &'a mut Context<'b, ReaderView>,
}

impl Editor for Hosted<'_, '_> {
    fn session(&self) -> &Session { self.view.session() }
    fn dispatch(&mut self, command: Code) { self.view.host_dispatch(command, self.cx); }
    fn modal(&self) -> bool { self.view.modal.is_some() }
}

pub struct SqlWindow {
    pub(crate) sql: Sql,
    /// Lenz Code's whole view.
    pub(crate) editor: Entity<ReaderView>,
    focus: FocusHandle,
    /// The grid's statement, first shown row, and the cursor it last showed: the rows follow the cursor when it
    /// moves, and the wheel scrolls them alone.
    grid: GridScroll,
    /// The grid's columns' sideways scroll.
    columns: ScrollHandle,
    /// The result tabs' scroll, and the statement last scrolled into view there.
    tabs: (ScrollHandle, Option<u64>),
    /// The About and value dialogs' scroll, and the lists'.
    pub(crate) about: ScrollHandle,
    menu: ScrollHandle,
    /// The results pane's height in pixels as the core's share gives it at the last draw, the room it shares with
    /// Lenz Code's view, and where a drag of its edge started (pointer y, height).
    pub(crate) pane_h: f32,
    pub(crate) pane_room: f32,
    resizing: Option<(f32, f32)>,
    /// The window's height at the last paint, for the pane's share.
    window_h: f32,
    /// The core's key area at the last render: a change by a reply (a table view's run) moves the focus too.
    area_seen: Area,
    /// Where a drag of the chart side bar's edge started (pointer x, the bar's width in cells).
    pub(crate) bar_drag: Option<(f32, u16)>,
    /// A drag over the grid extends its selection.
    selecting: bool,
    /// Grid column widths the user dragged, per statement and column, and the drag (statement, column, start x,
    /// start width).
    widths: std::collections::HashMap<(u64, usize), f32>,
    column_drag: Option<(u64, usize, f32, f32)>,
    /// The Database panel's first shown row, the reveal count it last scrolled for, its rows in view, and a drag of
    /// its edge (pointer x, width in cells then).
    pub(crate) panel_top: usize,
    panel_seen: u64,
    panel_page: usize,
    panel_drag: Option<(f32, u16)>,
    /// The panel's left edge (it is docked on the right) and width as drawn, the row under the pointer, and where
    /// the open row menu was asked for (a right-click's point; `None` from a key, under the selected row).
    panel_x: f32,
    panel_w: f32,
    panel_hover: Option<usize>,
    menu_at: Option<gpui::Point<gpui::Pixels>>,
    /// The connections' logos the panel draws, rasterized once per display scale (that scale in pixels), and the
    /// textures uploaded for them: they leave GPUI's atlas when the panel hides.
    pub(crate) logos: std::collections::HashMap<&'static str, std::sync::Arc<gpui::RenderImage>>,
    logo_px: u32,
    pub(crate) logo_uploads: lenz_gpui::image::Uploads,
    /// The logos the panel's last paint drew, top down.
    #[cfg(any(test, feature = "test-support"))]
    pub painted_logos: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
    /// Repaints the run timer while something runs.
    ticker: Option<Task<()>>,
    _replies: Task<()>,
    _observed: Subscription,
    /// Statements, values and what is typed.
    font: gpui::Font,
    font_size: f32,
    /// Everything else.
    ui: ui::Ui,
    ui_size: f32,
    /// Where the chart's X axis was last painted, and the X value under the pointer, snapped to its category or point.
    chart_frame: chart::Shared,
    dots: std::rc::Rc<dots::Dots>,
    chart_hover: Option<sql_core::chart::Spot>,
    /// Whether a mark on the chart is being dragged.
    marking: bool,
    /// The dashboard's page.
    pub(crate) page: dash::Page,
    /// The text fields the last paint drew, with the caret each was drawn with: clicks find their characters there.
    field_boxes: FieldBoxes,
    /// A drag from a click in a text field: the field and its selection's anchor.
    field_drag: Option<(TextField, usize)>,
    /// Shift tapped twice while the keys are not Lenz Code's view's, which has its own.
    double_shift: lenz_content::double_shift::DoubleShift,
    /// The schema diagram's zoom and scroll, and what the pointer does on it.
    diagram: diagram::View,
    /// The connection kinds' logos the form's cards draw, rasterized while the form is open, and their textures.
    pub(crate) kind_logos: std::collections::HashMap<&'static str, std::sync::Arc<gpui::RenderImage>>,
    pub(crate) kind_uploads: lenz_gpui::image::Uploads,
    /// The last highlighted dialog text and its spans, kept while the text stays the same.
    spans: std::cell::RefCell<(String, sql_core::highlight::Spans)>,
    /// Lenz Diff launches, recorded instead of started.
    #[cfg(any(test, feature = "test-support"))]
    pub launched: Vec<lenz_content::open::Launch>,
}

impl SqlWindow {
    /// The core state this window presents.
    pub fn sql(&self) -> &Sql {
        &self.sql
    }

    /// Lenz Code's view.
    pub fn editor(&self) -> &Entity<ReaderView> {
        &self.editor
    }

    /// The hosted session.
    pub fn session<'a>(&self, cx: &'a App) -> &'a Session {
        self.editor.read(cx).session()
    }

    /// Applies waiting database replies and editor work; the test executor does not wake on other threads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |v, cx| v.poll(cx));
        self.with_editor(cx, |sql, editor| { sql.drain(editor); sql.sync(editor); });
        cx.notify();
    }

    fn line_h(&self) -> f32 {
        (self.font_size * 1.4).round()
    }

    fn with_editor<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Sql, &mut dyn Editor) -> R) -> R {
        let editor = self.editor.clone();
        let sql = &mut self.sql;
        let r = editor.update(cx, |view, cx| f(sql, &mut Hosted { view, cx }));
        // A finished schema compare opens Lenz Diff in its own window.
        if let Some(launch) = self.sql.take_launch() {
            #[cfg(any(test, feature = "test-support"))]
            self.launched.push(launch);
            #[cfg(not(any(test, feature = "test-support")))]
            if let Err(e) = lenz_content::open::spawn(&launch) { self.sql.report(format!("Cannot start {}: {e}", launch.program)); }
        }
        r
    }

    /// Lenz Code's view changed: the core follows it (connections, results of closed files, the status item).
    fn sync(&mut self, cx: &mut Context<Self>) {
        self.with_editor(cx, |sql, editor| sql.sync(editor));
        self.tick(cx);
        cx.notify();
    }

    /// Repaints the status timer ten times a second while something runs, and stops once nothing does.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if !self.sql.busy() || self.ticker.is_some() { return; }
        self.ticker = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            match this.update(cx, |w, cx| { w.with_editor(cx, |sql, editor| sql.sync(editor)); cx.notify(); w.sql.busy() }) {
                Ok(true) => {}
                _ => {
                    let _ = this.update(cx, |w, _| w.ticker = None);
                    break;
                }
            }
        }));
    }

    /// Run a command; a refused one leaves its reason as the core's notice. Quit goes through Lenz Code's own,
    /// which asks about unsaved files.
    pub(crate) fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        // A question of Lenz Code's holds the pointer too: the pane's buttons and grid wait.
        if self.sql.dialog().is_none() && self.editor.read(cx).modal.is_some() {
            let question = self.editor.read(cx).focus_handle();
            return question.focus(window, cx);
        }
        let effect = self.with_editor(cx, |sql, editor| sql.run(command, editor).unwrap_or(Effect::None));
        if effect == Effect::Quit {
            // Lenz Code's question about unsaved files takes the keys.
            self.editor.read(cx).focus_handle().focus(window, cx);
            return self.editor.update(cx, |v, cx| v.run(CommandId::QuitAll, window, cx));
        }
        if let Some(text) = self.sql.take_clipboard() { cx.write_to_clipboard(ClipboardItem::new_string(text)); }
        self.settle_focus(window, cx);
        match self.sql.dialog() {
            // The command menu's headings are items of its list too.
            Some(Dialog::Commands { selected, .. }) => {
                let menu = self.sql.menu(self.session(cx));
                let headings = menu.iter().take(selected + 1).map(|(c, _)| sql_core::menu_group(c)).collect::<Vec<_>>();
                let groups = headings.iter().enumerate().filter(|(i, g)| *i == 0 || headings[i - 1] != **g).count();
                self.menu.scroll_to_item(selected + groups);
            }
            Some(Dialog::RowMenu { selected } | Dialog::GridMenu { selected } | Dialog::Connections { selected, .. } | Dialog::History { selected, .. }
                | Dialog::Delete { selected, .. } | Dialog::Chart { selected, .. } | Dialog::Export(sql_core::Export { selected, .. }) | Dialog::Compare(sql_core::Compare { selected, .. })
                | Dialog::RunTargets { selected, .. } | Dialog::Schemas { selected, .. } | Dialog::AgentConnections { selected } | Dialog::MatchBy { selected, .. } | Dialog::Pick(sql_core::Pick { selected, .. }))
                => self.menu.scroll_to_item(*selected),
            // The kind is the form's first item, then its fields; the buttons stay below.
            Some(Dialog::Form(form)) => match form.focus {
                Stop::Kind => self.menu.scroll_to_item(0),
                Stop::Field(field) => self.menu.scroll_to_item(1 + form.fields().iter().position(|f| *f == field).unwrap_or(0)),
                Stop::Test | Stop::Save | Stop::Cancel => {}
            },
            _ => {}
        }
        if self.sql.dialog().is_none() { self.about.set_offset(point(px(0.0), px(0.0))); }
        self.tick(cx);
        cx.notify();
    }

    /// Lenz SQL's dialogs and the result grid take keys at the window; Lenz Code's view otherwise.
    fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_keys = self.sql.dialog().is_some() || self.sql.area() != Area::Editor || self.sql.diagram().is_some();
        let target = if window_keys { self.focus.clone() } else { self.editor.read(cx).focus_handle() };
        if !target.is_focused(window) { target.focus(window, cx); }
    }

    /// Keys reach an open dialog of Lenz Code's (it keeps them) or Lenz SQL's first, then Lenz SQL's keys, then the
    /// result grid; the rest go on to Lenz Code's view.
    fn capture_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.double_shift.interrupt();
        if self.key(event, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Shift twice opens Search Everywhere from the results, a dashboard and the Database panel too.
    fn modifiers(&mut self, event: &gpui::ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = event.modifiers;
        if self.sql.dialog().is_some() || self.editor.read(cx).modal.is_some() || !self.focus.is_focused(window) { self.double_shift.reset(); }
        else if self.double_shift.update(m.shift, m.control || m.alt || m.platform || m.function, std::time::Instant::now()) { self.code(CommandId::SearchEverywhere, window, cx); }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.sql.dialog().is_none() && self.editor.read(cx).modal.is_some() { return false; }
        let k = &event.keystroke;
        let (ctrl, alt) = (k.modifiers.control || k.modifiers.platform, k.modifiers.alt);
        let key = k.key.as_str();
        let typed = k.key_char.as_deref().filter(|t| !ctrl && !alt && t.chars().count() == 1 && !t.chars().any(char::is_control));
        if let Some(dialog) = self.sql.dialog().cloned() {
            // A dialog holds every key: none reaches the results pane or Lenz Code's view under it. Stop still stops
            // a run; other chords do nothing (Ctrl+Enter is not Enter).
            if Command::Stop.key(false) == Some(chord(k).as_str()) { self.command(Command::Stop, window, cx); }
            // Run Statement again runs the choice it offered, as Enter does.
            else if matches!(dialog, Dialog::RunTargets { .. }) && Command::Run.key(false) == Some(chord(k).as_str()) { self.command(Command::MenuRun, window, cx); }
            // Alt+Down opens the Database field's dropdown, as a combo box's does.
            else if let Dialog::Form(form) = &dialog && form.focus == Stop::Field(Field::Database) && alt && !ctrl && key == "down" { self.command(Command::ListDatabases, window, cx); }
            // Delete on an unfiltered Snippets list removes the selected one.
            else if let Dialog::Pick(p) = &dialog && p.kind == PickKind::Snippets && p.filter.is_empty() && key == "delete" { self.command(Command::DeleteSnippet, window, cx); }
            // Delete on an unfiltered Sessions list ends the selected session, once asked.
            else if let Dialog::Pick(p) = &dialog && p.kind == PickKind::Sessions && p.filter.is_empty() && key == "delete" { self.command(Command::TerminateSession, window, cx); }
            else if let Some(edit) = self.field_key(&dialog, event, cx) { self.command(Command::Edit(edit), window, cx); }
            else if !ctrl && !alt { self.dialog_key(&dialog, key, typed, k.modifiers.shift, window, cx); }
            return true;
        }
        // The schema diagram covers what the other keys are for, and holds them too.
        if self.sql.diagram().is_some() { self.diagram_key(event, window, cx); return true; }
        // Keys went back to Lenz Code's view by a click there.
        // Over a page there is no text for them: they come back to the page.
        if self.sql.area() != Area::Editor && !self.focus.is_focused(window) {
            let paged = self.sql.page_in_front(self.session(cx)) && !self.session(cx).state().terminal().focused();
            if !paged || self.sql.area() == Area::Panel { self.command(Command::SwitchArea, window, cx); }
            if paged { self.focus.focus(window, cx); }
        }
        if self.sql.filtering(self.session(cx)).is_some() {
            match key {
                "escape" | "enter" => self.command(Command::EndFilter, window, cx),
                _ => if let Some(edit) = field_command(event, cx) { self.command(Command::Edit(edit), window, cx); },
            }
            return true;
        }
        // A grid cell being typed in: Enter keeps the value, Tab keeps it and moves right, Escape drops it.
        if self.sql.typing(self.session(cx)).is_some() {
            match key {
                "enter" if ctrl => self.command(Command::ApplyEdits, window, cx),
                "enter" => self.command(Command::CommitCell, window, cx),
                "tab" => { self.command(Command::CommitCell, window, cx); self.command(Command::MoveValue(GridMove::Right), window, cx); }
                "up" | "down" => {
                    self.command(Command::CommitCell, window, cx);
                    self.command(Command::MoveValue(if key == "up" { GridMove::Up } else { GridMove::Down }), window, cx);
                }
                "escape" => self.command(Command::CancelCell, window, cx),
                "s" if ctrl => self.command(Command::ApplyEdits, window, cx),
                _ => if let Some(edit) = field_command(event, cx) { self.command(Command::Edit(edit), window, cx); },
            }
            return true;
        }
        let pressed = chord(k);
        let agent = self.sql.area() == Area::Editor && self.session(cx).state().terminal().focused();
        if let Some(command) = KEYS.iter().find(|c| c.key(false) == Some(pressed.as_str()) && (!agent || c.from_terminal())) {
            // In a grid with edits, the run key applies them.
            let command = if *command == Command::Run { self.sql.run_key(self.session(cx)) } else { command.clone() };
            self.command(command, window, cx);
            return true;
        }
        if self.sql.area() == Area::Results && self.sql.board(self.session(cx)).is_some() { self.page_key(event, window, cx); return true; }
        if self.sql.area() == Area::Results { return self.result_key(key, typed, (ctrl, k.modifiers.shift), window, cx); }
        if self.sql.area() == Area::Panel { return self.panel_key(event, window, cx); }
        false
    }

    /// The Database panel's keys: Ctrl+F or typing opens its filter, which then takes the text keys while Up, Down,
    /// Page Up, Page Down and Enter move in and open its rows and Esc clears it; the tree's moves, F2 edits the selected
    /// connection, Shift+F10 or the Menu key opens its row's menu, Esc back to Lenz Code's view.
    fn panel_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &event.keystroke;
        let selected = self.sql.panel().selected();
        let plain = !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform;
        let filter = self.sql.panel().filter().is_some();
        if (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt && !k.modifiers.shift && k.key == "f" {
            self.command(Command::FilterPanel, window, cx);
            return true;
        }
        if filter {
            let command = match k.key.as_str() {
                "escape" => Some(Command::ClearPanelFilter),
                "up" | "down" | "pageup" | "pagedown" | "enter" if plain => tree::key(&k.key).map(|key| Command::PanelKey(key, self.panel_page)),
                "f2" | "f10" | "menu" | "tab" => None,
                _ => field_command(event, cx).map(Command::Edit),
            };
            if let Some(command) = command {
                self.command(command, window, cx);
                return true;
            }
        } else if let Some(text) = k.key_char.as_deref().filter(|t| plain && t.chars().count() == 1 && !t.chars().any(|c| c.is_control() || c.is_whitespace())) {
            // Typing in the panel starts its filter with what was typed.
            self.command(Command::FilterPanel, window, cx);
            self.command(Command::Edit(FieldEdit::Insert(text.to_owned())), window, cx);
            return true;
        }
        let command = if let (Some(i), true, "f2") = (selected, plain && !k.modifiers.shift, k.key.as_str()) { Command::PanelEdit(i) }
            else if plain && !k.modifiers.shift && k.key == "f4" { Command::OpenTable }
            else if plain && !k.modifiers.shift && k.key == "f3" { Command::ObjectDetails }
            else if let (Some(i), true, true) = (selected, plain, (k.key == "f10" && k.modifiers.shift) || k.key == "menu") {
                self.menu_at = None;
                Command::PanelMenu(i)
            }
            else if k.key == "escape" { Command::SwitchArea }
            else if let Some(key) = tree::key(&k.key).filter(|_| !k.modifiers.control && !k.modifiers.alt) { Command::PanelKey(key, self.panel_page) }
            else { return false };
        self.command(command, window, cx);
        true
    }

    /// The height above the panel's rows: its title, and its filter while open.
    fn panel_head(&self) -> f32 { self.head_h() * if self.sql.panel().filter().is_some() { 2.0 } else { 1.0 } }

    /// A row of the panel, and the unit its indents and marks are measured in.
    pub(crate) fn tree_h(&self) -> f32 { self.k(ui::LIST_ROW_H) }
    pub(crate) fn tree_unit(&self) -> f32 { self.k(9.0) }

    /// The panel's row under window point `y`, if one is shown there.
    fn panel_row_at(&self, y: f32) -> Option<usize> {
        let y = y - self.top_h() - self.panel_head();
        if y < 0.0 { return None; }
        let i = self.panel_top + (y / self.tree_h()) as usize;
        (i < self.sql.panel().rows().len()).then_some(i)
    }

    /// The x of a connection row's Edit mark from the panel's left edge, left of its problem's mark if it has one.
    fn edit_mark_x(&self, problem: bool) -> f32 {
        let char_w = self.tree_unit();
        self.panel_w - 2.0 * char_w - if problem { 2.0 * char_w } else { 0.0 }
    }

    /// A click in the panel's rows: a chevron expands or collapses, a connection's Edit mark edits it, a node or
    /// console opens, another row is selected.
    fn panel_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(i) = self.panel_row_at(f32::from(ev.position.y)) else { return };
        let Some(row) = self.sql.panel().rows().get(i) else { return };
        let (x, char_w) = (f32::from(ev.position.x) - self.panel_x, self.tree_unit());
        let chevron = tree::chevron(row.depth, char_w).contains(&x);
        let mark = self.edit_mark_x(row.problem.is_some());
        // A double click on a table or view opens it as a table view.
        if ev.click_count == 2 && matches!(row.item, Item::Relation(_) | Item::View(_)) && !chevron {
            self.command(Command::PanelSelect(i), window, cx);
            return self.command(Command::OpenTable, window, cx);
        }
        let command = match &row.item {
            Item::Connection(_) if (mark - 0.5 * char_w..mark + 1.5 * char_w).contains(&x) => Command::PanelEdit(i),
            _ if row.expanded.is_some() && chevron => Command::PanelToggle(i),
            _ if row.expanded.is_some() => Command::PanelActivate(i),
            Item::Console(_) | Item::Chart(_) | Item::Dashboard(_) | Item::AddConnection | Item::Problem => Command::PanelActivate(i),
            _ => Command::PanelSelect(i),
        };
        self.command(command, window, cx);
    }

    /// The Database panel: its title with Add Connection and Hide, then the tree, scrolled to show the selection when
    /// it moved.
    fn panel(&mut self, width: f32, height: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let (line_h, char_w) = (self.tree_h(), self.tree_unit());
        let page = ((height - self.panel_head()) / line_h).floor().max(1.0) as usize;
        let (len, selected, reveal) = (self.sql.panel().rows().len(), self.sql.panel().selected(), self.sql.panel().reveal());
        self.panel_top = lenz_content::tree::scroll(self.panel_top, selected.unwrap_or(0), len, page, reveal != self.panel_seen && selected.is_some());
        (self.panel_seen, self.panel_page) = (reveal, page);
        let p = self.sql.panel();
        let focus = self.sql.area() == Area::Panel;
        let logo_px = (icons::SIZE * window.scale_factor()).round() as u32;
        if logo_px != self.logo_px {
            self.logos.clear();
            self.logo_px = logo_px;
        }
        // The panel's codicons from the embedded Lenz Icons, whatever fonts are installed.
        let icon_font = lenz_gpui::icon_font(cx);
        // A codicon is an em wide: drawn a little under a logo's size, it keeps the logos' gap before the names.
        let glyph_px = 0.9 * icons::SIZE;
        let logos = &mut self.logos;
        let hover = self.panel_hover;
        // Owned for the paint closure: each shown row's parts, a connection's icon as its logo.
        let shown: Vec<_> = p.rows().iter().enumerate().skip(self.panel_top).take(page + 1).map(|(i, r)| {
            let shared = r.icon(palette);
            let logo = icons::adapt(shared).logo.and_then(|l| {
                if !logos.contains_key(l.name) && let Some(pixels) = l.rasterize(logo_px) { logos.insert(l.name, lenz_gpui::image::texture(pixels)); }
                Some((l.name, logos.get(l.name)?.clone()))
            });
            let icon = (shared.glyph != ' ').then(|| (logo, shared.glyph.to_string(), r.icon_color(palette, palette.sidebar_bg)));
            // A Production connection's row in the error colour.
            let tone = match (&r.item, self.sql.color(&r.connection)) {
                (Item::Connection(_), _) if self.sql.production(&r.connection) => palette.error,
                (Item::Connection(_), Some(c)) => c.rgb(),
                (Item::Problem, _) => palette.error,
                _ => palette.fg,
            };
            // A connection's Edit mark shows while the pointer is over its row or it is selected.
            let edit = r.is_connection() && (hover == Some(i) || Some(i) == selected);
            PanelRow { id: r.id.clone(), depth: r.depth, label: r.label.clone(), detail: r.detail.clone(), icon, expanded: r.expanded,
                highlight: p.highlight(&r.label), selected: Some(i) == selected, problem: r.problem.is_some(), note: r.item == Item::Note, tone, edit }
        }).collect();
        self.logo_uploads.keep(self.logos.values().cloned().collect(), window);
        #[cfg(any(test, feature = "test-support"))]
        let painted = { self.painted_logos.borrow_mut().clear(); self.painted_logos.clone() };
        let (sans, font_size, small, pal) = (self.ui.clone(), self.ui_size, self.k(12.0), *palette);
        let rows = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let m = lenz_gpui::Metrics { font: &sans.font, font_size, line_h, num_w: 0.0 };
            let f = tree::Frame { x: f32::from(bounds.origin.x), y: f32::from(bounds.origin.y), width: f32::from(bounds.size.width), char_w, focus,
                icon_w: icons::SIZE + 6.0, matched: (pal.accent, pal.bg) };
            let rows = shown.iter().map(|r| Row {
                id: &r.id, depth: r.depth, label: &r.label, icon: r.icon.as_ref(), expanded: r.expanded, tone: r.tone, highlight: &r.highlight,
                selected: r.selected, marked: false, ends: [r.problem.then_some(("!", pal.error)), None, None, None], disabled: r.note.then_some(""),
            });
            tree::paint(window, cx, m, &icon_font, &pal, &f, rows, |window, cx, icon, x, y| match icon {
                Some((Some((_name, texture)), ..)) => {
                    let at = gpui::Bounds { origin: gpui::point(px(x), px(y + (line_h - icons::SIZE) / 2.0)), size: gpui::size(px(icons::SIZE), px(icons::SIZE)) };
                    let _ = window.paint_image(bounds, at, Default::default(), texture.clone(), 0, false);
                    #[cfg(any(test, feature = "test-support"))]
                    painted.borrow_mut().push(_name);
                }
                Some((None, glyph, rgb)) => lenz_gpui::text(window, cx, lenz_gpui::Metrics { font: &icon_font, font_size: glyph_px, ..m }, x, y, glyph, *rgb),
                None => {}
            });
            // Each column's type, dimmed and right-aligned, shortened to the room its name leaves; a connection's Edit mark.
            for (n, r) in shown.iter().enumerate() {
                let y = f.y + n as f32 * line_h;
                let g = tree::geometry(&Row { id: "", depth: r.depth, label: "", icon: (), expanded: r.expanded, tone: 0, highlight: &[], selected: false,
                    marked: false, ends: [None; 4], disabled: None }, &f);
                let right = f.x + f.width - char_w;
                if !r.detail.is_empty() {
                    let room = right - g.label - sans.width(&r.label, font_size, false) - 2.0 * char_w;
                    let text = sans.fit(&r.detail, small, false, room);
                    if text.chars().count() > 3 || text == r.detail { sans.text(window, cx, right - sans.width(&text, small, false), y, line_h, &text, small, false, pal.ink(pal.sidebar_bg).secondary); }
                }
                if r.edit {
                    let x = f.x + f.width - 2.0 * char_w - if r.problem { 2.0 * char_w } else { 0.0 };
                    let bg = tree::background(&Row { id: "", depth: 0, label: "", icon: (), expanded: None, tone: 0, highlight: &[], selected: r.selected,
                        marked: false, ends: [None; 4], disabled: None }, focus, &pal).unwrap_or(pal.sidebar_bg);
                    lenz_gpui::fill(window, x - char_w * 0.5, y, char_w * 2.0, line_h, bg);
                    lenz_gpui::text(window, cx, lenz_gpui::Metrics { font: &icon_font, font_size: glyph_px, ..m }, x, y, EDIT_GLYPH, pal.accent);
                }
            }
        }).size_full();
        let look = Look { small: true, ..Look::default() };
        let header = div()
            .h(px(self.head_h()))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(self.k(12.0)))
            .pr(px(self.k(6.0)))
            .child(div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().font_weight(FontWeight::SEMIBOLD).text_color(color(palette.ink(palette.sidebar_bg).strong)).child("Database"))
            .child(self.tool("panel-add", glyphs::ADD, "", Command::AddConnection, look, palette, cx))
            // Refresh and Collapse All where the panel has room for them.
            .when(width >= self.k(190.0), |h| h.child(self.tool("panel-refresh", glyphs::REFRESH, "", Command::RefreshSchema, look, palette, cx)))
            .child(self.tool("panel-filter", glyphs::SEARCH, "", Command::FilterPanel, look, palette, cx))
            .when(width >= self.k(190.0), |h| h.child(self.tool("panel-collapse", glyphs::COLLAPSE_ALL, "", Command::CollapseAll, look, palette, cx)));
        div()
            .id("db-panel")
            .debug_selector(|| "db-panel".into())
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(palette.sidebar_bg))
            .child(header)
            .children(self.sql.panel().filter().map(|text| self.panel_filter(text.to_owned(), palette, cx)))
            .child(div().id("panel-rows").debug_selector(|| "panel-rows".into()).flex_1().min_h(px(0.0)).overflow_hidden().child(rows)
                .on_mouse_down(MouseButton::Left, cx.listener(Self::panel_click))
                // A right-click opens the row's connection's menu where it was clicked.
                .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let Some(i) = this.panel_row_at(f32::from(ev.position.y)) else { return };
                    this.menu_at = Some(ev.position);
                    this.command(Command::PanelMenu(i), window, cx);
                }))
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                    let hover = this.panel_row_at(f32::from(ev.position.y));
                    if hover != this.panel_hover { this.panel_hover = hover; cx.notify(); }
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered && this.panel_hover.take().is_some() { cx.notify(); }
                }))
                .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                    let dy = f32::from(ev.delta.pixel_delta(px(this.tree_h())).y);
                    let by = (dy.abs() / this.tree_h()).round().max(1.0) as usize;
                    let len = this.sql.panel().rows().len();
                    this.panel_top = if dy < 0.0 { this.panel_top + by } else { this.panel_top.saturating_sub(by) }.min(len.saturating_sub(this.panel_page));
                    cx.notify();
                    cx.stop_propagation();
                })))
    }

    /// A row of the results grid.
    pub(crate) fn grid_h(&self) -> f32 { (self.line_h() + 6.0).max(self.k(24.0)) }

    /// Whether the pane has a last row: a filter being typed, a chart's mark or its rows, more rows to fetch, or edits
    /// to apply. A mark being dragged has none yet, or the chart would move under the pointer.
    fn footer(&self, cx: &App) -> bool {
        let session = self.session(cx);
        self.sql.filtering(session).is_some() || self.sql.ready(&Command::FetchMore, session).is_ok()
            || self.sql.results(session).and_then(Results::shown).is_some_and(|s| !s.edits.is_empty() || s.plot.is_some() && s.mark.is_some() && !self.marking || s.view.only.is_some())
    }

    /// A line above the rows, and how many of them the pane takes: they leave it more than half for the rows.
    fn line_row(&self) -> f32 { self.k(24.0) }
    fn lines_most(&self) -> usize { ((self.pane_h - self.head_h()) * 0.4 / self.line_row()).floor().max(1.0) as usize }

    /// The grid rows the pane has room for: under its heading, an open transaction's row, an answer's and the grid's header, and
    /// above its last row.
    fn rows_shown(&self, cx: &App) -> usize {
        let one = |shows: bool| f32::from(u8::from(shows));
        let shown = self.sql.results(self.session(cx)).and_then(Results::shown);
        let heads = 1.0 + one(self.sql.transaction(self.session(cx)).is_some()) + one(self.footer(cx)) + one(shown.is_some_and(|s| !s.chips().is_empty()));
        let lines = shown.map_or(0, |s| s.lines(self.lines_most()).len()) as f32 * self.line_row();
        ((self.pane_h - heads * self.head_h() - lines) / self.grid_h() - 1.0).floor().max(1.0) as usize
    }

    /// The panel's filter row: its field, the placeholder while it is empty, and × to clear it.
    fn panel_filter(&self, text: String, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let empty = text.is_empty();
        let field = div().flex_1().min_w(px(0.0)).relative().flex()
            .child(self.text_box(TextField::PanelFilter, text, "text-panel-filter".into(), palette, cx))
            .when(empty, |d| d.child(div().absolute().left(px(lenz_gpui::cell_w(self.font_size))).top_0().text_color(color(palette.dim))
                .whitespace_nowrap().overflow_hidden().child(sql_core::panel::FILTER_PLACEHOLDER)));
        div()
            .id("panel-filter-row")
            .debug_selector(|| "panel-filter-row".into())
            .h(px(self.k(26.0)))
            .mb(px(self.head_h() - self.k(26.0)))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .mx(px(self.k(8.0)))
            .px_1()
            .gap_1()
            .rounded(px(5.0))
            .border_1()
            .border_color(color(palette.accent))
            .bg(color(palette.bg))
            .tooltip(tip(sql_core::panel::FILTER_HINT, *palette))
            .child(field)
            .child(ui::glyph(&self.ui, self.k(1.0), glyphs::CLOSE, 14.0).id("panel-filter-clear").debug_selector(|| "panel-filter-clear".into()).cursor_pointer().text_color(color(palette.dim))
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::ClearPanelFilter, window, cx))))
    }

    fn result_key(&mut self, key: &str, typed: Option<&str>, (ctrl, shift): (bool, bool), window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(cursor) = self.sql.results(self.session(cx)).and_then(Results::shown).map(|s| s.cursor) else { return false };
        let column = cursor.1;
        let page = self.rows_shown(cx);
        let to = match key {
            "up" => Some(GridMove::Up),
            "down" => Some(GridMove::Down),
            "pageup" => Some(GridMove::PageUp(page)),
            "pagedown" => Some(GridMove::PageDown(page)),
            "home" => Some(GridMove::First),
            "end" => Some(GridMove::Last),
            "left" => Some(GridMove::Left),
            "right" => Some(GridMove::Right),
            _ => None,
        };
        // The arrows move the chart's mark, which a chart that scrolls follows.
        if let Some(to @ (GridMove::Up | GridMove::Down | GridMove::Left | GridMove::Right)) = to && !ctrl {
            let step = Command::MoveMark { to, extend: shift };
            if self.sql.ready(&step, self.session(cx)).is_ok() {
                self.command(step, window, cx);
                self.follow_mark(cx);
                return true;
            }
        }
        // A chart that scrolls takes the keys that would move in the table it covers.
        if let (Some(to), Some(lines), false) = (to, self.chart_lines(cx), ctrl || shift)
            && let Some(first) = sql_core::chart::scroll(self.chart_frame.first.get().max(0.0) as usize, lines, to) {
            self.scroll_chart(first as f32, cx);
            return true;
        }
        let command = match (key, typed) {
            _ if ctrl && key == "c" => if shift { Command::CopyWithHeaders } else { Command::Copy },
            _ if ctrl && key == "a" => Command::SelectAllValues,
            _ if ctrl && key == "s" => Command::ApplyEdits,
            _ if ctrl => return false,
            ("f2", _) => Command::EditCell,
            ("delete", _) => Command::DeleteRows,
            ("insert", _) => Command::InsertRow,
            // Shift+F10 or the Menu key: the grid's menu under the cursor's cell.
            ("f10", _) if shift => { self.menu_at = None; Command::GridMenu { row: cursor.0, column } }
            ("menu", _) => { self.menu_at = None; Command::GridMenu { row: cursor.0, column } }
            ("enter", _) if !shift && self.sql.ready(&Command::EditCell, self.session(cx)).is_ok() => Command::EditCell,
            ("escape", _) if self.sql.ready(&Command::MarkChart(None), self.session(cx)).is_ok() => Command::MarkChart(None),
            ("escape", _) => Command::SwitchArea,
            _ if to.is_some() && shift => Command::ExtendSelection(to.unwrap_or(GridMove::Up)),
            _ if to.is_some() => Command::MoveValue(to.unwrap_or(GridMove::Up)),
            (_, Some(key)) if let Some(command) = key.chars().next().and_then(|c| self.sql.plan_key(c, self.session(cx))) => command,
            // The chart's settings as a list for the keys; the table's value in full.
            ("enter", _) if self.sql.ready(&Command::ShowTable, self.session(cx)).is_ok() => Command::ChartResult,
            ("enter", _) => Command::ViewValue,
            (_, Some("s")) if self.sql.ready(&Command::SortLines, self.session(cx)).is_ok() => Command::SortLines,
            ("space", _) => Command::FoldLine,
            (_, Some("p")) => Command::ShowPivot,
            (_, Some("s")) => Command::Sort(column),
            (_, Some("c")) if self.sql.ready(&Command::ShowTable, self.session(cx)).is_ok() => Command::ShowTable,
            (_, Some("c")) => Command::ShowChart,
            (_, Some("e")) => Command::ExportResult,
            (_, Some("k")) => Command::KeepResult,
            (_, Some("d")) => self.sql.diff_key(self.session(cx)),
            (_, Some("m")) => Command::Diff(sql_core::diff::Step::Match),
            (_, Some("r")) => Command::ShowTheseRows,
            (_, Some("S")) => Command::SaveChart,
            (_, Some("f")) => Command::FetchMore,
            (_, Some("/")) => Command::EditFilter,
            (_, Some("[")) => Command::PreviousResult,
            (_, Some("]")) => Command::NextResult,
            (_, Some("v")) => Command::ViewValue,
            (_, Some("n")) => Command::SetNull,
            (_, Some("u")) => Command::RevertEdits,
            (_, Some("g")) => Command::FollowReference,
            (_, Some("#")) => Command::CountRows,
            (_, Some("A")) => Command::FetchAll,
            (_, Some("D")) => Command::DuplicateRow,
            (_, Some("P")) => Command::PreviewChanges,
            (_, Some("F")) => Command::FilterColumn,
            (_, Some("=")) => Command::FilterByValue,
            _ => return false,
        };
        self.command(command, window, cx);
        true
    }

    /// The edit a key makes in the dialog's text field, if it goes there: the dialog keeps Enter, Escape, Tab, Up,
    /// Down, Page Up and Page Down, and the arrows, Home and End on a row other than the field's.
    /// Typing in Compare with a connection on the right still goes to the core, which says why it is refused.
    fn field_key(&self, dialog: &Dialog, event: &KeyDownEvent, cx: &mut Context<Self>) -> Option<FieldEdit> {
        let keys = match self.sql.text_field(self.session(cx)) {
            Some(view) => view.keys,
            None if matches!(dialog, Dialog::Compare(_)) => false,
            None => return None,
        };
        match event.keystroke.key.as_str() {
            "enter" | "escape" | "tab" | "up" | "down" | "pageup" | "pagedown" | "f7" => None,
            "left" | "right" | "home" | "end" if !keys => None,
            "space" if matches!(dialog, Dialog::Chart { .. }) => None,
            _ => field_command(event, cx),
        }
    }

    /// A text field drawn with its text, caret and selection, scrolled to the caret: the one taking the keys as the
    /// core has it, another (`text`) from its start. A click there places the caret, two select a word, three all of
    /// it, and a drag selects; a click in another of the form's fields focuses it first.
    fn text_box(&self, field: TextField, text: String, selector: SharedString, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = self.sql.text_field(self.session(cx)).filter(|v| v.field == field);
        let (shown, cursor, active) = match view {
            Some(v) => (v.shown.into_owned(), v.cursor, true),
            None => (text, Cursor { caret: Some(0), anchor: None }, false),
        };
        // The selection in the theme's text-selection colour, as the editor's.
        let palette = Palette { selected_bg: palette.sel_bg, ..*palette };
        let (boxes, font, font_size, line_h) = (self.field_boxes.clone(), self.font.clone(), self.font_size, self.line_h());
        // Not taking the keys, a value wider than its box (a long path most often) ends in an ellipsis, and its
        // tooltip holds the whole of it.
        let tip = (!active && !shown.is_empty()).then(|| SharedString::from(shown.clone()));
        let paint = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let mut boxes = boxes.borrow_mut();
            boxes.retain(|(f, ..)| *f != field);
            boxes.push((field, bounds, cursor));
            let char_w = lenz_gpui::cell_w(font_size);
            let metrics = lenz_gpui::Metrics { font: &font, font_size, line_h, num_w: char_w };
            let cells = (f32::from(bounds.size.width) / char_w).floor().max(0.0) as usize;
            let text = if active { std::borrow::Cow::Borrowed(shown.as_str()) } else { lenz_content::display::field_clip(&shown, cells) };
            lenz_gpui::field::paint(lenz_gpui::field::View { text: &text, cursor, bounds, char_w, active }, window, cx, metrics, &palette);
        }).size_full();
        let tip_palette = palette;
        div()
            .id(selector.clone())
            .debug_selector(move || selector.to_string())
            .flex_1()
            .min_w(px(0.0))
            .h(px(self.line_h()))
            .cursor(gpui::CursorStyle::IBeam)
            .child(paint)
            .when_some(tip, |d, tip| d.tooltip(move |_, cx| cx.new(|_| Tip(tip.clone(), tip_palette)).into()))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.field_click(field, ev, window, cx);
            }))
    }

    /// The character of `field`'s last drawn text nearest `position`, as bytes of its shown text.
    fn field_at(&self, field: TextField, position: gpui::Point<gpui::Pixels>, window: &Window, cx: &App) -> Option<usize> {
        let (_, bounds, cursor) = *self.field_boxes.borrow().iter().rev().find(|(f, ..)| *f == field)?;
        let shown = self.sql.text_field(self.session(cx)).filter(|v| v.field == field).map(|v| v.shown.into_owned());
        let shown = match (shown, field) {
            (Some(shown), _) => shown,
            (None, TextField::Form(f)) => match self.sql.dialog() { Some(Dialog::Form(form)) => form.shown(f), _ => return None },
            _ => return None,
        };
        let char_w = lenz_gpui::cell_w(self.font_size);
        let metrics = lenz_gpui::Metrics { font: &self.font, font_size: self.font_size, line_h: self.line_h(), num_w: char_w };
        Some(lenz_gpui::field::hit_test(lenz_gpui::field::View { text: &shown, cursor, bounds, char_w, active: true }, position, window, metrics))
    }

    fn field_click(&mut self, field: TextField, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The panel's filter takes the keys back with the panel.
        if field == TextField::PanelFilter && self.sql.text_field(self.session(cx)).map(|v| v.field) != Some(field) {
            self.command(Command::FilterPanel, window, cx);
        }
        let Some(at) = self.field_at(field, ev.position, window, cx) else { return };
        if let TextField::Form(f) = field && self.sql.text_field(self.session(cx)).map(|v| v.field) != Some(field) {
            self.command(Command::FormFocus(Stop::Field(f)), window, cx);
        }
        let Some(view) = self.sql.text_field(self.session(cx)).filter(|v| v.field == field) else { return };
        let command = view.cursor.click(&view.shown, at, ev.click_count, ev.modifiers.shift);
        // A held single click drags the selection from where it started.
        self.field_drag = match command { FieldEdit::Select { anchor, .. } if ev.click_count <= 1 => Some((field, anchor)), _ => None };
        self.command(Command::Edit(command), window, cx);
    }

    /// A drag from a click in a text field selects to the character nearest the pointer, past either end included.
    fn field_drag_to(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((field, anchor)) = self.field_drag else { return false };
        let caret = self.sql.text_field(self.session(cx)).filter(|v| v.field == field).map(|v| v.cursor.caret(&v.shown));
        if ev.pressed_button != Some(MouseButton::Left) || caret.is_none() { self.field_drag = None; return false; }
        if let Some(at) = self.field_at(field, ev.position, window, cx) && caret != Some(at) {
            self.command(Command::Edit(FieldEdit::Select { anchor, caret: at }), window, cx);
        }
        true
    }

    fn dialog_key(&mut self, dialog: &Dialog, key: &str, typed: Option<&str>, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let list = |key: &str| match key {
            "up" => Some(Command::MenuMove(Move::Up)),
            "down" => Some(Command::MenuMove(Move::Down)),
            "home" | "pageup" => Some(Command::MenuMove(Move::First)),
            "end" | "pagedown" => Some(Command::MenuMove(Move::Last)),
            "enter" => Some(Command::MenuRun),
            "escape" | "f7" => Some(Command::Dismiss),
            _ => None,
        };
        let command = match dialog {
            Dialog::Commands { .. } | Dialog::RowMenu { .. } | Dialog::GridMenu { .. } | Dialog::Connections { .. } | Dialog::Delete { .. } | Dialog::RunTargets { .. } => list(key),

            // Tab and the arrows turn the pages, the digits pick one; the text scrolls as a value's does.
            Dialog::Pages { pages, page, .. } => {
                let n = pages.len().max(1);
                let to = match (key, typed) {
                    ("tab", _) if shift => Some((page + n - 1) % n),
                    ("tab" | "right", _) => Some((page + 1) % n),
                    ("left", _) => Some((page + n - 1) % n),
                    (_, Some(d)) => d.parse::<usize>().ok().filter(|d| (1..=n).contains(d)).map(|d| d - 1),
                    _ => None,
                };
                if let Some(to) = to {
                    self.about.set_offset(point(px(0.0), px(0.0)));
                    return self.command(Command::ShowPage(to), window, cx);
                }
                return self.scroll_text(key, window, cx);
            }
            // Space toggles the selected schema too, as in a list of checkboxes.
            Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. } if key == "space" => Some(Command::MenuRun),
            Dialog::Schemas { .. } | Dialog::AgentConnections { .. } | Dialog::MatchBy { .. } => list(key),
            Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_) => match (key, typed, dialog) {
                ("left", ..) => Some(Command::MenuCycle(false)),
                ("right", ..) => Some(Command::MenuCycle(true)),
                ("space", _, Dialog::Chart { .. }) => Some(Command::MenuRun),
                (k, ..) => list(k),
            },
            Dialog::Form(form) => form_key(form, key, typed, shift),
            Dialog::AllowWrites { .. } => match key {
                "enter" => Some(Command::ConfirmWrites),
                "escape" => Some(Command::Dismiss),
                _ => None,
            },
            Dialog::History { .. } | Dialog::Pick(_) => list(key),
            Dialog::Prompt(p) => match key {
                "up" => Some(Command::MenuMove(Move::Up)),
                "tab" if shift => Some(Command::MenuMove(Move::Up)),
                "down" | "tab" => Some(Command::MenuMove(Move::Down)),
                "left" | "right" | "space" if p.fields.get(p.focus).is_some_and(|f| !f.choices.is_empty()) => Some(Command::MenuCycle(key != "left")),
                "enter" => Some(Command::MenuRun),
                "escape" => Some(Command::Dismiss),
                _ => None,
            },
            Dialog::Value { cell: Some(_), .. } if matches!(key, "tab") || matches!(typed, Some("e" | "c")) => Some(match (key, typed) {
                ("tab", _) => Command::ValueMode,
                (_, Some("e")) => Command::EditValue,
                _ => Command::CopyValue,
            }),
            Dialog::About | Dialog::Value { .. } => return self.scroll_text(key, window, cx),
        };
        if let Some(command) = command { self.command(command, window, cx); }
    }

    /// A key in a dialog of text: the arrows, Page Up/Down, Home and End scroll it; Escape or Enter closes it.
    fn scroll_text(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let page = f32::from(self.about.bounds().size.height).max(self.line_h());
        let by = match key {
            "up" => self.line_h(),
            "down" => -self.line_h(),
            "pageup" => page,
            "pagedown" => -page,
            "home" => f32::INFINITY,
            "end" => f32::NEG_INFINITY,
            "escape" | "enter" => return self.command(Command::Dismiss, window, cx),
            _ => return,
        };
        // Clamped here as well as at layout, so Up after End moves at once.
        let max = f32::from(self.about.max_offset().y).max(0.0);
        let top = (f32::from(self.about.offset().y) + by).clamp(-max, 0.0);
        self.about.set_offset(point(px(0.0), px(top)));
        cx.notify();
    }

    /// A button for `command`, with its core label and key, dimmed when unavailable; `id` names it for tests. Raised
    /// with a border and a shadow, lit under the pointer and pressed while clicked.
    fn button(&self, id: &'static str, command: Command, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        // Whether it can run with the open dialog, if any: a dialog's own buttons are lit in it.
        let ready = self.sql.availability(&command, self.session(cx)).is_ok();
        let label = match command.key(false) { Some(key) => format!("{} {key}", command.label()), None => command.label().to_owned() };
        raised(div().id(id).debug_selector(move || id.into()).px(px(self.k(10.0))), palette, ready)
            .whitespace_nowrap()
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
    }

    /// A dialog's box, `max_w` wide at most, over a dimmed window, with a × at its top right; a click beside it or on
    /// the × closes it.
    fn overlay(&self, panel: Stateful<Div>, max_w: f32, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let chrome = ui::Chrome { hover: palette.selected_bg, ..self.chrome(palette) };
        let close = ui::button(&self.ui, &chrome, palette, self.k(1.0), "dialog-close", Some(glyphs::CLOSE), "".into(), Look { small: true, ..Look::default() })
            .absolute()
            .top(px(self.k(8.0)))
            .right(px(self.k(8.0)))
            .tooltip(tip_view(format!("{}  Esc", Command::Dismiss.label()), palette))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.command(Command::Dismiss, window, cx);
            }));
        let panel = lenz_gpui::popup::dialog(panel.relative().child(close), palette)
            .w_full()
            .max_w(px(self.k(max_w)))
            .max_h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        div()
            .id("backdrop")
            .debug_selector(|| "backdrop".into())
            .absolute()
            .inset_0()
            .p_2()
            .flex()
            .flex_col()
            .items_center()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.3))
            // Nothing under the dialog takes the pointer: not Lenz Code's view, not the pane.
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| { this.field_drag_to(ev, window, cx); }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.field_drag = None))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.command(Command::Dismiss, window, cx);
            }))
            // Near the window's top, as Lenz Code's popups; a dialog that needs the room takes it.
            .child(div().h(gpui::relative(0.1)).max_h(px(64.0)).flex_shrink(1.0))
            .child(panel)
    }

    /// A connection's row menu: at the right-click, or under the selected row from a key, kept inside the window;
    /// a click beside it closes it.
    fn row_menu(&self, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, rows) = self.sql.row_menu(self.session(cx)).unwrap_or_default();
        let rows = rows.into_iter().map(|(c, ready)| (menu_icon(&c), c.label().to_owned(), None, ready.err())).collect();
        let at = self.menu_at.unwrap_or_else(|| {
            let row = self.sql.panel().selected().unwrap_or(0).saturating_sub(self.panel_top);
            point(px(self.panel_x + 2.0 * self.tree_unit()), px(self.top_h() + self.panel_head() + self.tree_h() * (row as f32 + 1.0)))
        });
        self.popup_menu("row-menu", name, rows, selected, at, palette, cx)
    }

    /// The grid's menu: at the right-click, or under the cursor's cell from a key; each row with its key in the grid.
    fn grid_menu(&self, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let session = self.session(cx);
        let s = self.sql.results(session).and_then(Results::shown);
        let name = s.and_then(|s| s.rows.columns().get(s.cursor.1)).map_or(String::new(), |c| c.name.clone());
        let rows = self.sql.grid_menu().iter().map(|c| (menu_icon(c), c.label().to_owned(), c.grid_key(), self.sql.ready(c, session).err())).collect();
        let at = self.menu_at.unwrap_or_else(|| point(px(f32::from(self.columns.bounds().origin.x) + 40.0), px(self.window_h - self.status_h() - self.pane_h + self.head_h() + 2.0 * self.grid_h())));
        self.popup_menu("grid-menu", name, rows, selected, at, palette, cx)
    }

    /// A menu at `at`, kept inside the window: its title, then rows of an icon's column, a label, a key at the right and, dimmed, why
    /// it cannot run now. A click beside it closes it.
    #[allow(clippy::too_many_arguments)]
    fn popup_menu(&self, id: &'static str, title: String, rows: Vec<MenuRow>, selected: usize,
        at: gpui::Point<gpui::Pixels>, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        let items = rows.into_iter().enumerate().map(|(i, (icon, label, key, reason))| div()
            .id((id, i))
            .debug_selector(move || format!("{id}-{i}"))
            .mx_1()
            .px_2()
            .h(px(self.k(26.0)))
            .flex_none()
            .rounded(px(5.0))
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap_4()
            .when(i != selected, |row| row.hover(|row| row.bg(color(palette.selected_bg))))
            .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
            .when(reason.is_some(), |row| row.text_color(dim))
            .child(div().flex_1().min_w(px(0.0)).flex().items_center().gap(px(self.k(7.0))).whitespace_nowrap().overflow_hidden()
                .child(div().flex_none().w(px(self.k(15.0))).text_color(dim).children(icon.map(|c| ui::glyph(&self.ui, self.k(1.0), c, 15.0)))).child(label))
            .children(key.map(|k| div().flex_none().text_color(dim).text_size(self.small()).child(k)))
            .when_some(reason, |row, why| row.tooltip(tip_view(why.to_owned(), palette)))
            .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))).collect::<Vec<_>>();
        let menu = lenz_gpui::popup::dialog(div().id(id).debug_selector(move || id.into()), palette)
            .w(px(self.k(300.0)))
            .max_h(px((self.k(26.0) * 18.0).min(self.window_h - 16.0).max(0.0)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .when(!title.is_empty(), |m| m.child(Self::title(title).text_color(color(palette.dim))))
            .child(div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).py_1().children(items));
        div()
            .id("menu-backdrop")
            .debug_selector(|| "menu-backdrop".into())
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.command(Command::Dismiss, window, cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.command(Command::Dismiss, window, cx);
            }))
            .child(gpui::anchored().position(at).snap_to_window_with_margin(px(8.0)).child(menu))
    }

    /// The command menu: its filter, then the commands under their groups' headings, each with its key at the right;
    /// one that cannot run now dimmed, its reason under it.
    fn command_menu(&self, selected: usize, filter: &str, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        let menu = self.sql.menu(self.session(cx));
        let mut items: Vec<gpui::AnyElement> = Vec::new();
        let mut group = "";
        for (i, (c, ready)) in menu.iter().enumerate() {
            let heading = sql_core::menu_group(c);
            if heading != group {
                group = heading;
                items.push(div().px_3().pt_2().pb(px(2.0)).text_size(self.small()).text_color(dim).font_weight(FontWeight::SEMIBOLD).child(heading).into_any_element());
            }
            let key = c.shortcut(false).filter(|k| k.chars().count() <= 18);
            let reason = ready.err();
            items.push(div()
                .id(("command", i))
                .debug_selector(move || format!("command-{i}"))
                .mx_1()
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .when(i != selected, |row| row.hover(|row| row.bg(color(palette.selected_bg))))
                .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
                .when(reason.is_some(), |row| row.text_color(dim))
                .h(px(self.k(28.0)))
                .flex()
                .items_center()
                .gap_4()
                .child(div().flex_none().whitespace_nowrap().child(c.label()))
                // Its key, or why it cannot run now.
                .child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_right().text_color(dim).text_size(self.small())
                    .children(reason.map(SharedString::from).or(key.map(SharedString::from))))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))
                .into_any_element());
        }
        if menu.is_empty() { items.push(div().px_3().py_1().text_color(dim).child("No command has these words").into_any_element()); }
        let field = self.find_box(TextField::MenuFilter, filter.to_owned(), "text-commands", palette, cx);
        div()
            .id("commands")
            .debug_selector(|| "commands".into())
            .flex()
            .flex_col()
            // The whole menu's height, so the box keeps its place as the filter narrows it.
            .h(px(self.k(460.0)))
            .child(Self::title("SQL Commands"))
            .child(field)
            .child(div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(items))
    }

    /// `text`'s lines, each in the editor's font with its highlighted spans in the theme's syntax colours.
    fn highlighted(&self, text: &str, lang: sql_core::highlight::Lang, palette: &Palette, cx: &App) -> Vec<gpui::AnyElement> {
        use sql_core::highlight::Class;
        let spans = {
            let mut cache = self.spans.borrow_mut();
            if cache.0 != text || cache.1.is_empty() { *cache = (text.to_owned(), self.sql.highlight(text, lang, self.session(cx))); }
            cache.1.clone()
        };
        let style = |class: Class| {
            let (c, bold, italic) = match class {
                Class::Keyword => (palette.syntax.keyword, true, false),
                Class::String => (palette.syntax.string, false, false),
                Class::Number => (palette.syntax.number, false, false),
                Class::Comment => (palette.syntax.comment, false, true),
                Class::Name => (palette.syntax.attribute, false, false),
                Class::Constant => (palette.syntax.constant, false, false),
            };
            gpui::HighlightStyle { color: Some(color(c)), font_weight: bold.then_some(FontWeight::BOLD),
                font_style: italic.then_some(gpui::FontStyle::Italic), ..Default::default() }
        };
        let mut next = 0;
        let mut start = 0;
        let mut lines = Vec::new();
        for raw in text.split_inclusive('\n') {
            let line = raw.trim_end_matches(['\n', '\r']);
            let end = start + line.len();
            while spans.get(next).is_some_and(|(r, _)| r.end <= start) { next += 1; }
            let marks: Vec<_> = spans[next..].iter().take_while(|(r, _)| r.start < end)
                .map(|(r, class)| (r.start.max(start) - start..r.end.min(end) - start, style(*class))).filter(|(r, _)| !r.is_empty()).collect();
            let shown = gpui::StyledText::new(SharedString::from(line.to_owned())).with_highlights(marks);
            lines.push(div().min_h(px(self.line_h())).font(self.font.clone()).text_size(px(self.font_size)).child(shown).into_any_element());
            start += raw.len();
        }
        lines
    }

    /// A dialog's title, clear of its ×.
    fn title(text: impl Into<SharedString>) -> Div {
        div().pl_3().pr_8().py_2().font_weight(FontWeight::SEMIBOLD).child(text.into())
    }

    /// A list dialog's rows: each clickable, the selected one kept in view.
    fn list(&self, id: &'static str, rows: Vec<(String, Option<&'static str>)>, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        let rows = rows.into_iter().enumerate().map(|(i, (label, reason))| {
            div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .mx_1()
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .when(i != selected, |row| row.hover(|row| row.bg(color(palette.selected_bg))))
                .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
                .when(reason.is_some(), |row| row.text_color(dim))
                .child(label)
                .when_some(reason, |row, why| row.child(div().text_size(self.small()).child(why)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))
        }).collect::<Vec<_>>();
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(rows)
    }

    /// Query History's rows: each statement on one line in the code's font, cut where the dialog ends, and how it ran
    /// under it.
    fn history_list(&self, rows: Vec<sql_core::history::Row>, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        let rows = rows.into_iter().enumerate().map(|(i, row)| div()
            .id(("entry", i))
            .debug_selector(move || format!("entry-{i}"))
            .mx_1()
            .px_2()
            .py(px(self.k(4.0)))
            .rounded_sm()
            .cursor_pointer()
            .when(i != selected, |r| r.hover(|r| r.bg(color(palette.selected_bg))))
            .when(i == selected, |r| r.bg(color(lenz_gpui::popup::selected(palette))))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().font(self.font.clone()).text_size(px(self.font_size)).child(row.sql))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(self.small()).text_color(if row.failed { color(palette.error) } else { dim }).child(row.detail))
            .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))).collect::<Vec<_>>();
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(rows)
    }

    /// A dialog of choices as the core words them: `Name: value`, `Name: ‹ value ›` that a click or an arrow steps,
    /// `[x] Y: column`, and last the action, as the dialog's button. `field` is the row being typed in.
    fn choices(&self, rows: Vec<(String, Option<&'static str>)>, selected: usize, mut field: Option<(usize, gpui::AnyElement)>, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (k, ink, last) = (self.k(1.0), palette.ink(palette.bg), rows.len().saturating_sub(1));
        let arrow = |icon| ui::glyph(&self.ui, k, icon, 14.0).text_color(color(ink.secondary));
        let rows = rows.into_iter().enumerate().map(|(i, (text, reason))| {
            let row = div().id(("choice", i)).debug_selector(move || format!("choice-{i}"))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)));
            let why = reason.map(|why| div().text_size(self.small()).text_color(color(ink.secondary)).child(why));
            if i == last {
                return div().flex().items_center().justify_end().gap(px(12.0 * k)).px(px(12.0 * k)).pt(px(10.0 * k)).pb(px(8.0 * k)).children(why)
                    .child(boxed(row.px(px(14.0 * k)), palette, reason.is_none(), true).when(i == selected, |b| b.border_color(color(ink.strong))).child(text)).into_any_element();
            }
            let (name, value) = text.split_once(": ").map_or((text.as_str(), ""), |(name, value)| (name, value));
            let tick = name.starts_with('[').then(|| name.starts_with("[x]"));
            let name = name.rsplit("] ").next().unwrap_or(name).to_owned();
            let steps = value.strip_prefix("‹ ").and_then(|v| v.strip_suffix(" ›"));
            let shown = match field.take_if(|(at, _)| *at == i) {
                Some((_, input)) => input,
                None => div().flex().flex_1().min_w(px(0.0)).items_center().gap(px(6.0 * k))
                    .children(tick.map(|on| self.checkbox(on, palette)))
                    .children(steps.map(|_| arrow(glyphs::CHEVRON_LEFT)))
                    .child(div().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(steps.unwrap_or(value).to_owned()))
                    .children(steps.map(|_| arrow(glyphs::CHEVRON_RIGHT))).into_any_element(),
            };
            row.mx_1().px(px(8.0 * k)).py(px(2.0 * k)).rounded(px(5.0)).cursor_pointer()
                .when(i != selected, |row| row.hover(|row| row.bg(color(palette.selected_bg))))
                .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
                .text_color(color(if reason.is_some() { ink.secondary } else { ink.normal }))
                .child(div().min_h(px(28.0 * k)).flex().items_center().child(div().w(px(76.0 * k)).flex_none().text_color(color(ink.secondary)).child(name)).child(shown))
                .children(why.map(|why| why.pl(px(76.0 * k)).pb(px(4.0 * k)))).into_any_element()
        }).collect::<Vec<_>>();
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).children(rows)
    }

    /// A checkbox's box.
    fn checkbox(&self, on: bool, palette: &Palette) -> Div {
        div().flex_none().size(px((self.ui_size * 1.1).round())).rounded_sm().border_1().flex().items_center().justify_center()
            .border_color(color(if on { palette.accent } else { palette.dim }))
            .when(on, |b| b.bg(color(palette.accent)).text_color(color(palette.bg)).child(ui::glyph(&self.ui, self.k(1.0), glyphs::CHECK, 12.0)))
    }

    /// A list of checkboxes: each row's box drawn checked or not, a row without one (Done) as a plain row.
    fn checklist(&self, id: &'static str, rows: Vec<(String, Option<bool>)>, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let items = rows.into_iter().enumerate().map(|(i, (label, checked))| {
            let tick = checked.map(|on| self.checkbox(on, palette));
            div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .mx_1()
                .px_2()
                .py(px(2.0))
                .flex()
                .items_center()
                .gap_2()
                .rounded_sm()
                .cursor_pointer()
                .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
                .hover(|row| row.bg(color(palette.selected_bg)))
                .children(tick)
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))
        }).collect::<Vec<_>>();
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(items)
    }

    /// A list dialog's rows with a dimmed detail on the right: each clickable, the selected one kept in view.
    fn pick_list(&self, rows: Vec<sql_core::PickRow>, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        // The names stand under each other, whatever number of colours is before them.
        let most = rows.iter().map(|r| r.inks.list(palette).len()).max().unwrap_or(0);
        let swatches = |inks: Inks| div().flex().flex_none().items_center().gap(px(1.0)).min_w(px(self.k(12.0) * most as f32))
            .children(inks.list(palette).into_iter().map(|c| div().size(px(self.k(11.0))).flex_none().rounded_sm().bg(color(c))));
        let items = rows.into_iter().enumerate().map(|(i, row)| div()
            .id(("pick", i))
            .debug_selector(move || format!("pick-{i}"))
            .mx_1()
            .px_2()
            .flex()
            .gap_2()
            .rounded_sm()
            .cursor_pointer()
            .when(i == selected, |r| r.bg(color(lenz_gpui::popup::selected(palette))))
            .when(row.ready.is_err(), |r| r.text_color(dim))
            .hover(|r| r.bg(color(palette.selected_bg)))
            .when(most > 0, |r| r.child(swatches(row.inks)))
            .child(div().flex_none().whitespace_nowrap().child(row.label))
            .child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_color(dim).text_size(self.small())
                .child(match row.ready { Err(why) => why.to_owned(), Ok(()) => row.detail }))
            .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))).collect::<Vec<_>>();
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).py_1().children(items)
    }

    /// A form dialog: its note, each field (text, or a choice between arrows), then its button and Cancel.
    fn prompt(&self, p: &sql_core::Prompt, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        let label_w = px(self.k(134.0));
        let focus_bg = color(lenz_gpui::popup::selected(palette));
        let fields = p.fields.iter().enumerate().map(|(i, f)| {
            let focused = p.focus == i;
            let value = if f.choices.is_empty() {
                div().flex().bg(color(palette.bg)).child(self.text_box(TextField::Prompt(i), f.value.clone(), format!("text-prompt-{i}").into(), palette, cx))
            } else {
                div().min_h(px(self.line_h())).child(format!("‹ {} ›", f.value))
            };
            let choice = !f.choices.is_empty();
            div()
                .id(("prompt-field", i))
                .debug_selector(move || format!("prompt-field-{i}"))
                .py_1()
                .px_1()
                .rounded_sm()
                .flex()
                .items_center()
                .when(focused, |r| r.bg(focus_bg))
                .child(div().w(label_w).flex_none().child(f.label.clone()))
                .child(value.flex_1().min_w(px(0.0)).px_1().border_1().rounded_sm().border_color(color(if focused { palette.accent } else { palette.border })))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // A click on a focused choice takes the next one.
                    let command = if focused && choice { Command::MenuCycle(true) } else { Command::PromptFocus(i) };
                    this.command(command, window, cx);
                }))
        }).collect::<Vec<_>>();
        let n = p.fields.len();
        let ready = self.sql.prompt_ready(self.session(cx)).is_ok();
        let button = |id: &'static str, label: &'static str, at: usize, primary: bool, cx: &mut Context<Self>| {
            boxed(div().id(id).debug_selector(move || id.into()).px_3(), palette, !primary || ready, primary)
                .when(p.focus == at, |b| b.border_color(color(palette.accent)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::PromptFocus(at), window, cx)))
        };
        let buttons = div().flex().justify_end().gap_2().p_2().child(button("prompt-submit", p.submit, n, true, cx)).child(button("prompt-cancel", "Cancel", n + 1, false, cx));
        div()
            .id("prompt")
            .debug_selector(|| "prompt".into())
            .child(Self::title(p.title.clone()))
            .when(!p.note.is_empty(), |d| d.child(div().px_3().pb_1().text_size(self.small()).text_color(dim).child(p.note.clone())))
            .child(div().id("prompt-fields").px_2().flex_1().min_h(px(0.0)).overflow_y_scroll().children(fields))
            .child(buttons)
    }

    /// The connection form: its note, kind and fields scroll; its outcome and buttons stay below them.
    fn form(&mut self, form: &Form, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let (k, ink) = (self.k(1.0), palette.ink(palette.bg));
        // Each kind's logo, rasterized at the display's scale while the form is open.
        let badge = 20.0 * k;
        let logo_px = ((badge - 4.0) * window.scale_factor()).round() as u32;
        for kind in Kind::ALL {
            let Some(logo) = icons::adapt(sql_core::panel::kind_icon(kind)).logo else { continue };
            if !self.kind_logos.contains_key(logo.name) && let Some(pixels) = logo.rasterize(logo_px) {
                self.kind_logos.insert(logo.name, lenz_gpui::image::texture(pixels));
            }
        }
        self.kind_uploads.keep(self.kind_logos.values().cloned().collect(), window);
        let (dim, error) = (color(ink.secondary), color(palette.error));
        let (small, label_w) = (self.small(), px(134.0 * k));
        // The kinds side by side, two rows where the form is narrow; the chosen one lit.
        let kinds = Kind::ALL.into_iter().map(|kind| {
            let id = kind.key();
            let on = kind == form.kind;
            let icon = sql_core::panel::kind_icon(kind);
            let letter = kind.label().chars().next().unwrap_or(' ').to_string();
            // The kind's logo on a light tile, else its letter on its colour.
            let logo = icons::adapt(icon).logo.and_then(|l| self.kind_logos.get(l.name).cloned());
            let tile = div().flex_none().size(px(badge)).rounded(px(4.0)).flex().items_center().justify_center().overflow_hidden();
            let tile = match logo {
                Some(texture) => tile.bg(color(0xf4f5f7)).child(gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                    let side = f32::from(bounds.size.width.min(bounds.size.height)) - 4.0;
                    let at = gpui::Bounds { origin: point(bounds.origin.x + px((f32::from(bounds.size.width) - side) / 2.0), bounds.origin.y + px((f32::from(bounds.size.height) - side) / 2.0)),
                        size: gpui::size(px(side), px(side)) };
                    let _ = window.paint_image(bounds, at, Default::default(), texture.clone(), 0, false);
                }).size_full()),
                None => tile.bg(color(icon.rgb)).text_color(color(0xffffff)).font_weight(FontWeight::BOLD).child(letter),
            };
            div()
                .id(id)
                .debug_selector(move || format!("kind-{id}"))
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.0 * k))
                .h(px(34.0 * k))
                .min_w(px(112.0 * k))
                .rounded(px(5.0))
                .cursor_pointer()
                .border_1()
                .border_color(color(if on { palette.accent } else { palette.border }))
                .text_color(color(if on { ink.strong } else { ink.normal }))
                .bg(color(if on { mix(palette.bg, palette.accent, 0.14) } else { palette.bg }))
                // The keys are here: a second line around the chosen one.
                .when(on && form.focus == Stop::Kind, |c| c.border_2())
                .hover(|c| c.border_color(color(palette.accent)))
                .child(tile)
                .child(kind.label())
                .tooltip(tip_view(kind.description().to_owned(), palette))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::FormKind(kind), window, cx)))
        }).collect::<Vec<_>>();
        let kind = div()
            .id("form-kind")
            .debug_selector(|| "form-kind".into())
            .pb(px(10.0 * k))
            .child(div().flex().flex_wrap().gap(px(8.0 * k)).children(kinds))
            .on_click(cx.listener(|this, _, window, cx| this.command(Command::FormFocus(Stop::Kind), window, cx)));
        // A server's many fields go under their part's name; a file's few need none.
        let heading = |text: &'static str| div().pt(px(10.0 * k)).pb(px(2.0 * k)).text_size(small).text_color(dim).font_weight(FontWeight::SEMIBOLD).child(text);
        let fields = form.fields().iter().map(|&field| {
            let focused = form.focus == Stop::Field(field);
            let ready = form.field_ready(field);
            let below = match (form.error(field), ready) {
                (Some(e), _) => Some((e.to_owned(), error)),
                (None, Err(why)) => Some((why.to_owned(), dim)),
                (None, Ok(())) => form.hint(field).map(|h| (h.to_owned(), dim)),
            };
            let name = format!("{field:?}").to_lowercase();
            // The consoles folder has a name of its own on few connections: folded to a line until it is asked for.
            if field == Field::Id && !focused && form.value(field).is_empty() && form.error(field).is_none() {
                return div().child(div().id("field-id").debug_selector(|| "field-id".into()).min_h(px(30.0 * k)).flex().items_center().cursor_pointer().text_color(dim)
                    .hover(|d| d.text_color(color(ink.normal)))
                    .child(div().w(label_w).flex_none().flex().items_center().gap(px(4.0 * k)).child(ui::glyph(&self.ui, k, glyphs::CHEVRON_RIGHT, 14.0)).child(field.section()))
                    .child(div().flex_1().min_w(px(0.0)).child("Named after the connection"))
                    .on_click(cx.listener(move |this, _, window, cx| this.command(Command::FormFocus(Stop::Field(field)), window, cx))));
            }
            let edge = color(if focused { palette.accent } else { palette.border });
            // Fixed values side by side, colours as dots; a text field is drawn with its caret, on the window's
            // background.
            let value = match form.choices(field) {
                Some(choices) => {
                    let items = choices.iter().enumerate().map(|(i, &choice)| {
                        let on = form.value(field) == choice;
                        let id = SharedString::from(format!("choice-{name}-{i}"));
                        let selector = id.clone();
                        let item = div().id(id).debug_selector(move || selector.to_string()).flex_none().cursor_pointer();
                        let item = if field == Field::Color {
                            let dot = sql_core::connections::Color::from_key(choice).map(|c| c.rgb());
                            item.p(px(2.0 * k)).rounded_full().border_2().border_color(if on { color(palette.accent) } else { gpui::transparent_black() })
                                .child(div().size(px(16.0 * k)).rounded_full().border_1().border_color(color(dot.unwrap_or(palette.border))).when_some(dot, |d, c| d.bg(color(c))))
                                .tooltip(tip_view(capital(choice), palette))
                        } else {
                            item.h(px(22.0 * k)).px(px(9.0 * k)).flex().items_center().rounded(px(4.0))
                                .text_color(color(if on { ink.strong } else { ink.secondary })).when(on, |d| d.bg(color(mix(palette.bg, palette.fg, 0.17))))
                                .hover(|d| d.text_color(color(ink.strong)))
                                .child(if field == Field::Tls { choice.to_owned() } else { capital(choice) })
                        };
                        item.on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.command(Command::FormFocus(Stop::Field(field)), window, cx);
                            this.command(Command::FormText(choice.to_owned()), window, cx);
                        }))
                    }).collect::<Vec<_>>();
                    let row = div().flex().flex_none().items_center().rounded(px(6.0)).border_1();
                    let row = if field == Field::Color { row.gap(px(2.0 * k)).border_color(if focused { edge } else { gpui::transparent_black() }) } else { row.p(px(1.0)).border_color(edge).bg(color(palette.bg)) };
                    div().flex().child(row.children(items))
                }
                None => {
                    // A field that takes no typing now is dimmed, as its label is.
                    let shade = Palette { fg: if ready.is_ok() { palette.fg } else { ink.disabled }, ..*palette };
                    div().flex().items_center().h(px(30.0 * k)).px(px(8.0 * k)).rounded(px(5.0)).border_1().border_color(edge).bg(color(palette.bg))
                        .child(self.text_box(TextField::Form(field), form.shown(field), format!("text-{name}").into(), &shade, cx))
                }
            };
            // A file can be chosen in the desktop's dialog too.
            let browse = matches!(field, Field::Path | Field::CaFile | Field::SshKey).then(|| {
                let id = format!("browse-{name}");
                raised(div().id(SharedString::from(id.clone())).debug_selector(move || id.clone()).flex_none().ml(px(6.0 * k)).h(px(30.0 * k)).px(px(10.0 * k)), palette, ready.is_ok()).child("Browse…")
                    .when(ready.is_ok(), |b| b.on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); this.browse(field, window, cx); })))
            });
            // The Database field's ▾ lists the server's databases; open, the list drops below it.
            let drop = (field == Field::Database).then(|| {
                let open = form.picking.is_some();
                let waiting = matches!(form.test, Probe::Testing(_)) && form.databases.is_empty();
                raised(div().id("list-databases").debug_selector(|| "list-databases".into()).flex_none().ml(px(6.0 * k)).size(px(30.0 * k)), palette, form.list_ready().is_ok())
                    .child(ui::glyph(&self.ui, k, if waiting { glyphs::LOADING } else { glyphs::CHEVRON_DOWN }, 16.0))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.command(if open { Command::Dismiss } else { Command::ListDatabases }, window, cx);
                    }))
            });
            let dropdown = (field == Field::Database).then_some(form.picking).flatten().map(|at| {
                let rows = form.databases.iter().enumerate().map(|(i, name)| div()
                    .id(("database", i))
                    .debug_selector(move || format!("database-{i}"))
                    .px_2()
                    .cursor_pointer()
                    .when(i == at, |r| r.bg(color(lenz_gpui::popup::selected(palette))))
                    .hover(|r| r.bg(color(palette.selected_bg)))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); this.command(Command::PickDatabase(i), window, cx); })))
                    .collect::<Vec<_>>();
                div()
                    .id("databases")
                    .debug_selector(|| "databases".into())
                    .ml(label_w)
                    .mt_1()
                    .max_h(px(self.line_h() * 8.0))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(color(palette.accent))
                    .rounded_md()
                    .shadow_md()
                    .bg(color(palette.bg))
                    .children(rows)
            });
            let first = form.fields().iter().position(|f| *f == field) == form.fields().iter().position(|f| f.section() == field.section());
            let head = (first && !form.kind.file() && !matches!(field, Field::Name | Field::Id)).then(|| heading(field.section()));
            let access = (field == Field::Production).then(|| div().min_h(px(30.0 * k)).flex().items_center().child(div().w(label_w).flex_none().child("Access"))
                .child(div().flex_1().min_w(px(0.0)).flex().items_center().gap(px(6.0 * k)).text_color(dim).child(ui::glyph(&self.ui, k, glyphs::LOCK, 14.0)).child("Read-only until you choose Allow Writes")));
            let row = div()
                .id(SharedString::from(format!("field-{name}")))
                .debug_selector(move || format!("field-{name}"))
                .py(px(4.0 * k))
                .when(ready.is_err(), |row| row.text_color(color(ink.disabled)))
                .child(div().flex().items_center().child(div().w(label_w).flex_none().child(field.label()))
                    .child(value.flex_1().min_w(px(0.0)))
                    .children(browse)
                    .children(drop))
                .children(dropdown)
                .when_some(below, |row, (text, c)| row.child(div().pl(label_w).pt(px(2.0 * k)).text_size(small).text_color(c).child(text)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::FormFocus(Stop::Field(field)), window, cx)));
            div().children(head).children(access).child(row)
        }).collect::<Vec<_>>();
        let body = div()
            .id("form")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.menu)
            .px(px(20.0 * k))
            .child(kind)
            .children(fields);
        let outcome = match &form.test {
            Probe::Idle => None,
            Probe::Testing(_) => Some(("Testing…".to_owned(), dim)),
            Probe::Passed(text) => Some((text.clone(), color(palette.fg))),
            Probe::Failed(e) => Some((format!("Test failed: {e}"), error)),
        };
        // Test apart at the left; what ends the form at the right.
        let button = |stop: Stop, label: &'static str, command: Command, cx: &mut Context<Self>| {
            let id = format!("form-{}", stop.label().to_lowercase());
            let ready = form.stop_ready(stop).is_ok();
            boxed(div().id(SharedString::from(id.clone())).debug_selector(move || id.clone()).flex_none().px(px(12.0 * k)), palette, ready, stop == Stop::Save)
                .when(form.focus == stop, |b| b.border_color(color(if stop == Stop::Save { ink.strong } else { palette.accent })))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
        };
        let buttons = div().flex().flex_none().items_center().gap(px(8.0 * k)).px(px(20.0 * k)).py(px(16.0 * k))
            .child(button(Stop::Test, "Test connection", Command::FormTest, cx))
            .child(div().flex_1())
            .child(button(Stop::Cancel, "Cancel", Command::Dismiss, cx))
            .child(button(Stop::Save, "Save", Command::FormSave, cx));
        div()
            .id("form-box")
            .flex()
            .flex_col()
            .child(div().px(px(20.0 * k)).pt(px(16.0 * k)).pb(px(12.0 * k)).text_size(px(self.k(15.0))).font_weight(FontWeight::SEMIBOLD).text_color(color(ink.strong)).child(form.title()))
            .child(body)
            .when_some(outcome, |b, (text, c)| b.child(div().px(px(20.0 * k)).pt_1().text_color(c).child(text)))
            .when_some(form.refused.clone(), |b, e| b.child(div().px(px(20.0 * k)).pt_1().text_color(error).child(e)))
            .child(buttons)
    }

    /// Asks the desktop for the file a field of the form names.
    fn browse(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |w, window, cx| match answer {
                // The form may have closed meanwhile.
                Ok(Ok(Some(paths))) => if let (Some(path), Some(Dialog::Form(_))) = (paths.first(), w.sql.dialog()) {
                    w.command(Command::FormFocus(Stop::Field(field)), window, cx);
                    w.command(Command::FormText(path.to_string_lossy().into_owned()), window, cx);
                },
                Ok(Err(e)) => { w.sql.report(format!("Cannot open the file dialog: {e}")); cx.notify(); }
                _ => {}
            });
        }).detach();
    }

    /// The results pane: the active file's result tabs and Lenz SQL's buttons, then the shown result (its error or
    /// its grid) and its summary; a hint while the file has none. Returns the grid's statement and first row shown.
    fn pane(&mut self, palette: &Palette, pane_w: f32, cx: &mut Context<Self>) -> (Div, Option<GridScroll>) {
        let (k, chrome) = (self.k(1.0), self.chrome(palette));
        let dim = color(palette.ink(palette.bg).secondary);
        // A result shown anew has its tab in view.
        let tab = self.sql.results(self.session(cx)).and_then(|r| Some((r.shown, r.shown()?.id)));
        if let Some((n, id)) = tab && self.tabs.1 != Some(id) { self.tabs.0.scroll_to_item(n); }
        self.tabs.1 = tab.map(|t| t.1);
        let results = self.sql.results(self.session(cx));
        let filtering = self.sql.filtering(self.session(cx)).map(str::to_owned);
        let more = self.sql.ready(&Command::FetchMore, self.session(cx)).is_ok();
        // The result tabs: one per statement of the last run, its outcome's icon in its colour, then its table or its
        // SQL on one line. The shown tab joins the result under it, an accent line on top; the others light up under
        // the pointer.
        let tabs = results.into_iter().flat_map(|r| r.statements.iter().enumerate().map(move |(n, s)| (n, s, n == r.shown))).map(|(n, s, shown)| {
            let (icon, tone) = match &s.state {
                State::Done => (glyphs::PASS, palette.syntax.string),
                State::Failed(_) => (glyphs::ERROR, palette.error),
                State::Running => (glyphs::LOADING, palette.accent),
                State::Stopped => (glyphs::CIRCLE_SLASH, palette.dim),
                State::Queued | State::Skipped => (glyphs::CIRCLE_SLASH, palette.dim),
            };
            // Its table's name for a table's rows, else its statement cut short; the whole statement under the pointer.
            let title = s.title();
            let label: String = if title.chars().count() > 28 { format!("{}…", title.chars().take(27).collect::<String>()) } else { title };
            let tip = s.tip();
            div()
                .id(("tab", n))
                .debug_selector(move || format!("result-{n}"))
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0 * k))
                .h_full()
                .pl(px(12.0 * k))
                .pr(px(6.0 * k))
                .border_r_1()
                .whitespace_nowrap()
                .cursor_pointer()
                .border_color(color(chrome.line))
                .when(shown, |t| t.bg(color(palette.bg)).text_color(color(chrome.ink.strong))
                    .child(div().absolute().top_0().left_0().right_0().h(px(2.0)).bg(color(palette.accent))))
                .when(!shown, |t| t.text_color(color(chrome.ink.secondary)).hover(move |t| t.bg(color(chrome.hover)).text_color(color(chrome.ink.normal))))
                .child(ui::glyph(&self.ui, k, icon, 14.0).text_color(color(tone)))
                .child(label)
                // Its pin keeps it when the file runs again: on the shown tab, and on every kept one.
                .children((s.kept || shown && !s.rows.columns().is_empty()).then(|| ui::glyph(&self.ui, k, if s.kept { glyphs::PINNED } else { glyphs::PIN }, 14.0)
                    .id(("keep-result", n))
                    .debug_selector(move || format!("keep-result-{n}"))
                    .p(px(2.0 * k))
                    .rounded(px(4.0))
                    .text_color(color(if s.kept { palette.accent } else { chrome.ink.secondary }))
                    .hover(move |d| d.bg(color(chrome.on)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .tooltip(tip_view(format!("{}  k", if s.kept { "Let go: the next run of this file replaces it" } else { "Keep Result when this file runs again" }), palette))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if !shown { this.command(Command::ShowResult(n), window, cx); }
                        this.command(Command::KeepResult, window, cx);
                    }))))
                // Its close button: on the shown tab, and on another under the pointer.
                .child(ui::glyph(&self.ui, k, glyphs::CLOSE, 14.0)
                    .id(("close-result", n))
                    .debug_selector(move || format!("close-result-{n}"))
                    .p(px(2.0 * k))
                    .rounded(px(4.0))
                    .text_color(color(chrome.ink.secondary))
                    .when(!shown, |d| d.invisible().group_hover(SharedString::from(format!("tab-{n}")), |d| d.visible()))
                    .hover(move |d| d.bg(color(chrome.on)).text_color(color(chrome.ink.strong)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); this.command(Command::CloseResult(n), window, cx); })))
                .group(SharedString::from(format!("tab-{n}")))
                .tooltip(tip_view(tip, palette))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ShowResult(n), window, cx)))
        }).collect::<Vec<_>>();
        let shown = results.and_then(Results::shown);
        let strip = div().id("result-tabs").debug_selector(|| "result-tabs".into()).flex().h_full().min_w(px((40.0 * k).min(pane_w / 4.0))).overflow_x_scroll().track_scroll(&self.tabs.0)
            .when(tabs.is_empty(), |d| d.child(div().px(px(12.0 * k)).h_full().flex().items_center().font_weight(FontWeight::SEMIBOLD).text_color(color(chrome.ink.strong)).child("Results")))
            .children(tabs);
        // What it is: its rows and time, or the chart's; a kept filter is named.
        let summary = shown.map(|s| {
            let filter = if filtering.is_none() && !s.view.filter.is_empty() { format!(" · filter: {}", s.view.filter) } else { String::new() };
            format!("{}{filter}", s.line())
        });
        // A narrow pane keeps the icons and drops the words; every button names itself and its key under the pointer.
        let words = pane_w >= 720.0 * k;
        let maximized = self.sql.layout().maximized();
        let small = Look { small: true, ..Look::default() };
        let cursor = shown.filter(|s| s.plot.is_none() && !s.order.is_empty()).map(|s| s.cursor);
        let header = div().id("toolbar").debug_selector(|| "toolbar".into()).h(px(self.head_h())).flex_none().flex().items_center().overflow_hidden()
            .bg(color(chrome.bar)).border_b_1().border_color(color(chrome.line)).text_color(color(chrome.ink.normal))
            .child(strip)
            .child(div().flex_1().min_w(px(0.0)).px(px(12.0 * k)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(self.small()).text_color(color(chrome.ink.secondary))
                .debug_selector(|| "summary".into()).children(summary))
            .child(div().flex().flex_none().items_center().gap(px(2.0 * k)).pr(px(6.0 * k))
                .children(shown.and_then(|s| self.view_controls(s, palette, words, cx)))
                .child(self.tool("Maximize", if maximized { glyphs::SCREEN_NORMAL } else { glyphs::SCREEN_FULL }, "", Command::MaximizeResults, small, palette, cx))
                // The cell's menu, as a right-click on it opens.
                .children(cursor.map(|(row, column)| ui::button(&self.ui, &chrome, palette, k, "result-menu", Some(glyphs::ELLIPSIS), "".into(), small)
                    .tooltip(tip_view("More actions  Shift+F10".into(), palette))
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        this.menu_at = Some(ev.position());
                        this.command(Command::GridMenu { row, column }, window, cx);
                    })))));
        // An open write transaction keeps a row with Commit and Rollback first, whatever file is active; its text
        // takes the room left.
        let header = match self.sql.transaction(self.session(cx)).map(|(name, tx)| (name.to_owned(), tx)) {
            Some((name, tx)) => {
                let text = match tx { Tx::Aborted => format!("Transaction on {name} aborted: Rollback"), _ => format!("Transaction open on {name}") };
                let bar = div().h(px(self.head_h())).flex_none().flex().flex_row().items_center().gap_1().px_2().overflow_hidden().bg(color(chrome.bar)).border_b_1().border_color(color(chrome.line))
                    .child(self.button("Commit", Command::Commit, palette, cx))
                    .child(self.button("Rollback", Command::Rollback, palette, cx))
                    .child(div().debug_selector(|| "transaction".into()).flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap()
                        .text_color(color(palette.error)).font_weight(FontWeight::SEMIBOLD).child(text));
                div().flex().flex_col().child(bar).child(header)
            }
            None => div().child(header),
        };
        // An agent's answer says what it takes for granted, and opens in full; a saved chart, why it is not drawn.
        let chips = shown.map(Statement::chips).filter(|c| !c.is_empty()).map(|chips| self.chips(chips, palette, cx));
        let header = header.flex().flex_col().children(chips).children(shown.map_or(Vec::new(), |s| s.lines(self.lines_most())).into_iter().enumerate().map(|(n, sql_core::plan::tab::Line { text: line, opens, warn })| {
            let name: SharedString = if n == 0 { "answer".into() } else { format!("answer-{n}").into() };
            div().id(name.clone()).debug_selector(move || name.to_string()).h(px(self.line_row())).flex_none().flex().items_center().px(px(12.0 * k)).gap(px(8.0 * k))
                .border_b_1().border_color(color(chrome.line)).text_size(self.small()).text_color(color(if warn { chrome.ink.strong } else { chrome.ink.secondary }))
                .when(warn, |d| d.child(div().flex_none().text_color(color(palette.accent)).child("▲")))
                .child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(line))
                .when_some(opens, |d, command| d.cursor_pointer().hover(move |d| d.bg(color(chrome.hover)))
                    .child(div().flex_none().text_color(color(chrome.ink.normal)).child(command.label()))
                    .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx))))
        }));
        let body = div().flex_1().min_h(px(0.0)).flex().flex_col().overflow_hidden();
        let Some(s) = shown else {
            let hint = format!("{} runs the statement at the caret · {} runs the file · {} SQL commands",
                Command::Run.key(false).unwrap_or_default(), Command::RunFile.key(false).unwrap_or_default(), Command::ShowCommands.key(false).unwrap_or_default());
            let hint = if self.sql.connections().is_empty() { self.sql.connections_hint() } else { hint };
            return (div().flex().flex_col().size_full().child(header).child(body.px(px(12.0 * k)).pt(px(8.0 * k)).text_color(dim).child(div().debug_selector(|| "results-hint".into()).child(hint))), None);
        };
        let mut kept = None;
        let content = match &s.state {
            State::Failed(e) => Some(div().px(px(12.0 * k)).pt(px(8.0 * k)).text_color(color(palette.error)).font(self.font.clone()).text_size(px(self.font_size)).child(SharedString::from(e.clone())).into_any_element()),
            _ if s.rows.columns().is_empty() => None,
            // The grid's scroll stays as it was, for the table's return.
            _ if s.plot.is_some() => s.plot.clone().map(|plot| div().size_full().px_2().child(self.chart_view(s, plot, lenz_gpui::icon_font(cx), palette, pane_w - 16.0, cx)).into_any_element()),
            _ => {
                let (grid, scroll) = self.grid(s, palette, cx);
                kept = Some(scroll);
                Some(grid.into_any_element())
            }
        };
        // The last row: the filter being typed, more rows to fetch, and staged edits with what applies them. While the
        // connection is read-only, Allow Writes… stands where Apply will.
        let edits = !s.edits.is_empty();
        let footer = self.footer(cx).then(|| div().h(px(self.head_h())).flex_none().flex().items_center().gap(px(4.0 * k)).px(px(8.0 * k)).overflow_hidden()
            .bg(color(chrome.bar)).border_t_1().border_color(color(chrome.line))
            .when_some(filtering, |d, f| d.child(div().flex().flex_none().items_center().gap(px(6.0 * k)).w(px((280.0 * k).min(pane_w - 16.0 * k))).px(px(6.0 * k)).border_1().rounded(px(5.0))
                .border_color(color(palette.accent)).bg(color(palette.bg)).text_color(color(palette.fg))
                .child(ui::glyph(&self.ui, k, glyphs::FILTER, 14.0).text_color(dim))
                .child(self.text_box(TextField::ResultFilter(s.id), f, "text-filter".into(), palette, cx))))
            .children(self.marked(s, palette, cx))
            .child(div().flex_1())
            .when(more, |d| d.child(self.button("FetchMore", Command::FetchMore, palette, cx)).child(self.button("FetchAll", Command::FetchAll, palette, cx))
                .when(s.total.is_none(), |d| d.child(self.button("CountRows", Command::CountRows, palette, cx))))
            .when(edits, |d| d
                .child(self.tool("discard", glyphs::DISCARD, if words { "Discard" } else { "" }, Command::DiscardEdits, small, palette, cx))
                .child(self.tool("preview", glyphs::EYE, if words { "Preview" } else { "" }, Command::PreviewChanges, small, palette, cx))
                .child(match self.sql.apply_control(self.session(cx)) {
                    Command::AllowWrites => self.tool("allow-writes", glyphs::UNLOCK, Command::AllowWrites.label(), Command::AllowWrites, small, palette, cx),
                    _ => self.tool("apply", glyphs::CHECK, "Apply", Command::ApplyEdits, Look { primary: true, ..small }, palette, cx),
                })));
        (div().flex().flex_col().size_full().child(header).child(body.child(div().flex_1().min_h(px(0.0)).children(content))).children(footer), kept)
    }

    /// The line above a comparison (how many rows changed, are new, gone or the same, each showing those rows alone, then
    /// what rows are matched by and what is left out) or a plan. It scrolls sideways where the pane is narrow.
    fn chips(&self, chips: Vec<sql_core::diff::Chip>, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (k, chrome) = (self.k(1.0), self.chrome(palette));
        let chips = chips.into_iter().enumerate().map(|(n, chip)| {
            let tone = match chip.mark {
                sql_core::table::Mark::Edited => Some(palette.status[2]),
                sql_core::table::Mark::Added => Some(palette.status[0]),
                sql_core::table::Mark::Deleted => Some(palette.error),
                sql_core::table::Mark::None => None,
            };
            let command = chip.command;
            div().id(("diff-chip", n)).debug_selector(move || format!("diff-chip-{n}")).flex_none().h(px(22.0 * k)).px(px(8.0 * k)).flex().items_center().gap(px(6.0 * k)).rounded(px(4.0))
                .text_color(color(if chip.on { chrome.ink.strong } else { chrome.ink.normal }))
                .when(chip.on, |d| d.bg(color(chrome.on)))
                .children(tone.map(|t| div().size(px(8.0 * k)).rounded(px(2.0)).bg(color(t))))
                .child(chip.label)
                .when_some(command, |d, command| d.cursor_pointer().hover(move |d| d.bg(color(chrome.hover)))
                    .tooltip(tip_view(command.label().into(), palette))
                    .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx))))
        }).collect::<Vec<_>>();
        div().id("diff-chips").debug_selector(|| "diff-chips".into()).h(px(self.head_h())).flex_none().flex().items_center().px(px(6.0 * k)).gap(px(2.0 * k)).overflow_x_scroll().whitespace_nowrap()
            .border_b_1().border_color(color(chrome.line)).text_size(self.small()).children(chips)
    }

    /// The chart's mark with what shows its rows, or over those rows their name and the way back to the chart.
    fn marked(&self, s: &Statement, palette: &Palette, cx: &mut Context<Self>) -> Option<Div> {
        let k = self.k(1.0);
        let (words, id, command, clear) = match (&s.plot, &s.mark, &s.view.only) {
            (Some(plot), Some((mark, _)), _) => (plot.mark_line(mark)?, "show-these-rows", Command::ShowTheseRows, Command::MarkChart(None)),
            (None, _, Some(only)) => (format!("Rows behind {}", only.name), "back-to-chart", Command::ShowChart, Command::ClearColumnFilters),
            _ => return None,
        };
        let label = command.label();
        Some(div().flex().items_center().gap(px(6.0 * k)).min_w(px(0.0))
            .child(div().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().debug_selector(|| "marked".into()).child(words))
            .child(self.tool(id, if s.plot.is_some() { glyphs::TABLE } else { chart::CHART }, label, command, Look { small: true, ..Look::default() }, palette, cx))
            .child(self.tool("clear-mark", glyphs::CLOSE, "", clear, Look { small: true, ..Look::default() }, palette, cx)))
    }

    /// The result as a table: a header row of names with dimmed types, a row-number column, a line under each row,
    /// numbers right-aligned, NULL dimmed, the selected rectangle highlighted. A click selects a value (Shift
    /// extends), a drag extends, a row number selects its row, a header sorts and its right edge resizes the column,
    /// the wheel moves the selection. Returns the grid's statement and first row as shown.
    fn grid(&self, s: &Statement, palette: &Palette, cx: &mut Context<Self>) -> (Stateful<Div>, GridScroll) {
        let shown = self.rows_shown(cx);
        let row_at = s.cursor.0;
        let same = self.grid.0 == s.id;
        let mut top = if same { self.grid.1 } else { 0 };
        if !same || self.grid.2 != s.cursor {
            if row_at < top { top = row_at; }
            if row_at >= top + shown { top = row_at + 1 - shown; }
            // The columns slide to show the cursor's (after the row numbers'), and the row numbers with the first.
            self.columns.scroll_to_item(if s.cursor.1 == 0 { 0 } else { s.cursor.1 + 1 });
        }
        top = top.min(s.order.len().saturating_sub(shown));
        let active = self.sql.area() == Area::Results;
        let selected_bg = color(if active { palette.sel_bg } else { palette.selected_bg });
        let ink = palette.ink(palette.bg);
        let (line, dim) = (color(mix(palette.bg, palette.fg, 0.09)), color(ink.secondary));
        let char_w = self.font_size * 0.6;
        let (h, pad, small) = (px(self.grid_h()), self.k(10.0), self.k(12.0));
        let id = s.id;
        let cell = |d: Div| d.h(h).px(px(pad)).flex().items_center().overflow_hidden().whitespace_nowrap().border_b_1().border_color(line);
        // The header's marks: a key's or a reference's, a column filter's, the sort's.
        let head_marks = |c: usize| usize::from(matches!(s.column_role(c), Some(sql_core::table::Role::Key(_) | sql_core::table::Role::Reference(_))))
            + usize::from(s.view.columns.contains_key(&c)) + usize::from(s.view.sort.is_some_and(|(sc, _)| sc == c));
        let numbers = (top + 1..=top + shown.min(s.order.len().saturating_sub(top))).map(|n| n.to_string()).collect::<Vec<_>>();
        let number_w = numbers.last().map_or(1, String::len).max(1) as f32 * char_w + 2.0 * pad;
        let mut cols = vec![div().flex().flex_col().flex_none().w(px(number_w)).text_color(dim)
            .child(cell(div()).bg(color(palette.header_bg)))
            .children(numbers.into_iter().enumerate().map(|(n, label)| {
                let row = top + n;
                cell(div()).justify_end().cursor_pointer().child(label).id(("row", row)).debug_selector(move || format!("row-{row}"))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| this.command(Command::SelectRow(row), window, cx)))
            }))];
        for (c, column) in s.rows.columns().iter().enumerate() {
            let kind = s.rows.type_label(c).into_owned();
            let sort = s.view.sort.filter(|(sc, _)| *sc == c).map(|(_, up)| if up { glyphs::ARROW_UP } else { glyphs::ARROW_DOWN });
            let fit = s.order.iter().skip(top).take(shown).filter_map(|&r| Some(s.written(s.shown_value(r, c)?).chars().count() + s.was(r, c).map_or(0, |v| v.display().chars().count() + 3)))
                .max().unwrap_or(4);
            let (least, most) = s.width(c).unwrap_or((4, 40));
            let fit = fit.clamp(least, most);
            let head = self.ui.width(&column.name, self.ui_size, true) + self.ui.width(&kind, small, false) + self.k(6.0) + head_marks(c) as f32 * self.k(18.0);
            let fit = (fit as f32 * char_w).max(head.min(most as f32 * char_w)).ceil() + 2.0 * pad;
            let width = self.widths.get(&(id, c)).copied().unwrap_or(fit);
            let numeric = s.rows.numeric(c);
            let mut cells = Vec::with_capacity(shown);
            let typing = self.sql.typing(self.session(cx));
            for (n, &r) in s.order.iter().skip(top).take(shown).enumerate() {
                let value = s.shown_value(r, c);
                let null = matches!(value, Some(sql_core::result::Value::Null));
                let text = value.map(|v| s.written(v).into_owned()).unwrap_or_default();
                let row = top + n;
                let mark = s.mark(r, c);
                // The cell typed in holds a field; a staged value is tinted, a row to delete struck through.
                let field = (typing == Some((row, c))).then(|| s.edits.typing.as_ref().map(|t| t.2.clone()).unwrap_or_default());
                let content = match field {
                    Some(text) => self.text_box(TextField::Cell(id), text, "text-cell".into(), palette, cx).into_any_element(),
                    // A comparison's changed value after the one it was.
                    None => match s.was(r, c) {
                        Some(was) => div().flex().whitespace_nowrap().child(div().text_color(dim).child(format!("{} → ", was.display()))).child(text).into_any_element(),
                        None => text.into_any_element(),
                    },
                };
                cells.push(cell(div())
                    .id(("value", c * 1_000_000 + row))
                    .debug_selector(move || format!("value-{row}-{c}"))
                    .when(numeric, |d| d.justify_end())
                    .when(null, |d| d.text_color(dim).italic())
                    .when(mark == sql_core::table::Mark::Edited, |d| d.bg(color(mix(palette.bg, if s.diff.is_some() { palette.status[2] } else { palette.syntax.string }, 0.22))))
                    .when(mark == sql_core::table::Mark::Deleted, |d| d.bg(color(mix(palette.bg, palette.error, 0.18))).line_through().text_color(color(palette.error)))
                    // A row to insert tinted in the added files' colour.
                    .when(mark == sql_core::table::Mark::Added, |d| d.bg(color(mix(palette.bg, palette.status[0], 0.16))))
                    .when(s.selected(row, c), |d| d.bg(selected_bg))
                    .when_some(s.bar(r, c), |d, part| d.relative().child(div().debug_selector(move || format!("bar-{row}")).absolute().left(px(0.0)).top(px(self.k(3.0))).bottom(px(self.k(3.0))).w(gpui::relative(part)).bg(color(mix(palette.bg, palette.accent, 0.3)))))
                    .when(typing == Some((row, c)), |d| d.border_1().border_color(color(palette.accent)))
                    .child(content)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.selecting = true;
                        let command = if ev.modifiers.shift { Command::ExtendTo { row, column: c } } else { Command::SelectValue { row, column: c } };
                        this.command(command, window, cx);
                    }))
                    // A right-click: the grid's menu where it was clicked.
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.menu_at = Some(ev.position);
                        this.command(Command::GridMenu { row, column: c }, window, cx);
                    }))
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                        let at = this.sql.results(this.session(cx)).and_then(Results::shown).map(|s| s.cursor);
                        if this.selecting && ev.dragging() && at != Some((row, c)) { this.command(Command::ExtendTo { row, column: c }, window, cx); }
                    })));
            }
            let edge = div().id(("edge", c)).debug_selector(move || format!("edge-{c}")).absolute().right(px(0.0)).top(px(0.0)).w(px(4.0)).h(h).cursor_col_resize()
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.column_drag = Some((id, c, f32::from(ev.position.x), width));
                    cx.stop_propagation();
                }));
            // What the column is to its table: a key's mark, a reference's, a column filter's; a computed column's
            // name in italics. Under the pointer, in words.
            let role = s.column_role(c);
            let filtered = s.view.columns.get(&c).cloned();
            let mark = |glyph: char, tone: u32| ui::glyph(&self.ui, self.k(1.0), glyph, 13.0).text_color(color(tone));
            let (head_mark, mut tip) = match &role {
                Some(sql_core::table::Role::Key(n)) => (Some(mark(glyphs::KEY, palette.syntax.number)), format!("{} · primary key, part {n}", column.name)),
                Some(sql_core::table::Role::Reference(t)) => (Some(mark(glyphs::LINK, palette.syntax.type_)), format!("{} · references {t}", column.name)),
                Some(sql_core::table::Role::Computed) => (None, format!("{} · computed by the statement: not editable", column.name)),
                _ => (None, format!("{} · {kind}", column.name)),
            };
            if let Some(f) = &filtered { tip.push_str(&format!(" · filtered by \"{f}\"")); }
            let computed = role == Some(sql_core::table::Role::Computed);
            cols.push(div()
                .flex()
                .flex_col()
                .w(px(width))
                .flex_none()
                .child(cell(div())
                    .id(("head", c))
                    .debug_selector(move || format!("head-{c}"))
                    .relative()
                    .bg(color(palette.header_bg))
                    .font(self.ui.strong.clone())
                    .text_size(px(self.ui_size))
                    .cursor_pointer()
                    .hover(|d| d.bg(color(mix(palette.header_bg, palette.selected_bg, 0.5))))
                    .when(numeric, |d| d.justify_end())
                    .child(div().flex().flex_row().items_center().gap(px(self.k(5.0)))
                        .children(head_mark)
                        .child(div().when(computed, |d| d.italic().font_weight(FontWeight::NORMAL)).child(column.name.clone()))
                        .child(div().text_color(dim).text_size(px(small)).font(self.ui.font.clone()).child(kind.to_lowercase()))
                        .children(sort.map(|g| mark(g, ink.normal)))
                        .children(filtered.map(|_| mark(glyphs::FILTER, palette.accent))))
                    .child(edge)
                    .tooltip(tip_view(tip, palette))
                    .on_click(cx.listener(move |this, _, window, cx| this.command(Command::Sort(c), window, cx))))
                .children(cells));
        }
        let grid = div()
            .id("grid")
            .flex()
            .flex_row()
            .size_full()
            .font(self.font.clone())
            .text_size(px(self.font_size))
            .overflow_x_scroll()
            .track_scroll(&self.columns)
            // The vertical wheel scrolls the rows alone, below; a horizontal one slides the columns.
            .restrict_scroll_to_axis()
            .children(cols)
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, window, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(this.grid_h())).y);
                if dy == 0.0 { return; }
                let rows = (dy.abs() / this.grid_h()).round().max(1.0) as usize;
                let (shown, len) = (this.rows_shown(cx), this.sql.results(this.session(cx)).and_then(Results::shown).map_or(0, |s| s.order.len()));
                let top = if dy < 0.0 { this.grid.1 + rows } else { this.grid.1.saturating_sub(rows) };
                this.grid.1 = top.min(len.saturating_sub(shown));
                // Scrolling to the last fetched rows asks for the next page, as moving there does.
                if top + shown >= len && this.sql.ready(&Command::FetchMore, this.session(cx)).is_ok() { this.command(Command::FetchMore, window, cx); }
                cx.notify();
                cx.stop_propagation();
            }));
        (grid, (s.id, top, s.cursor))
    }
}

/// A key's edit of a text field, a paste with the clipboard's text; none for an empty clipboard.
fn field_command(event: &KeyDownEvent, cx: &mut App) -> Option<FieldEdit> {
    lenz_gpui::field::command(event, cx).filter(|edit| *edit != FieldEdit::Paste)
}

/// The connection form's command for a key: Tab and Shift+Tab (or Down and Up) move, Left, Right and Space change the
/// kind or a field with choices, Enter submits, Escape cancels; typing edits the focused field.
fn form_key(form: &Form, key: &str, typed: Option<&str>, shift: bool) -> Option<Command> {
    let field = match form.focus { Stop::Field(field) => Some(field), _ => None };
    let kind = |by: usize| {
        let at = Kind::ALL.iter().position(|k| *k == form.kind).unwrap_or(0);
        Command::FormKind(Kind::ALL[(at + by) % Kind::ALL.len()])
    };
    // The Database dropdown, while open, takes the arrows, Enter and Escape; typing closes it.
    if let Some(at) = form.picking {
        match key {
            "up" => return Some(Command::DatabaseMove(Move::Up)),
            "down" => return Some(Command::DatabaseMove(Move::Down)),
            "home" | "pageup" => return Some(Command::DatabaseMove(Move::First)),
            "end" | "pagedown" => return Some(Command::DatabaseMove(Move::Last)),
            "enter" | "tab" => return Some(Command::PickDatabase(at)),
            "escape" => return Some(Command::Dismiss),
            _ => {}
        }
    }
    match (key, typed) {
        ("f4", _) if field == Some(Field::Database) => Some(Command::ListDatabases),
        ("tab", _) if shift => Some(Command::FormPrevious),
        ("tab" | "down", _) => Some(Command::FormNext),
        ("up", _) => Some(Command::FormPrevious),
        ("enter", _) => Some(Command::FormSubmit),
        ("escape", _) => Some(Command::Dismiss),
        ("left", _) if form.focus == Stop::Kind => Some(kind(Kind::ALL.len() - 1)),
        ("right" | "space", _) if form.focus == Stop::Kind => Some(kind(1)),
        // A field with choices steps through them; it takes no typing.
        ("left" | "right" | "space", _) if field.and_then(|f| form.choices(f)).is_some() => field.and_then(|f| form.cycled(f, key != "left")).map(Command::FormText),
        _ => None,
    }
}

/// A choice's word as a button shows it.
fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// A key as [`Command::key`] spells it: `Ctrl+Shift+Enter`, `F9`.
fn chord(k: &gpui::Keystroke) -> String {
    let mut out = String::new();
    if k.modifiers.control || k.modifiers.platform { out += "Ctrl+"; }
    if k.modifiers.alt { out += "Alt+"; }
    if k.modifiers.shift { out += "Shift+"; }
    let key = k.key.as_str();
    match key {
        "enter" => out += "Enter",
        _ if key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok()) => out += &key.to_uppercase(),
        // A letter is written as on its key, as [`Command::key`] does.
        _ if key.len() == 1 => out += &key.to_uppercase(),
        _ => out += key,
    }
    out
}

/// A dialog's button: outlined, lit under the pointer; `ready`: it can run now, else dimmed.
pub(crate) fn raised(d: Stateful<Div>, palette: &Palette, ready: bool) -> Stateful<Div> { boxed(d, palette, ready, false) }

/// [`raised`], or, for the one button a dialog is for, filled.
pub(crate) fn boxed(d: Stateful<Div>, palette: &Palette, ready: bool, primary: bool) -> Stateful<Div> {
    let ink = palette.ink(palette.bg);
    let d = d.flex().items_center().justify_center().py(px(3.0)).rounded(px(5.0)).border_1().border_color(color(mix(palette.border, palette.fg, 0.25)));
    if ready && primary {
        let (fill, text) = palette.primary();
        d.cursor_pointer().bg(color(fill)).border_color(color(fill)).text_color(color(text)).font_weight(FontWeight::SEMIBOLD)
    } else if ready {
        let (hover, press) = (mix(palette.bg, palette.fg, 0.12), mix(palette.bg, palette.fg, 0.2));
        d.cursor_pointer().text_color(color(ink.normal)).hover(move |b| b.bg(color(hover))).active(move |b| b.bg(color(press)))
    } else {
        d.text_color(color(ink.disabled))
    }
}

/// A popup menu's row: its icon, its label, its key, and why it cannot run.
type MenuRow = (Option<char>, String, Option<&'static str>, Option<&'static str>);

/// The icons in the grid's and the Database panel's menus: the usual actions carry one, the rest leave its column empty.
fn menu_icon(command: &Command) -> Option<char> {
    Some(match command {
        Command::Copy => glyphs::COPY,
        Command::ViewValue => glyphs::EYE,
        Command::FilterByValue => glyphs::FILTER,
        Command::EditCell | Command::EditConnection => glyphs::EDIT,
        Command::InsertRow => glyphs::ADD,
        Command::DeleteRows | Command::DeleteConnection => glyphs::TRASH,
        Command::RevertEdits => glyphs::DISCARD,
        Command::FollowReference => glyphs::LINK,
        Command::ExportResult => glyphs::EXPORT,
        Command::SaveChart => glyphs::SAVE,
        Command::OpenTable => glyphs::TABLE,
        Command::ObjectDetails => glyphs::INFO,
        Command::NewConsole => glyphs::NEW_FILE,
        Command::RefreshSchema => glyphs::REFRESH,
        Command::AllowWrites => glyphs::UNLOCK,
        Command::ReadOnly => glyphs::LOCK,
        _ => return None,
    })
}

/// A tooltip's builder: `text` in a small box in the dialog's colours.
pub(crate) fn tip_view(text: String, palette: &Palette) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let palette = *palette;
    move |_, cx| cx.new(|_| Tip(text.clone().into(), palette)).into()
}

impl Render for SqlWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.field_boxes.borrow_mut().clear();
        self.dots.begin();
        if self.sql.area() != self.area_seen {
            self.area_seen = self.sql.area();
            self.settle_focus(window, cx);
        }
        let palette = self.session(cx).state().palette().clone();
        // The pane's share of the room under the edge, clamped by the core: at least three lines, leaving Lenz Code's
        // view six, also after a resize.
        let height = f32::from(window.viewport_size().height);
        let line = self.line_h();
        let body_h = (height - self.top_h() - self.status_h()).max(0.0);
        self.pane_room = (body_h - EDGE).max(0.0);
        self.pane_h = self.sql.layout().pane_lines(self.pane_room / line, 6.0) * line;
        self.window_h = height;
        // The Database panel on the right keeps a third of the window at most; Lenz Code's view, its menu and
        // Back/Forward first, starts at the window's left edge.
        let total_w = f32::from(window.viewport_size().width);
        let char_w = lenz_gpui::cell_w(self.font_size);
        let panel_w = if self.sql.panel().shown { (f32::from(self.sql.panel().width) * char_w).min(total_w / 3.0).floor().max(0.0) } else { 0.0 };
        let right = if self.sql.panel().shown { panel_w + EDGE } else { 0.0 };
        (self.panel_x, self.panel_w) = (total_w - panel_w, panel_w);
        // Lenz Code's view lays out and places its own painted buttons in the room left of the panel and above the
        // pane, not the window.
        // A dashboard is a page in place of its file's text, or in the pane's place under it.
        // One in the other pane of a split view stands there beside the file in front and its results.
        let (dashed, over) = (self.sql.board(self.session(cx)).is_some(), self.sql.page_covers(self.session(cx)));
        let covers = dashed && over.is_some();
        if self.sql.page(self.session(cx)).is_none() { self.page = dash::Page::default(); }
        if covers { self.pane_h = 0.0; }
        let editor_h = if covers { body_h } else { (body_h - self.pane_h - EDGE).max(0.0) };
        let editor_w = (total_w - right).max(0.0);
        // An agent's panel at a side stands beside both, down to the status bar: they share what it leaves.
        let frame = gpui::Bounds { origin: gpui::point(px(0.0), px(self.top_h())), size: gpui::size(px(editor_w), px(body_h)) };
        let (work_x, work_w) = self.editor.update(cx, |v, _| v.host_frame(frame, body_h - editor_h, window));
        let run = self.run_buttons(work_w, &palette, cx);
        let taken = run.as_ref().map_or(0.0, |r| r.1);
        self.editor.update(cx, |v, _| v.host_tabs(taken));
        let panel = self.sql.panel().shown.then(|| self.panel(panel_w, body_h, &palette, window, cx));
        if panel.is_none() && !self.logos.is_empty() {
            self.logos.clear();
            self.logo_uploads.keep(Vec::new(), window);
        }
        let panel_accent = color(palette.accent);
        let panel_edge = self.sql.panel().shown.then(|| div()
            .id("panel-edge")
            .debug_selector(|| "panel-edge".into())
            .group("panel-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(editor_w + (EDGE - frame::GRIP) / 2.0))
            .w(px(frame::GRIP - 1.0))
            .flex()
            .justify_center()
            .cursor_col_resize()
            .child(div().w(px(EDGE)).h_full().bg(color(if self.panel_drag.is_some() { palette.accent } else { palette.border })).group_hover("panel-edge", move |d| d.bg(panel_accent)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.panel_drag = Some((f32::from(ev.position.x), this.sql.panel().width));
                cx.stop_propagation();
            })));
        let (pane, grid) = if dashed { (div().size_full().when(!covers, |d| d.child(self.page(None, cx))), None) } else { self.pane(&palette, work_w, cx) };
        if let Some(grid) = grid { self.grid = grid; }
        // The edge between Lenz Code's view and the pane: a line, and over it a handle three times as tall that
        // reaches into both (drawn last, so it gets the pointer there), lit while the pointer is over it. A double
        // click gives the pane its default height.
        let divider = div().h(px(EDGE)).flex_none().bg(color(palette.border));
        let accent = color(palette.accent);
        let handle = div()
            .id("pane-edge")
            .debug_selector(|| "pane-edge".into())
            .group("pane-edge")
            .absolute()
            .left(px(work_x))
            .w(px(work_w))
            .top(px(editor_h + (EDGE - frame::GRIP) / 2.0))
            .h(px(frame::GRIP))
            .flex()
            .flex_col()
            .justify_center()
            .cursor_row_resize()
            .child(div().h(px(EDGE)).when(self.resizing.is_some(), |d| d.bg(accent)).group_hover("pane-edge", move |d| d.bg(accent)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if ev.click_count >= 2 {
                    this.resizing = None;
                    if this.sql.ready(&Command::ResetPane, this.session(cx)).is_ok() { this.command(Command::ResetPane, window, cx); }
                    return;
                }
                this.resizing = Some((f32::from(ev.position.y), this.pane_h));
            }));
        // Nothing to run yet: what to connect, over the empty panes. Lenz Code's popups are drawn above it.
        let start = (self.sql.connections().is_empty() && self.session(cx).state().active().is_none())
            .then(|| div().absolute().left(px(work_x)).w(px(work_w)).top_0().bottom_0().child(self.start(self.editor.read(cx).modal.is_none(), &palette, cx)));
        let diagram = self.diagram_view(&palette, (total_w, body_h), window, cx);
        let root = div()
            .id("sql")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::capture_key))
            .on_modifiers_changed(cx.listener(Self::modifiers))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.double_shift.interrupt()))
            .on_mouse_move(cx.listener(Self::dragged))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::dropped))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(palette.bg))
            .text_color(color(palette.fg))
            .font(self.ui.font.clone())
            .text_size(px(self.ui_size))
            .line_height(px(self.k(20.0)))
            .child(self.top_bar(total_w, &palette, cx))
            .child(div().flex_1().min_h(px(0.0)).flex().relative().overflow_hidden()
                .child(div().w(px(editor_w)).flex_none().h_full().relative().overflow_hidden()
                    .child(self.editor.clone())
                    .child(div().absolute().left(px(work_x)).w(px(work_w)).top_0().children(run.map(|r| r.0)))
                    .when(over.is_some(), |d| d.child(div().absolute().size_full().child(self.page(over, cx))))
                    // Over Lenz Code's view, whose own part ends above it: the pointer here is the pane's alone.
                    .when(!covers, |d| d.child(div().absolute().occlude().left(px(work_x)).w(px(work_w)).top(px(editor_h)).bottom_0().flex().flex_col()
                        .on_mouse_move(cx.listener(Self::dragged))
                        .on_mouse_up(MouseButton::Left, cx.listener(Self::dropped))
                        .child(divider)
                        .child(div().id("pane").debug_selector(|| "pane".into()).h(px(self.pane_h)).flex_none().overflow_hidden().child(pane)))
                        .child(handle))
                    .children(start))
                .when(self.sql.panel().shown, |d| d.child(div().w(px(EDGE)).flex_none()))
                .children(panel)
                .children(panel_edge)
                .children(diagram))
            .child(self.status_bar(&palette, cx));
        // The form's cards' logos are kept only while it is open.
        if !matches!(self.sql.dialog(), Some(Dialog::Form(_))) && !self.kind_logos.is_empty() {
            self.kind_logos.clear();
            self.kind_uploads.keep(Vec::new(), window);
        }

        // After every chart is painted: the pictures none of them used go.
        let dots = self.dots.clone();
        let root = root.child(gpui::canvas(|_, _, _| (), move |_, _, window, _| dots.end(window)).absolute().size_0());
        let Some(dialog) = self.sql.dialog().cloned() else { return root };
        let mut max_w = 560.0;
        let panel = match &dialog {
            Dialog::RowMenu { selected } => return root.child(gpui::deferred(self.row_menu(*selected, &palette, cx)).with_priority(2)),
            Dialog::GridMenu { selected } => return root.child(gpui::deferred(self.grid_menu(*selected, &palette, cx)).with_priority(2)),
            Dialog::Commands { selected, filter } => self.command_menu(*selected, filter, &palette, cx),
            Dialog::Pages { title, pages, page } => {
                max_w = 820.0;
                let dim = color(palette.dim);
                let tabs = pages.iter().enumerate().map(|(i, pg)| {
                    let on = i == *page;
                    div()
                        .id(("page", i))
                        .debug_selector(move || format!("page-{i}"))
                        .relative()
                        .px_3()
                        .py_1()
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .when(on, |t| t.font_weight(FontWeight::SEMIBOLD).child(div().absolute().bottom_0().left_0().right_0().h(px(2.0)).bg(color(palette.accent))))
                        .when(!on, |t| t.text_color(dim).hover(|t| t.text_color(color(palette.fg)).bg(color(palette.selected_bg))))
                        .child(pg.label.clone())
                        .tooltip(tip_view(format!("{}  {}", pg.label, i + 1), &palette))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.about.set_offset(point(px(0.0), px(0.0)));
                            this.command(Command::ShowPage(i), window, cx);
                        }))
                }).collect::<Vec<_>>();
                let shown = pages.get(*page).map(|pg| self.highlighted(&pg.text, pg.lang, &palette, cx)).unwrap_or_default();
                let text = div()
                    .id("about")
                    .debug_selector(|| "page-text".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.about)
                    .px_3()
                    .py_1()
                    .font(self.font.clone())
                    .children(shown);
                let close = div().flex().justify_between().items_center().gap_2().p_2()
                    .child(div().pl_1().text_size(self.small()).text_color(dim).child("Tab or 1–9 turns the pages"))
                    .child(self.button("Close", Command::Dismiss, &palette, cx));
                div().id("pages").debug_selector(|| "pages".into()).h(px((height * 0.8).min(self.line_h() * 32.0)))
                    .child(Self::title(title.clone()))
                    .child(div().flex().flex_row().mx_2().border_b_1().border_color(color(palette.border)).children(tabs))
                    .child(text)
                    .child(close)
            }

            Dialog::Connections { selected, to } => {
                let rows = self.sql.connection_choices().into_iter().map(|(label, ready)| (label, ready.err())).collect();
                div().id("connections").child(Self::title(to.title())).child(self.list("connection", rows, *selected, &palette, cx))
            }
            Dialog::Schemas { selected, .. } | Dialog::AgentConnections { selected } | Dialog::MatchBy { selected, .. } => {
                let (title, rows) = self.sql.checklist(self.session(cx)).unwrap_or_default();
                div().id("schemas").child(Self::title(title)).child(self.checklist("schema", rows, *selected, &palette, cx))
            }
            Dialog::RunTargets { .. } => {
                let (labels, selected) = self.sql.run_targets(self.session(cx), 70).unwrap_or_default();
                let rows = labels.into_iter().map(|label| (label, None)).collect();
                div().id("run-targets").child(Self::title("Run")).child(self.list("target", rows, selected, &palette, cx))
            }
            Dialog::Delete { selected, name, .. } => {
                let rows = self.sql.delete_choices(self.session(cx)).iter().map(|(label, ready)| (label.to_string(), ready.err())).collect();
                div().id("delete").child(Self::title(format!("Delete {name}"))).child(self.list("choice", rows, *selected, &palette, cx))
            }
            Dialog::Chart { .. } | Dialog::Export(_) | Dialog::Compare(_) => {
                let (title, rows, selected) = self.sql.choices(self.session(cx)).unwrap_or_default();
                // Export's path and Compare's folder: their label, then the field.
                let field = match (&dialog, self.sql.text_field(self.session(cx)).map(|v| v.field)) {
                    (Dialog::Export(e), Some(TextField::ExportPath)) => Some((0, TextField::ExportPath, e.path.clone(), "text-export")),
                    (Dialog::Compare(c), Some(TextField::CompareFolder)) => Some((2, TextField::CompareFolder, c.folder.clone(), "text-folder")),
                    _ => None,
                };
                let field = field.and_then(|(row, field, text, selector)| {
                    rows.get(row)?;
                    let input = div().flex().flex_1().min_w(px(0.0)).items_center().h(px(self.k(30.0))).px(px(self.k(8.0))).rounded(px(5.0)).border_1().border_color(color(palette.accent)).bg(color(palette.bg))
                        .child(self.text_box(field, text, selector.into(), &palette, cx));
                    Some((row, input.into_any_element()))
                });
                let rows = rows.into_iter().map(|(label, ready)| (label, ready.err())).collect();
                div().id("choices").child(Self::title(title)).child(self.choices(rows, selected, field, &palette, cx))
            }
            Dialog::Pick(p) => {
                let (title, rows, selected) = self.sql.pick(self.session(cx)).unwrap_or_default();
                let field = (p.kind != PickKind::CopyAs).then(|| self.find_box(TextField::PickFilter, p.filter.clone(), "text-pick", &palette, cx));
                let hint = match p.kind {
                    PickKind::Snippets => Some("Enter inserts at the caret · Delete removes the selected one"),
                    PickKind::Sessions => Some("Enter cancels its query · Delete ends the session"),
                    _ => None,
                }.map(|hint| div().px_3().pb_1().text_size(self.small()).text_color(color(palette.dim)).child(hint));
                div().id("pick").child(Self::title(title)).children(field).child(self.pick_list(rows, selected, &palette, cx)).children(hint)
            }
            Dialog::Prompt(p) => self.prompt(p, &palette, cx),
            Dialog::Form(form) => self.form(form, &palette, window, cx),
            Dialog::AllowWrites { name, typed, .. } => {
                let note = format!("{name} is tagged Production. Type its name to allow writes; its statements then run in a transaction until Commit or Rollback.");
                let field = div().id("writes-name").debug_selector(|| "writes-name".into()).flex().mx_3().px_1().border_1().border_color(color(palette.error))
                    .bg(color(palette.bg)).child(self.text_box(TextField::WritesName, typed.clone(), "text-writes".into(), &palette, cx));
                let buttons = div().flex().justify_end().gap_2().p_2()
                    .child(self.button("writes-allow", Command::ConfirmWrites, &palette, cx))
                    .child(self.button("writes-cancel", Command::Dismiss, &palette, cx));
                div().id("allow-writes").child(Self::title(format!("Allow Writes on {name}")).text_color(color(palette.error)))
                    .child(div().px_3().pb_1().child(note)).child(field).child(buttons)
            }
            Dialog::History { selected, filter } => {
                let rows = self.sql.history_rows(self.session(cx));
                let list = if rows.is_empty() {
                    let none = if filter.is_empty() { ("No statements yet", "Run a statement on this connection first") } else { ("No statement has this text", "Change the text above") };
                    self.list("entry", vec![(none.0.into(), Some(none.1))], *selected, &palette, cx)
                } else { self.history_list(rows, *selected, &palette, cx) };
                let field = self.find_box(TextField::HistoryFilter, filter.clone(), "text-history", &palette, cx);
                div().id("history").child(Self::title("Query History")).child(field).child(list)
            }
            Dialog::About | Dialog::Value { .. } => {
                let (title, lines): (String, Vec<gpui::AnyElement>) = match &dialog {
                    // A value shown as JSON is highlighted as JSON.
                    Dialog::Value { title, text, cell: Some(v) } if v.mode == sql_core::result::ViewMode::Json =>
                        (title.clone(), self.highlighted(text, sql_core::highlight::Lang::Json, &palette, cx)),
                    Dialog::Value { title, text, .. } => (title.clone(), text.lines().map(|l| div().min_h(px(self.line_h())).child(l.to_owned()).into_any_element()).collect()),
                    _ => (Command::About.label().to_owned(), std::iter::once(lenz_content::about::version_line("lenz-sql"))
                        .chain(lenz_content::about::ROWS.iter().map(|(label, value)| format!("{label}: {value}")))
                        .map(|l| div().min_h(px(self.line_h())).child(l).into_any_element()).collect()),
                };
                let text = div()
                    .id("about")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.about)
                    .px_3()
                    .children(lines);
                let viewer = matches!(&dialog, Dialog::Value { cell: Some(_), .. });
                let close = div().flex().justify_end().gap_2().p_2()
                    .when(viewer, |d| d.child(self.button("value-mode", Command::ValueMode, &palette, cx))
                        .child(self.button("value-copy", Command::CopyValue, &palette, cx))
                        .child(self.button("value-edit", Command::EditValue, &palette, cx)))
                    .child(self.button("Close", Command::Dismiss, &palette, cx));
                // The viewer's text in the editor's font, as code; a plan's or details' too.
                let text = text.when(matches!(&dialog, Dialog::Value { .. }), |t| t.font(self.font.clone()).text_size(px(self.font_size)));
                div().id("about-box").child(Self::title(title)).child(text).child(close)
            }
        };
        // Over Lenz Code's popups, which paint after the window's other content.
        root.child(gpui::deferred(self.overlay(panel, max_w, &palette, cx)).with_priority(2))
    }
}
