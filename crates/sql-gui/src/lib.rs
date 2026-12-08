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
use lenz_content::{appearance::FontPreferences, theme::Palette, tree::Row};
use lenz_gpui::{color, tree};
use lenz_content::field_edit::{Command as FieldEdit, Cursor};
use sql_core::{Area, Command, Config, Dialog, Editor, Effect, Form, GridMove, MENU, Move, Probe, Results, Sql, State, Statement, Stop, TextField, Tx, connections::Kind, panel::Item};

mod chart;
#[cfg(test)]
mod tests;

/// The height of the edge between Lenz Code's view and the results pane, dragged to resize the pane.
pub(crate) const EDGE: f32 = 4.0;
/// The text fields a paint drew: each with its bounds and the caret it was drawn with.
type FieldBoxes = std::rc::Rc<std::cell::RefCell<Vec<(TextField, gpui::Bounds<gpui::Pixels>, Cursor)>>>;
/// The grid's statement, first shown row and the cursor then.
type GridScroll = (u64, usize, (usize, usize));
/// How often the run timer repaints while something runs; never when idle.
const TICK: Duration = Duration::from_millis(100);

/// A connection row's Edit mark (codicon `edit`, in Lenz Icons).
pub(crate) const EDIT_GLYPH: &str = "\u{ea73}";
/// The panel's filter button (codicon `search`, in Lenz Icons).
pub(crate) const SEARCH_GLYPH: &str = "\u{ea6d}";

/// A tooltip's text in the theme's popup: a button's keys, or a text field's whole value where its box cuts it.
struct Tip(SharedString, Palette);

impl Render for Tip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        lenz_gpui::popup::dialog(div(), &self.1).debug_selector(|| "tip".into()).max_w(px(360.0)).px_2().py_1().text_color(color(self.1.fg)).text_size(px(12.0)).child(self.0.clone())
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
const KEYS: [Command; 6] = [Command::ShowCommands, Command::Run, Command::RunFile, Command::Stop, Command::SwitchArea, Command::FocusPanel];

/// Run Lenz SQL until its window closes, opening `path` (an SQL file) in it when given.
pub fn run(path: Option<PathBuf>) {
    let (fonts, notices) = lenz_content::appearance::load();
    for notice in notices { eprintln!("lenz-sql: {notice}"); }
    code_gui::use_fonts(fonts.clone());
    // Results and connection picks are kept by the file's path as Lenz Code reports it.
    let path = path.map(|p| std::path::absolute(&p).unwrap_or(p));
    gpui_platform::application().run(move |cx: &mut App| {
        if let Err(e) = open_window(cx, Config::from_env, fonts, path) {
            eprintln!("lenz-sql: cannot open a window: {e}");
            cx.quit();
            return;
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Open Lenz SQL's window, with `path` open in Lenz Code's view; `make` builds its settings for the desktop's
/// appearance.
pub fn open_window(cx: &mut App, make: impl FnOnce(bool) -> Config + 'static, fonts: FontPreferences, path: Option<PathBuf>) -> Result<WindowHandle<SqlWindow>, String> {
    let options = WindowOptions {
        app_id: Some(sql_core::APP_ID.into()),
        focus: true,
        titlebar: Some(TitlebarOptions { title: Some(sql_core::APP_NAME.into()), ..Default::default() }),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        let dark = matches!(window.appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark);
        let (font, notice) = lenz_gpui::pick_mono(cx, fonts.font_family.as_deref());
        if let Some(notice) = notice { eprintln!("lenz-sql: {notice}"); }
        let view = cx.new(|cx| {
            let (sql, session) = Sql::new(make(dark));
            let root = sql.consoles().to_path_buf();
            let editor = cx.new(|cx| ReaderView::new(session, Some(root), cx));
            if let Some(path) = path { editor.update(cx, |v, cx| v.host_dispatch(Code::Open(path), cx)); }
            // Every change of Lenz Code's view (a key, a click, a file opened or closed) reaches the core.
            let observed = cx.observe(&editor, |w: &mut SqlWindow, _, cx| w.sync(cx));
            let replies = replies(&sql, cx);
            let line = (fonts.font_size * 1.4).round();
            let mut w = SqlWindow {
                sql,
                editor,
                focus: cx.focus_handle(),
                grid: (0, 0, (0, 0)),
                columns: ScrollHandle::new(),
                about: ScrollHandle::new(),
                menu: ScrollHandle::new(),
                pane_h: line * 12.0,
                pane_room: line * 30.0,
                resizing: None,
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
                chart_hover: None,
                field_boxes: Default::default(),
                field_drag: None,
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
    .map_err(|e| e.to_string())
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
    /// The About and value dialogs' scroll, and the lists'.
    pub(crate) about: ScrollHandle,
    menu: ScrollHandle,
    /// The results pane's height in pixels as the core's share gives it at the last draw, the room it shares with
    /// Lenz Code's view, and where a drag of its edge started (pointer y, height).
    pub(crate) pane_h: f32,
    pub(crate) pane_room: f32,
    resizing: Option<(f32, f32)>,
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
    font: gpui::Font,
    font_size: f32,
    /// Where the chart's X axis was last painted, and the X value under the pointer, snapped to its category or point.
    chart_frame: chart::Shared,
    chart_hover: Option<f64>,
    /// The text fields the last paint drew, with the caret each was drawn with: clicks find their characters there.
    field_boxes: FieldBoxes,
    /// A drag from a click in a text field: the field and its selection's anchor.
    field_drag: Option<(TextField, usize)>,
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
            Some(Dialog::Commands { selected } | Dialog::RowMenu { selected } | Dialog::Connections { selected, .. } | Dialog::History { selected, .. }
                | Dialog::Delete { selected, .. } | Dialog::Chart { selected, .. } | Dialog::Export(sql_core::Export { selected, .. }) | Dialog::Compare(sql_core::Compare { selected, .. }))
                => self.menu.scroll_to_item(*selected),
            // The form's note is its first item, the kind its second, then its fields; the buttons stay below.
            Some(Dialog::Form(form)) => match form.focus {
                Stop::Kind => self.menu.scroll_to_item(1),
                Stop::Field(field) => self.menu.scroll_to_item(2 + form.fields().iter().position(|f| *f == field).unwrap_or(0)),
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
        let window_keys = self.sql.dialog().is_some() || self.sql.area() != Area::Editor;
        let target = if window_keys { self.focus.clone() } else { self.editor.read(cx).focus_handle() };
        if !target.is_focused(window) { target.focus(window, cx); }
    }

    /// Keys reach an open dialog of Lenz Code's (it keeps them) or Lenz SQL's first, then Lenz SQL's keys, then the
    /// result grid; the rest go on to Lenz Code's view.
    fn capture_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.key(event, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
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
            else if let Some(edit) = self.field_key(&dialog, event, cx) { self.command(Command::Edit(edit), window, cx); }
            else if !ctrl && !alt { self.dialog_key(&dialog, key, typed, k.modifiers.shift, window, cx); }
            return true;
        }
        // Keys went back to Lenz Code's view by a click there.
        if self.sql.area() != Area::Editor && !self.focus.is_focused(window) { self.command(Command::SwitchArea, window, cx); }
        if self.sql.filtering(self.session(cx)).is_some() {
            match key {
                "escape" | "enter" => self.command(Command::EndFilter, window, cx),
                _ => if let Some(edit) = field_command(event, cx) { self.command(Command::Edit(edit), window, cx); },
            }
            return true;
        }
        let pressed = chord(k);
        if let Some(command) = KEYS.iter().find(|c| c.key(false) == Some(pressed.as_str())) {
            self.command(command.clone(), window, cx);
            return true;
        }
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
    fn panel_head(&self) -> f32 { self.line_h() * if self.sql.panel().filter().is_some() { 2.0 } else { 1.0 } }

    /// The panel's row under window point `y`, if one is shown there.
    fn panel_row_at(&self, y: f32) -> Option<usize> {
        let y = y - self.panel_head();
        if y < 0.0 { return None; }
        let i = self.panel_top + (y / self.line_h()) as usize;
        (i < self.sql.panel().rows().len()).then_some(i)
    }

    /// The x of a connection row's Edit mark from the panel's left edge, left of its problem's mark if it has one.
    fn edit_mark_x(&self, problem: bool) -> f32 {
        let char_w = lenz_gpui::cell_w(self.font_size);
        self.panel_w - 2.0 * char_w - if problem { 2.0 * char_w } else { 0.0 }
    }

    /// A click in the panel's rows: a chevron expands or collapses, a connection's Edit mark edits it, a node or
    /// console opens, another row is selected.
    fn panel_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(i) = self.panel_row_at(f32::from(ev.position.y)) else { return };
        let Some(row) = self.sql.panel().rows().get(i) else { return };
        let (x, char_w) = (f32::from(ev.position.x) - self.panel_x, lenz_gpui::cell_w(self.font_size));
        let chevron = tree::chevron(row.depth, char_w).contains(&x);
        let mark = self.edit_mark_x(row.problem.is_some());
        let command = match &row.item {
            Item::Connection(_) if (mark - 0.5 * char_w..mark + 1.5 * char_w).contains(&x) => Command::PanelEdit(i),
            _ if row.expanded.is_some() && chevron => Command::PanelToggle(i),
            _ if row.expanded.is_some() => Command::PanelActivate(i),
            Item::Console(_) | Item::AddConnection => Command::PanelActivate(i),
            _ => Command::PanelSelect(i),
        };
        self.command(command, window, cx);
    }

    /// The Database panel: its title with Add Connection and Hide, then the tree, scrolled to show the selection when
    /// it moved.
    fn panel(&mut self, width: f32, height: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let (line_h, char_w) = (self.line_h(), lenz_gpui::cell_w(self.font_size));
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
            let tone = if matches!(r.item, Item::Connection(_)) && self.sql.production(&r.connection) { palette.error } else { palette.fg };
            // A connection's Edit mark shows while the pointer is over its row or it is selected.
            let edit = r.is_connection() && (hover == Some(i) || Some(i) == selected);
            PanelRow { id: r.id.clone(), depth: r.depth, label: r.label.clone(), detail: r.detail.clone(), icon, expanded: r.expanded,
                highlight: p.highlight(&r.label), selected: Some(i) == selected, problem: r.problem.is_some(), note: r.item == Item::Note, tone, edit }
        }).collect();
        self.logo_uploads.keep(self.logos.values().cloned().collect(), window);
        #[cfg(any(test, feature = "test-support"))]
        let painted = { self.painted_logos.borrow_mut().clear(); self.painted_logos.clone() };
        let (font, font_size, pal) = (self.font.clone(), self.font_size, *palette);
        let rows = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let m = lenz_gpui::Metrics { font: &font, font_size, line_h, num_w: 0.0 };
            let f = tree::Frame { x: f32::from(bounds.origin.x), y: f32::from(bounds.origin.y), width: f32::from(bounds.size.width), char_w, focus,
                icon_w: icons::SIZE + 6.0, matched: (pal.accent, pal.bg) };
            let rows = shown.iter().map(|r| Row {
                id: &r.id, depth: r.depth, label: &r.label, icon: r.icon.as_ref(), expanded: r.expanded, tone: r.tone, highlight: &r.highlight,
                selected: r.selected, marked: false, ends: [r.problem.then_some(("!", pal.error)), None, None, None], disabled: r.note.then_some(""),
            });
            tree::paint(window, cx, m, &pal, &f, rows, |window, cx, icon, x, y| match icon {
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
                    let room = ((right - (g.label + (r.label.chars().count() as f32 + 2.0) * char_w)) / char_w).floor().max(0.0) as usize;
                    let len = r.detail.chars().count();
                    let text = if len <= room { r.detail.clone() } else if room >= 4 { format!("{}…", r.detail.chars().take(room - 1).collect::<String>()) } else { String::new() };
                    if !text.is_empty() { lenz_gpui::text(window, cx, m, right - text.chars().count() as f32 * char_w, y, &text, pal.dim); }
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
        let header = div()
            .h(px(line_h))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .px_2()
            .gap_1()
            .bg(color(palette.header_bg))
            .child(div().flex_1().whitespace_nowrap().overflow_hidden().text_color(color(palette.dim)).child("Database"))
            .child(div().id("panel-filter").debug_selector(|| "panel-filter".into()).px_1().cursor_pointer()
                .child(div().font(lenz_gpui::icon_font(cx)).child(SEARCH_GLYPH))
                .tooltip(tip(sql_core::panel::FILTER_HINT, *palette))
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::FilterPanel, window, cx))))
            .child(div().id("panel-add").debug_selector(|| "panel-add".into()).px_1().cursor_pointer().child("+")
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::AddConnection, window, cx))))
            .child(div().id("panel-hide").debug_selector(|| "panel-hide".into()).px_1().cursor_pointer().child("×")
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::TogglePanel, window, cx))));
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
                    let dy = f32::from(ev.delta.pixel_delta(px(this.line_h())).y);
                    let by = (dy.abs() / this.line_h()).round().max(1.0) as usize;
                    let len = this.sql.panel().rows().len();
                    this.panel_top = if dy < 0.0 { this.panel_top + by } else { this.panel_top.saturating_sub(by) }.min(len.saturating_sub(this.panel_page));
                    cx.notify();
                    cx.stop_propagation();
                })))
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
            .h(px(self.line_h()))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .mx_1()
            .px_1()
            .gap_1()
            .rounded_sm()
            .border_1()
            .border_color(color(palette.accent))
            .bg(color(palette.bg))
            .tooltip(tip(sql_core::panel::FILTER_HINT, *palette))
            .child(field)
            .child(div().id("panel-filter-clear").debug_selector(|| "panel-filter-clear".into()).px_1().cursor_pointer().text_color(color(palette.dim)).child("×")
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::ClearPanelFilter, window, cx))))
    }

    /// The grid rows the pane has room for: under its tab row, an open transaction's row, the grid's top line and
    /// header, and above the summary. Those rows of text take GPUI's text line height, the grid's rows a line each.
    fn rows_shown(&self, cx: &App) -> usize {
        let text = f32::from(gpui::phi().to_pixels(px(self.font_size).into(), px(self.font_size)));
        let bars = if self.sql.transaction(self.session(cx)).is_some() { 2.0 } else { 1.0 };
        ((self.pane_h - self.head_h() - bars * text - 1.0) / self.line_h() - 1.0).floor().max(1.0) as usize
    }

    /// The pane's heading: a line of text and the toggle's border and larger glyphs.
    fn head_h(&self) -> f32 {
        f32::from(gpui::phi().to_pixels(px(self.font_size).into(), px(self.font_size))) + 4.0
    }

    fn result_key(&mut self, key: &str, typed: Option<&str>, (ctrl, shift): (bool, bool), window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(column) = self.sql.results(self.session(cx)).and_then(Results::shown).map(|s| s.cursor.1) else { return false };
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
        let command = match (key, typed) {
            _ if ctrl && key == "c" => if shift { Command::CopyWithHeaders } else { Command::Copy },
            _ if ctrl && key == "a" => Command::SelectAllValues,
            _ if ctrl => return false,
            ("escape", _) => Command::SwitchArea,
            _ if to.is_some() && shift => Command::ExtendSelection(to.unwrap_or(GridMove::Up)),
            _ if to.is_some() => Command::MoveValue(to.unwrap_or(GridMove::Up)),
            // The chart's settings as a list for the keys; the table's value in full.
            ("enter", _) if self.sql.ready(&Command::ShowTable, self.session(cx)).is_ok() => Command::ChartResult,
            ("enter", _) => Command::ViewValue,
            (_, Some("s")) => Command::Sort(column),
            (_, Some("c")) if self.sql.ready(&Command::ShowTable, self.session(cx)).is_ok() => Command::ShowTable,
            (_, Some("c")) => Command::ShowChart,
            (_, Some("e")) => Command::ExportResult,
            (_, Some("f")) => Command::FetchMore,
            (_, Some("/")) => Command::EditFilter,
            (_, Some("[")) => Command::PreviousResult,
            (_, Some("]")) => Command::NextResult,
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
            Dialog::Commands { .. } | Dialog::RowMenu { .. } | Dialog::Connections { .. } | Dialog::Delete { .. } => list(key),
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
            Dialog::History { .. } => list(key),
            Dialog::About | Dialog::Value { .. } => {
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
                return cx.notify();
            }
        };
        if let Some(command) = command { self.command(command, window, cx); }
    }

    /// A button for `command`, with its core label and key, dimmed when unavailable; `id` names it for tests.
    fn button(&self, id: &'static str, command: Command, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = match command.key(false) { Some(key) => format!("{} {key}", command.label()), None => command.label().to_owned() };
        self.labelled_button(id, command, label, palette, cx)
    }

    /// A command's button showing `label`, dimmed while the command is unavailable.
    fn labelled_button(&self, id: &'static str, command: Command, label: String, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let ready = self.sql.ready(&command, self.session(cx)).is_ok();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .px_2()
            .rounded_sm()
            .cursor_pointer()
            .whitespace_nowrap()
            .bg(color(palette.status_bg))
            .when(!ready, |b| b.text_color(color(palette.dim)))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
    }

    /// A results heading's button: its label alone, so the result tabs keep their room; its key, and why it is
    /// unavailable, in its tooltip.
    fn heading_button(&self, id: &'static str, command: Command, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let ready = self.sql.ready(&command, self.session(cx));
        let mut tip = match command.key(false) { Some(key) => format!("{} ({key})", command.label()), None => command.label().to_owned() };
        if let Err(why) = ready { tip = format!("{tip}\n{why}"); }
        let (tip, tip_palette) = (SharedString::from(tip), *palette);
        let label = command.label().trim_end_matches('…').to_owned();
        self.labelled_button(id, command, label, palette, cx)
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone(), tip_palette)).into())
    }

    /// A dialog's box over a dimmed window; a click beside it closes it.
    fn overlay(&self, panel: Stateful<Div>, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let panel = lenz_gpui::popup::dialog(panel, palette)
            .w_full()
            .max_w(px(560.0))
            .max_h_full()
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
            .items_center()
            .justify_center()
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
            .child(panel)
    }

    /// A connection's row menu: at the right-click, or under the selected row from a key, kept inside the window;
    /// a click beside it closes it.
    fn row_menu(&self, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, rows) = self.sql.row_menu(self.session(cx)).unwrap_or_default();
        let rows = rows.into_iter().map(|(c, ready)| (c.label().to_owned(), ready.err())).collect();
        let line_h = self.line_h();
        let at = self.menu_at.unwrap_or_else(|| {
            let row = self.sql.panel().selected().unwrap_or(0).saturating_sub(self.panel_top);
            point(px(self.panel_x + 2.0 * lenz_gpui::cell_w(self.font_size)), px(line_h * (row as f32 + 2.0)))
        });
        let menu = lenz_gpui::popup::dialog(div().id("row-menu").debug_selector(|| "row-menu".into()), palette)
            .w(px(lenz_gpui::cell_w(self.font_size) * 42.0))
            .max_h(px(line_h * 12.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(Self::title(name).text_color(color(palette.dim)))
            .child(self.list("row-menu", rows, selected, palette, cx));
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

    fn title(text: impl Into<SharedString>) -> Div {
        div().px_3().py_1().font_weight(FontWeight::BOLD).child(text.into())
    }

    /// A list dialog's rows: each clickable, the selected one kept in view.
    fn list(&self, id: &'static str, rows: Vec<(String, Option<&'static str>)>, selected: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        self.list_with(id, rows, selected, None, palette, cx)
    }

    /// As [`Self::list`], with one row's label drawn as `field` (its index and element): a text field's.
    fn list_with(&self, id: &'static str, rows: Vec<(String, Option<&'static str>)>, selected: usize, field: Option<(usize, gpui::AnyElement)>,
        palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let dim = color(palette.dim);
        let mut field = field;
        let rows = rows.into_iter().enumerate().map(|(i, (label, reason))| {
            let label = match field.take_if(|(row, _)| *row == i) { Some((_, element)) => element, None => label.into_any_element() };
            div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .mx_1()
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
                .when(reason.is_some(), |row| row.text_color(dim))
                .child(label)
                .when_some(reason, |row, why| row.child(div().text_size(px(self.font_size * 0.9)).child(why)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))
        }).collect::<Vec<_>>();
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(rows)
    }

    /// The connection form: its note, kind and fields scroll; its outcome and buttons stay below them.
    fn form(&self, form: &Form, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (dim, error) = (color(palette.dim), color(palette.error));
        let small = px(self.font_size * 0.9);
        let label_w = px(self.font_size * 0.6 * 15.0);
        let focus_bg = color(lenz_gpui::popup::selected(palette));
        let kinds = Kind::ALL.into_iter().map(|kind| {
            let id = kind.key();
            div()
                .id(id)
                .debug_selector(move || format!("kind-{id}"))
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .border_1()
                .border_color(color(if kind == form.kind { palette.fg } else { palette.border }))
                .child(kind.label())
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::FormKind(kind), window, cx)))
        }).collect::<Vec<_>>();
        let kind = div()
            .id("form-kind")
            .debug_selector(|| "form-kind".into())
            .py_1()
            .px_1()
            .rounded_sm()
            .when(form.focus == Stop::Kind, |row| row.bg(focus_bg))
            .child(div().flex().items_center().child(div().w(label_w).flex_none().child("Kind")).child(div().flex().flex_wrap().gap_1().children(kinds)))
            .on_click(cx.listener(|this, _, window, cx| this.command(Command::FormFocus(Stop::Kind), window, cx)));
        let fields = form.fields().iter().map(|&field| {
            let focused = form.focus == Stop::Field(field);
            let ready = form.field_ready(field);
            let below = match (form.error(field), ready) {
                (Some(e), _) => Some((e.to_owned(), error)),
                (None, Err(why)) => Some((why.to_owned(), dim)),
                (None, Ok(())) => form.hint(field).map(|h| (h.to_owned(), dim)),
            };
            let name = format!("{field:?}").to_lowercase();
            // A field with choices shows its value between arrows; a text field is drawn with its caret, on the
            // window's background so its selection shows on the focused row.
            let value = match form.choices(field) {
                Some(_) => div().min_h(px(self.line_h())).child(format!("‹ {} ›", form.value(field))),
                None => {
                    // A field that takes no typing now is dimmed, as its label is.
                    let shade = Palette { fg: if ready.is_ok() { palette.fg } else { palette.dim }, ..*palette };
                    div().flex().bg(color(palette.bg)).child(self.text_box(TextField::Form(field), form.shown(field), format!("text-{name}").into(), &shade, cx))
                }
            };
            // A click on a focused field with choices takes the next one.
            let next = form.cycled(field, true).filter(|_| focused);
            div()
                .id(SharedString::from(format!("field-{name}")))
                .debug_selector(move || format!("field-{name}"))
                .py_1()
                .px_1()
                .rounded_sm()
                .when(focused, |row| row.bg(focus_bg))
                .when(ready.is_err(), |row| row.text_color(dim))
                .child(div().flex().items_start().child(div().w(label_w).flex_none().child(field.label()))
                    .child(value.flex_1().min_w(px(0.0)).px_1().border_1().border_color(color(palette.border))))
                .when_some(below, |row, (text, c)| row.child(div().pl(label_w).text_size(small).text_color(c).child(text)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let command = next.clone().map_or(Command::FormFocus(Stop::Field(field)), Command::FormText);
                    this.command(command, window, cx);
                }))
        }).collect::<Vec<_>>();
        let body = div()
            .id("form")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.menu)
            .px_2()
            .child(div().px_1().pb_1().text_size(small).text_color(dim).child(form.note()))
            .child(kind)
            .children(fields);
        let outcome = match &form.test {
            Probe::Idle => None,
            Probe::Testing(_) => Some(("Testing…".to_owned(), dim)),
            Probe::Passed(text) => Some((text.clone(), color(palette.fg))),
            Probe::Failed(e) => Some((format!("Test failed: {e}"), error)),
        };
        let buttons = [(Stop::Test, Command::FormTest), (Stop::Save, Command::FormSave), (Stop::Cancel, Command::Dismiss)].into_iter().map(|(stop, command)| {
            let id = format!("form-{}", stop.label().to_lowercase());
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .bg(color(if form.focus == stop { lenz_gpui::popup::selected(palette) } else { palette.status_bg }))
                .when(form.stop_ready(stop).is_err(), |b| b.text_color(dim))
                .child(stop.label())
                .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
        }).collect::<Vec<_>>();
        div()
            .id("form-box")
            .child(Self::title(form.title()))
            .child(body)
            .when_some(outcome, |b, (text, c)| b.child(div().px_3().pt_1().text_color(c).child(text)))
            .when_some(form.refused.clone(), |b, e| b.child(div().px_3().pt_1().text_color(error).child(e)))
            .child(div().flex().justify_end().gap_2().p_2().children(buttons))
    }

    /// The results pane: the active file's result tabs and Lenz SQL's buttons, then the shown result (its error or
    /// its grid) and its summary; a hint while the file has none. Returns the grid's statement and first row shown.
    fn pane(&mut self, palette: &Palette, pane_w: f32, cx: &mut Context<Self>) -> (Div, Option<GridScroll>) {
        let glyphs = lenz_gpui::icon_font(cx);
        let dim = color(palette.dim);
        let results = self.sql.results(self.session(cx));
        let filtering = self.sql.filtering(self.session(cx)).map(str::to_owned);
        let more = self.sql.ready(&Command::FetchMore, self.session(cx)).is_ok();
        let tabs = results.into_iter().flat_map(|r| r.statements.iter().enumerate().map(move |(n, s)| (n, s, n == r.shown))).map(|(n, s, shown)| {
            let mark = match &s.state { State::Done => "✓", State::Failed(_) => "✗", State::Running => "…", State::Stopped => "■", State::Queued | State::Skipped => "–" };
            let sql: String = s.sql.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect();
            div()
                .id(("tab", n))
                .debug_selector(move || format!("result-{n}"))
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .whitespace_nowrap()
                .when(shown, |t| t.bg(color(palette.selected_bg)))
                .child(format!("{} {mark} {sql}", n + 1))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ShowResult(n), window, cx)))
        }).collect::<Vec<_>>();
        let header = div()
            .h(px(self.head_h()))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .bg(color(palette.header_bg))
            .child(div().id("result-tabs").flex_1().min_w(px(lenz_gpui::cell_w(self.font_size) * 16.0)).flex().flex_row().gap_1().overflow_x_scroll().children(tabs))
            .children(results.and_then(Results::shown).and_then(|s| self.view_controls(s, glyphs.clone(), palette, cx)))
            .child(self.heading_button("Run", Command::Run, palette, cx))
            .child(self.heading_button("RunFile", Command::RunFile, palette, cx))
            .child(self.heading_button("Stop", Command::Stop, palette, cx))
            .child(self.heading_button("Panel", Command::FocusPanel, palette, cx))
            .child(self.heading_button("Commands", Command::ShowCommands, palette, cx));
        // An open write transaction keeps a row with Commit and Rollback first, whatever file is active; its text
        // takes the room left.
        let header = match self.sql.transaction(self.session(cx)).map(|(name, tx)| (name.to_owned(), tx)) {
            Some((name, tx)) => {
                let text = match tx { Tx::Aborted => format!("Transaction on {name} aborted: Rollback"), _ => format!("Transaction open on {name}") };
                let bar = div().flex().flex_row().items_center().gap_1().px_2().bg(color(palette.header_bg))
                    .child(self.button("Commit", Command::Commit, palette, cx))
                    .child(self.button("Rollback", Command::Rollback, palette, cx))
                    .child(div().debug_selector(|| "transaction".into()).flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap()
                        .text_color(color(palette.error)).font_weight(FontWeight::BOLD).child(text));
                div().flex().flex_col().child(bar).child(header)
            }
            None => div().child(header),
        };
        let body = div().flex_1().min_h(px(0.0)).px_2().flex().flex_col().overflow_hidden();
        let Some(s) = results.and_then(Results::shown) else {
            let hint = if self.sql.connections().is_empty() { self.sql.connections_hint() } else {
                format!("{} runs the statement at the caret · {} runs the file · {} SQL commands",
                    Command::Run.key(false).unwrap_or_default(), Command::RunFile.key(false).unwrap_or_default(), Command::ShowCommands.key(false).unwrap_or_default())
            };
            let hint = div().debug_selector(|| "results-hint".into()).child(hint);
            return (div().flex().flex_col().size_full().child(header).child(body.text_color(dim).child(hint)), None);
        };
        let mut kept = None;
        let content = match &s.state {
            State::Failed(e) => Some(div().text_color(color(palette.error)).child(SharedString::from(e.clone())).into_any_element()),
            _ if s.rows.columns().is_empty() => None,
            // The grid's scroll stays as it was, for the table's return.
            _ if s.plot.is_some() => s.plot.clone().map(|plot| self.chart_view(s, plot, glyphs, palette, pane_w - 16.0, cx)),
            _ => {
                let (grid, scroll) = self.grid(s, palette, cx);
                kept = Some(scroll);
                Some(grid.into_any_element())
            }
        };
        // The filter being typed is a text field after the summary.
        let filter = match &filtering {
            Some(_) => " · filter:".to_owned(),
            None if !s.view.filter.is_empty() => format!(" · filter: {}", s.view.filter),
            None => String::new(),
        };
        let summary = s.plot.as_ref().map_or_else(|| s.summary(), |plot| plot.summary());
        let summary = div().flex().flex_row().gap_2().text_color(dim).child(div().flex_none().debug_selector(|| "summary".into()).child(format!("{summary}{filter}")))
            .when_some(filtering, |d, f| d.child(div().flex().flex_1().min_w(px(0.0)).max_w(px(self.font_size * 0.6 * 40.0)).px_1().bg(color(palette.bg))
                .text_color(color(palette.fg)).child(self.text_box(TextField::ResultFilter(s.id), f, "text-filter".into(), palette, cx))))
            .when(more, |d| d.child(self.button("FetchMore", Command::FetchMore, palette, cx)));
        (div().flex().flex_col().size_full().child(header).child(body.child(div().flex_1().min_h(px(0.0)).children(content)).child(summary)), kept)
    }

    /// The result as a table: a header row of names with dimmed types, a row-number column, lines between cells,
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
        let (line, dim) = (color(palette.border), color(palette.dim));
        let char_w = self.font_size * 0.6;
        let h = px(self.line_h());
        let id = s.id;
        let cell = |d: Div| d.h(h).px_1().overflow_hidden().whitespace_nowrap().border_r_1().border_b_1().border_color(line);
        let numbers = (top + 1..=top + shown.min(s.order.len().saturating_sub(top))).map(|n| n.to_string()).collect::<Vec<_>>();
        let number_w = numbers.last().map_or(1, String::len).max(1) as f32 * char_w + 10.0;
        let mut cols = vec![div().flex().flex_col().flex_none().w(px(number_w)).text_color(dim)
            .child(cell(div()).bg(color(palette.header_bg)))
            .children(numbers.into_iter().enumerate().map(|(n, label)| {
                let row = top + n;
                cell(div()).flex().justify_end().cursor_pointer().child(label).id(("row", row)).debug_selector(move || format!("row-{row}"))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| this.command(Command::SelectRow(row), window, cx)))
            }))];
        for (c, column) in s.rows.columns().iter().enumerate() {
            let kind = s.rows.type_label(c).into_owned();
            let sort = match s.view.sort { Some((sc, true)) if sc == c => " ↑", Some((sc, false)) if sc == c => " ↓", _ => "" };
            let fit = s.order.iter().skip(top).take(shown).filter_map(|&r| s.rows.rows().get(r)?.get(c)).map(|v| v.display().chars().count())
                .chain([column.name.chars().count() + kind.chars().count() + sort.chars().count() + 1]).max().unwrap_or(4).clamp(4, 40);
            let width = self.widths.get(&(id, c)).copied().unwrap_or(fit as f32 * char_w + 10.0);
            let numeric = s.rows.numeric(c);
            let mut cells = Vec::with_capacity(shown);
            for (n, &r) in s.order.iter().skip(top).take(shown).enumerate() {
                let value = s.rows.rows().get(r).and_then(|row| row.get(c));
                let null = matches!(value, Some(sql_core::result::Value::Null));
                let text = value.map(|v| v.display().into_owned()).unwrap_or_default();
                let row = top + n;
                cells.push(cell(div())
                    .id(("value", c * 1_000_000 + row))
                    .debug_selector(move || format!("value-{row}-{c}"))
                    .when(numeric, |d| d.flex().justify_end())
                    .when(null, |d| d.text_color(dim).italic())
                    .when(s.selected(row, c), |d| d.bg(selected_bg))
                    .child(text)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.selecting = true;
                        let command = if ev.modifiers.shift { Command::ExtendTo { row, column: c } } else { Command::SelectValue { row, column: c } };
                        this.command(command, window, cx);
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
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .child(div().flex().flex_row().gap_1().child(column.name.clone()).child(div().text_color(dim).font_weight(FontWeight::NORMAL).child(kind)).child(sort))
                    .child(edge)
                    .on_click(cx.listener(move |this, _, window, cx| this.command(Command::Sort(c), window, cx))))
                .children(cells));
        }
        let grid = div()
            .id("grid")
            .flex()
            .flex_row()
            .border_t_1()
            .border_l_1()
            .border_color(line)
            .overflow_x_scroll()
            .track_scroll(&self.columns)
            // The vertical wheel scrolls the rows alone, below; a horizontal one slides the columns.
            .restrict_scroll_to_axis()
            .children(cols)
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, window, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(this.line_h())).y);
                if dy == 0.0 { return; }
                let rows = (dy.abs() / this.line_h()).round().max(1.0) as usize;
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
    match (key, typed) {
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
        _ => out += key,
    }
    out
}

impl Render for SqlWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.field_boxes.borrow_mut().clear();
        let palette = self.session(cx).state().palette().clone();
        // The pane's share of the room under the edge, clamped by the core: at least three lines, leaving Lenz Code's
        // view six, also after a resize.
        let height = f32::from(window.viewport_size().height);
        let line = self.line_h();
        self.pane_room = (height - EDGE).max(0.0);
        self.pane_h = self.sql.layout().pane_lines(self.pane_room / line, 6.0) * line;
        // The Database panel on the right keeps a third of the window at most; Lenz Code's view, its menu and
        // Back/Forward first, starts at the window's left edge.
        let total_w = f32::from(window.viewport_size().width);
        let char_w = lenz_gpui::cell_w(self.font_size);
        let panel_w = if self.sql.panel().shown { (f32::from(self.sql.panel().width) * char_w).min(total_w / 3.0).max(0.0) } else { 0.0 };
        let right = if self.sql.panel().shown { panel_w + EDGE } else { 0.0 };
        (self.panel_x, self.panel_w) = (total_w - panel_w, panel_w);
        // Lenz Code's view lays out and places its own painted buttons in the room left of the panel and above the
        // pane, not the window.
        let editor_h = (height - self.pane_h - EDGE).max(0.0);
        let frame = gpui::Bounds { origin: gpui::point(px(0.0), px(0.0)), size: gpui::size(px((total_w - right).max(0.0)), px(editor_h)) };
        self.editor.update(cx, |v, _| v.host_frame(frame));
        let panel = self.sql.panel().shown.then(|| self.panel(panel_w, height, &palette, window, cx));
        if panel.is_none() && !self.logos.is_empty() {
            self.logos.clear();
            self.logo_uploads.keep(Vec::new(), window);
        }
        let panel_accent = color(palette.accent);
        let panel_edge = self.sql.panel().shown.then(|| div()
            .id("panel-edge")
            .debug_selector(|| "panel-edge".into())
            .w(px(EDGE))
            .h_full()
            .flex_none()
            .cursor_col_resize()
            .bg(color(if self.panel_drag.is_some() { palette.accent } else { palette.border }))
            .hover(move |d| d.bg(panel_accent))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.panel_drag = Some((f32::from(ev.position.x), this.sql.panel().width));
                cx.stop_propagation();
            })));
        let (pane, grid) = self.pane(&palette, (total_w - right).max(0.0), cx);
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
            .left_0()
            .right_0()
            .top(px(editor_h - EDGE))
            .h(px(EDGE * 3.0))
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
        let root = div()
            .id("sql")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::capture_key))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if this.field_drag_to(ev, window, cx) { return; }
                if let Some((from, cells)) = this.panel_drag {
                    // The edge is the panel's left side: a drag to the left widens it.
                    let by = ((from - f32::from(ev.position.x)) / lenz_gpui::cell_w(this.font_size)).round() as i32;
                    let width = (i32::from(cells) + by).clamp(0, i32::from(u16::MAX)) as u16;
                    if width != this.sql.panel().width { this.command(Command::PanelWidth(width), window, cx); }
                    return;
                }
                if let Some((id, column, from, w)) = this.column_drag {
                    this.widths.insert((id, column), (w + f32::from(ev.position.x) - from).max(3.0 * this.font_size * 0.6));
                    return cx.notify();
                }
                if let Some((from, cells)) = this.bar_drag {
                    // The edge is the bar's left side: a drag to the left widens it.
                    let by = ((from - f32::from(ev.position.x)) / lenz_gpui::cell_w(this.font_size)).round() as i32;
                    let width = (i32::from(cells) + by).clamp(0, i32::from(u16::MAX)) as u16;
                    if width != this.sql.layout().bar { this.command(Command::ChartBarWidth(width), window, cx); }
                    return;
                }
                let Some((from, h)) = this.resizing else { return };
                let line = this.line_h();
                let share = sql_core::layout::Layout::share_of((h + from - f32::from(ev.position.y)) / line, this.pane_room / line);
                if this.sql.layout().share != Some(share) { this.command(Command::PaneShare(share), window, cx); }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, window, cx| {
                this.resizing = None;
                this.bar_drag = None;
                this.selecting = false;
                this.column_drag = None;
                this.panel_drag = None;
                // A click on the pane's background took the keys from where the core says they are.
                if this.focus.is_focused(window) { this.settle_focus(window, cx); }
            }))
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(color(palette.bg))
            .text_color(color(palette.fg))
            .font(self.font.clone())
            .text_size(px(self.font_size))
            .child(div().flex_1().min_w(px(0.0)).h_full().relative().flex().flex_col().overflow_hidden()
                .child(div().h(px(editor_h)).flex_none().child(self.editor.clone()))
                .child(divider)
                .child(div().id("pane").debug_selector(|| "pane".into()).h(px(self.pane_h)).flex_none().overflow_hidden().child(pane))
                .child(handle))
            .children(panel_edge)
            .children(panel);
        let Some(dialog) = self.sql.dialog().cloned() else { return root };
        let panel = match &dialog {
            Dialog::RowMenu { selected } => return root.child(gpui::deferred(self.row_menu(*selected, &palette, cx)).with_priority(2)),
            Dialog::Commands { selected } => {
                let rows = MENU.iter().map(|c| {
                    let label = match c.key(false) { Some(key) => format!("{}  {key}", c.label()), None => c.label().to_owned() };
                    (label, self.sql.ready(c, self.session(cx)).err())
                }).collect();
                div().id("commands").child(Self::title("SQL Commands")).child(self.list("command", rows, *selected, &palette, cx))
            }
            Dialog::Connections { selected, to } => {
                let rows = self.sql.connection_choices().into_iter().map(|(label, ready)| (label, ready.err())).collect();
                div().id("connections").child(Self::title(to.title())).child(self.list("connection", rows, *selected, &palette, cx))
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
                    let label = rows.get(row)?.0.split_once(": ").map(|(head, _)| head.to_owned())?;
                    let input = div().flex().flex_1().min_w(px(0.0)).px_1().border_1().border_color(color(palette.border)).bg(color(palette.bg))
                        .child(self.text_box(field, text, selector.into(), &palette, cx));
                    Some((row, div().flex().items_center().gap_1().child(label).child(input).into_any_element()))
                });
                let rows = rows.into_iter().map(|(label, ready)| (label, ready.err())).collect();
                div().id("choices").child(Self::title(title)).child(self.list_with("choice", rows, selected, field, &palette, cx))
            }
            Dialog::Form(form) => self.form(form, &palette, cx),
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
                let mut rows: Vec<(String, Option<&'static str>)> = self.sql.history_rows(self.session(cx)).into_iter().map(|row| (row, None)).collect();
                if rows.is_empty() { rows.push(("No statements yet".into(), Some("Run a statement on this connection first"))); }
                let field = div().flex().mx_3().px_1().border_1().border_color(color(palette.border)).bg(color(palette.bg))
                    .child(div().text_color(color(palette.dim)).pr_1().child("Filter"))
                    .child(self.text_box(TextField::HistoryFilter, filter.clone(), "text-history".into(), &palette, cx));
                div().id("history").child(Self::title("Query History")).child(field).child(self.list("entry", rows, *selected, &palette, cx))
            }
            Dialog::About | Dialog::Value { .. } => {
                let (title, lines): (String, Vec<String>) = match &dialog {
                    Dialog::Value { title, text } => (title.clone(), text.lines().map(str::to_owned).collect()),
                    _ => (Command::About.label().to_owned(), std::iter::once(lenz_content::about::version_line("lenz-sql"))
                        .chain(lenz_content::about::ROWS.iter().map(|(label, value)| format!("{label}: {value}"))).collect()),
                };
                let text = div()
                    .id("about")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.about)
                    .px_3()
                    .children(lines.into_iter().map(|line| div().min_h(px(self.line_h())).child(line)));
                let close = div().flex().justify_end().p_2().child(self.button("Close", Command::Dismiss, &palette, cx));
                div().id("about-box").child(Self::title(title)).child(text).child(close)
            }
        };
        // Over Lenz Code's popups, which paint after the window's other content.
        root.child(gpui::deferred(self.overlay(panel, &palette, cx)).with_priority(2))
    }
}

