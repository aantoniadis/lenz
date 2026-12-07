//! Lenz SQL's GPUI window: translates keys and clicks into `sql-core` commands (and the focused cell's editing input
//! into the hosted Lenz Code pane) and draws the notebook. The `lenz-sql` binary runs [`run`].
#![forbid(unsafe_code)]

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use code_core::session::{Command as Code, Session};
use code_gui::ReaderView;
use gpui::{
    App, Context, Div, Entity, FocusHandle, FontWeight, HighlightStyle, KeyDownEvent, MouseButton, MouseDownEvent,
    ScrollEvent, ScrollHandle, SharedString, Stateful, StyledText, Task, TitlebarOptions, Window, WindowHandle,
    WindowOptions, div, point, prelude::*, px, size,
};
use lenz_content::{appearance::FontPreferences, highlight::{Language, Parsed}, theme::Palette};
use lenz_gpui::color;
use sql_core::{Area, CellKind, Command, Config, Dialog, Editor, Effect, GridMove, MENU, Move, Sql, State, Statement};

#[cfg(test)]
mod tests;

/// How often the run timer repaints while something runs; never when idle.
const TICK: Duration = Duration::from_millis(100);

/// Run Lenz SQL until its window closes, with the notebook at `path` (an untitled one without).
pub fn run(path: Option<PathBuf>) {
    let (fonts, notices) = lenz_content::appearance::load();
    for notice in notices { eprintln!("lenz-sql: {notice}"); }
    code_gui::use_fonts(fonts.clone());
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

/// Open Lenz SQL's window on the notebook at `path`; `make` builds its settings for the desktop's appearance.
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
            let (sql, session) = Sql::new(make(dark), path.as_deref());
            let editor = cx.new(|cx| ReaderView::new(session, None, cx));
            let replies = replies(&sql, cx);
            SqlWindow {
                sql,
                editor,
                focus: cx.focus_handle(),
                grid: (0, 0),
                about: ScrollHandle::new(),
                menu: ScrollHandle::new(),
                notebook: ScrollHandle::new(),
                syntax: HashMap::new(),
                ticker: None,
                _replies: replies,
                font,
                font_size: fonts.font_size,
            }
        });
        let focus = view.read(cx).editor.read(cx).focus_handle();
        focus.focus(window, cx);
        view
    })
    .map_err(|e| e.to_string())
}

/// Database replies, applied as they come; the editor's own view takes its session's. The test executor refuses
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

/// The hosted editor as the core sees it: Lenz Code's commands go through its view, which keeps itself in step.
struct Hosted<'a, 'b> {
    view: &'a mut ReaderView,
    cx: &'a mut Context<'b, ReaderView>,
}

impl Editor for Hosted<'_, '_> {
    fn session(&self) -> &Session { self.view.session() }
    fn dispatch(&mut self, command: Code) { self.view.dispatch(command, self.cx); }
}

/// Grid rows a focused cell shows, and other cells.
const GRID_ROWS: usize = 12;
const GRID_ROWS_UNFOCUSED: usize = 5;

pub struct SqlWindow {
    pub(crate) sql: Sql,
    /// The focused cell's editor: Lenz Code's view of the hosted session.
    pub(crate) editor: Entity<ReaderView>,
    focus: FocusHandle,
    /// The focused grid's statement and first shown row.
    grid: (u64, usize),
    /// The About and value dialogs' scroll, the command menu's, and the notebook's.
    pub(crate) about: ScrollHandle,
    menu: ScrollHandle,
    notebook: ScrollHandle,
    /// Highlighted cells, by cell id, for the text they were parsed from.
    syntax: HashMap<u64, (Arc<str>, Parsed)>,
    /// Repaints the run timer while something runs.
    ticker: Option<Task<()>>,
    _replies: Task<()>,
    font: gpui::Font,
    font_size: f32,
}

impl SqlWindow {
    /// The core state this window presents.
    pub fn sql(&self) -> &Sql {
        &self.sql
    }

    /// The hosted editor's session.
    pub fn session<'a>(&self, cx: &'a App) -> &'a Session {
        self.editor.read(cx).session()
    }

    /// Applies waiting database replies and editor work; the test executor does not wake on other threads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        self.with_editor(cx, |sql, editor| sql.drain(editor));
        self.editor.update(cx, |v, cx| v.poll(cx));
        cx.notify();
    }

    fn line_h(&self) -> f32 {
        (self.font_size * 1.4).round()
    }

    fn with_editor<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Sql, &mut dyn Editor) -> R) -> R {
        let editor = self.editor.clone();
        let sql = &mut self.sql;
        editor.update(cx, |view, cx| f(sql, &mut Hosted { view, cx }))
    }

    /// Repaints ten times a second while something runs, and stops once nothing does.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if !self.sql.busy() || self.ticker.is_some() { return; }
        self.ticker = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            match this.update(cx, |w, cx| { cx.notify(); w.sql.busy() }) {
                Ok(true) => {}
                _ => {
                    let _ = this.update(cx, |w, _| w.ticker = None);
                    break;
                }
            }
        }));
    }

    /// Run a command; a refused one leaves its reason as the core's notice.
    pub(crate) fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let effect = self.with_editor(cx, |sql, editor| sql.run(command, editor).unwrap_or(Effect::None));
        if effect == Effect::Quit { return window.remove_window(); }
        self.settle_focus(window, cx);
        if let Some(Dialog::Commands { selected }) = self.sql.dialog() { self.menu.scroll_to_item(*selected); }
        if self.sql.dialog().is_none() { self.about.set_offset(point(px(0.0), px(0.0))); }
        self.tick(cx);
        cx.notify();
    }

    /// Dialogs and the result grid take keys at the window; the focused cell's editor otherwise.
    fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_keys = self.sql.dialog().is_some() || self.sql.area() == Area::Results;
        let target = if window_keys { self.focus.clone() } else { self.editor.read(cx).focus_handle() };
        if !target.is_focused(window) { target.focus(window, cx); }
    }

    fn focused_result(&self) -> Option<&Statement> {
        self.sql.book().cells().get(self.sql.book().focused()).and_then(|c| c.shown())
    }

    /// Keys reach the open dialog first, then the notebook's keys, then the result grid; the rest go on to the
    /// focused cell's editor.
    fn capture_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.key(event, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &event.keystroke;
        let (ctrl, shift, alt) = (k.modifiers.control || k.modifiers.platform, k.modifiers.shift, k.modifiers.alt);
        let key = k.key.as_str();
        let typed = k.key_char.as_deref().filter(|t| !ctrl && !alt && t.chars().count() == 1 && !t.chars().any(char::is_control));
        // Through any dialog: quit, and stop a run.
        match key {
            "q" if ctrl => { self.command(Command::Quit, window, cx); return true; }
            "f2" if ctrl => { self.command(Command::Stop, window, cx); return true; }
            _ => {}
        }
        if let Some(dialog) = self.sql.dialog().cloned() {
            // A dialog holds every key: none reaches the notebook or the editor under it.
            self.dialog_key(&dialog, key, typed, window, cx);
            return true;
        }
        if let Some(filter) = self.sql.filtering() {
            let mut text = filter.to_owned();
            match (key, typed) {
                ("escape" | "enter", _) => return { self.command(Command::EndFilter, window, cx); true },
                ("backspace", _) => { text.pop(); }
                (_, Some(typed)) => text.push_str(typed),
                _ => return true,
            }
            self.command(Command::Filter(text), window, cx);
            return true;
        }
        let command = match key {
            "f10" => Some(Command::ShowCommands),
            "f5" if shift => Some(Command::RunAll),
            "f5" => Some(Command::Run),
            "enter" if ctrl => Some(Command::Run),
            "s" if ctrl => Some(Command::Save),
            "up" if alt => Some(Command::PreviousCell),
            "down" if alt => Some(Command::NextCell),
            "f6" => Some(Command::SwitchArea),
            _ => None,
        };
        if let Some(command) = command {
            self.command(command, window, cx);
            return true;
        }
        match self.sql.area() {
            Area::Results => self.result_key(key, typed, window, cx),
            Area::Editor => {
                // Up on the first line and Down on the last move to the neighbouring cell, as the next line would.
                let edge = match key {
                    "up" if !ctrl && !shift && !alt => Command::EdgeUp,
                    "down" if !ctrl && !shift && !alt => Command::EdgeDown,
                    _ => return false,
                };
                if self.sql.ready(&edge, self.session(cx)).is_err() { return false; }
                self.command(edge, window, cx);
                true
            }
        }
    }

    fn result_key(&mut self, key: &str, typed: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(column) = self.focused_result().map(|s| s.cursor.1) else { return false };
        let command = match (key, typed) {
            ("escape", _) => Command::SwitchArea,
            ("up", _) => Command::MoveValue(GridMove::Up),
            ("down", _) => Command::MoveValue(GridMove::Down),
            ("pageup", _) => Command::MoveValue(GridMove::PageUp(GRID_ROWS)),
            ("pagedown", _) => Command::MoveValue(GridMove::PageDown(GRID_ROWS)),
            ("home", _) => Command::MoveValue(GridMove::First),
            ("end", _) => Command::MoveValue(GridMove::Last),
            ("left", _) => Command::MoveValue(GridMove::Left),
            ("right", _) => Command::MoveValue(GridMove::Right),
            ("enter", _) => Command::ViewValue,
            (_, Some("s")) => Command::Sort(column),
            (_, Some("f")) => Command::FetchMore,
            (_, Some("/")) => Command::EditFilter,
            (_, Some("[")) => Command::PreviousResult,
            (_, Some("]")) => Command::NextResult,
            _ => return false,
        };
        self.command(command, window, cx);
        true
    }

    fn dialog_key(&mut self, dialog: &Dialog, key: &str, typed: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let list = |key: &str| match key {
            "up" => Some(Command::MenuMove(Move::Up)),
            "down" => Some(Command::MenuMove(Move::Down)),
            "home" | "pageup" => Some(Command::MenuMove(Move::First)),
            "end" | "pagedown" => Some(Command::MenuMove(Move::Last)),
            "enter" => Some(Command::MenuRun),
            "escape" | "f10" => Some(Command::Dismiss),
            _ => None,
        };
        let command = match dialog {
            Dialog::Commands { .. } | Dialog::Connections { .. } => list(key),
            Dialog::History { filter, .. } => match (key, typed) {
                ("backspace", _) => { let mut f = filter.clone(); f.pop(); Some(Command::Filter(f)) }
                (k, _) if list(k).is_some() => list(k),
                (_, Some(text)) => Some(Command::Filter(format!("{filter}{text}"))),
                _ => None,
            },
            Dialog::Unsaved => match (key, typed) {
                ("enter", _) | (_, Some("s")) => Some(Command::SaveAndQuit),
                (_, Some("d")) => Some(Command::DiscardAndQuit),
                ("escape", _) | (_, Some("c")) => Some(Command::Dismiss),
                _ => None,
            },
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

    /// A button for `command`, with its core label, dimmed with its reason as a tooltip when unavailable; `id`
    /// names it for tests.
    fn button(&self, id: &'static str, command: Command, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let ready = self.sql.ready(&command, self.session(cx)).is_ok();
        let label = command.label();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .px_2()
            .rounded_sm()
            .cursor_pointer()
            .bg(color(palette.status_bg))
            .when(!ready, |b| b.text_color(color(palette.dim)))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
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
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.command(Command::Dismiss, window, cx)))
            .child(panel)
    }

    fn title(text: impl Into<SharedString>) -> Div {
        div().px_3().py_1().font_weight(FontWeight::BOLD).child(text.into())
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
                .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(palette))))
                .when(reason.is_some(), |row| row.text_color(dim))
                .child(label)
                .when_some(reason, |row, why| row.child(div().text_size(px(self.font_size * 0.9)).child(why)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))
        });
        div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(rows)
    }

    /// A cell that is not the editor: highlighted SQL, or Markdown with its headings set off; the running statement
    /// marked while its text is the text that ran. A click makes it the editor.
    fn text_cell(&mut self, i: usize, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(cell) = self.sql.book().cells().get(i) else { return div().id(("text", i)) };
        let (id, kind, text) = (cell.id, cell.kind, cell.stored().clone());
        let running = self.sql.running().filter(|(c, _)| *c == id && *cell.ran == *text).map(|(_, r)| r);
        let body = if kind == CellKind::Markdown {
            div().flex().flex_col().children(text.lines().map(|line| {
                let heading = line.starts_with('#');
                let shown = SharedString::from(if heading { line.trim_start_matches('#').trim_start().to_owned() } else { line.to_owned() });
                div().min_h(px(self.line_h())).when(heading, |d| d.font_weight(FontWeight::BOLD).text_color(color(palette.accent))).child(shown)
            }))
        } else {
            if !self.syntax.get(&id).is_some_and(|(t, _)| Arc::ptr_eq(t, &text)) {
                match lenz_content::highlight::parse_while(Language::Sql, text.clone(), || true) {
                    Some(parsed) => { self.syntax.insert(id, (text.clone(), parsed)); }
                    None => { self.syntax.remove(&id); }
                }
            }
            let spans = self.syntax.get(&id).map(|(_, p)| p.spans(0..text.split('\n').count())).unwrap_or_default();
            let (shown, highlights) = cell_highlights(&text, &spans, running, palette);
            div().child(StyledText::new(shown).with_highlights(highlights))
        };
        div()
            .id(("text", i))
            .debug_selector(move || format!("cell-{i}"))
            .pl_4()
            .cursor_pointer()
            .child(body)
            .on_click(cx.listener(move |this, _, window, cx| this.command(Command::FocusCell(i), window, cx)))
    }

    /// The cell's result tabs, then the shown result: its error, or its grid, and its summary.
    fn results(&mut self, i: usize, focused: bool, palette: &Palette, cx: &mut Context<Self>) -> Option<Div> {
        let cell = self.sql.book().cells().get(i)?;
        let s = cell.shown()?;
        let dim = color(palette.dim);
        let tabs = div().flex().flex_row().gap_1().children(cell.results.iter().enumerate().map(|(n, r)| {
            let mark = match &r.state { State::Done => "✓", State::Failed(_) => "✗", State::Running => "…", State::Stopped => "■", State::Queued | State::Skipped => "–" };
            let label = format!("{} {mark}", n + 1);
            div()
                .id(("tab", i * 1000 + n))
                .debug_selector(move || format!("result-{i}-{n}"))
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .when(n == cell.shown, |t| t.bg(color(palette.selected_bg)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.sql.book().focused() != i { this.command(Command::FocusCell(i), window, cx); }
                    this.command(Command::ShowResult(n), window, cx);
                }))
        }));
        let mut kept = None;
        let content = match &s.state {
            State::Failed(e) => Some(div().text_color(color(palette.error)).child(SharedString::from(e.clone())).into_any_element()),
            _ if s.rows.columns().is_empty() => None,
            _ => {
                let (grid, scroll) = self.grid(i, s, focused, palette, cx);
                kept = scroll;
                Some(grid.into_any_element())
            }
        };
        let filter = match (self.sql.filtering(), focused) {
            (Some(f), true) => format!(" · filter: {f}▏"),
            _ if !s.view.filter.is_empty() => format!(" · filter: {}", s.view.filter),
            _ => String::new(),
        };
        let more = focused && self.sql.ready(&Command::FetchMore, self.session(cx)).is_ok();
        let summary = div().flex().flex_row().gap_2().text_color(dim).child(format!("{}{filter}", s.summary()))
            .when(more, |d| d.child(self.button("FetchMore", Command::FetchMore, palette, cx)));
        let results = div().pl_4().pt_1().flex().flex_col().child(tabs).children(content).child(summary);
        if let Some(scroll) = kept { self.grid = scroll; }
        Some(results)
    }

    /// Column names with their types, then rows in the view's order around the cursor; numbers right-aligned, NULL
    /// dimmed. Clicking a value selects it, a header sorts by it, the wheel moves the selection. Returns the focused
    /// grid's statement and first row as shown.
    fn grid(&self, i: usize, s: &Statement, focused: bool, palette: &Palette, cx: &mut Context<Self>) -> (Stateful<Div>, Option<(u64, usize)>) {
        let shown = if focused { GRID_ROWS } else { GRID_ROWS_UNFOCUSED };
        let (row_at, column_at) = s.cursor;
        let mut top = if focused && self.grid.0 == s.id { self.grid.1 } else { 0 };
        if row_at < top { top = row_at; }
        if row_at >= top + shown { top = row_at + 1 - shown; }
        top = top.min(s.order.len().saturating_sub(shown));
        let active = focused && self.sql.area() == Area::Results;
        let char_w = self.font_size * 0.6;
        let columns = s.rows.columns();
        let base = color(palette.fg);
        let cols = (0..columns.len()).map(|c| {
            let head = format!("{} {}", columns[c].name, s.rows.type_label(c));
            let sort = match s.view.sort { Some((sc, true)) if sc == c => " ↑", Some((sc, false)) if sc == c => " ↓", _ => "" };
            let width = s.order.iter().skip(top).take(shown).filter_map(|&r| s.rows.rows().get(r)?.get(c)).map(|v| v.display().chars().count())
                .chain([head.chars().count() + sort.len()]).max().unwrap_or(4).clamp(4, 30);
            let numeric = s.rows.numeric(c);
            let cells = s.order.iter().skip(top).take(shown).enumerate().map(|(n, &r)| {
                let value = s.rows.rows().get(r).and_then(|row| row.get(c));
                let null = matches!(value, Some(sql_core::result::Value::Null));
                let text = value.map(|v| v.display().into_owned()).unwrap_or_default();
                let selected = active && top + n == row_at && c == column_at;
                let row = top + n;
                div()
                    .id(("value", (i * 64 + c) * 1_000_000 + row))
                    .debug_selector(move || format!("value-{i}-{row}-{c}"))
                    .h(px(self.line_h()))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(numeric, |d| d.flex().justify_end())
                    .when(null, |d| d.text_color(color(palette.dim)).italic())
                    .when(selected, |d| d.bg(color(palette.selected_bg)))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.sql.book().focused() != i { this.command(Command::FocusCell(i), window, cx); }
                        this.command(Command::SelectValue { row, column: c }, window, cx);
                    }))
            });
            div()
                .flex()
                .flex_col()
                .w(px(width as f32 * char_w + 8.0))
                .flex_none()
                .child(div()
                    .id(("head", i * 64 + c))
                    .debug_selector(move || format!("head-{i}-{c}"))
                    .h(px(self.line_h()))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::BOLD)
                    .text_color(base)
                    .cursor_pointer()
                    .child(format!("{head}{sort}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.sql.book().focused() != i { this.command(Command::FocusCell(i), window, cx); }
                        this.command(Command::Sort(c), window, cx);
                    })))
                .children(cells)
        });
        let grid = div()
            .id(("grid", i))
            .flex()
            .flex_row()
            .gap_3()
            .overflow_x_scroll()
            .children(cols)
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, window, cx| {
                if this.sql.book().focused() != i { return; }
                let dy = f32::from(ev.delta.pixel_delta(px(this.line_h())).y);
                let rows = (dy.abs() / this.line_h()).round().max(1.0) as usize;
                let to = if dy < 0.0 { GridMove::PageDown(rows) } else { GridMove::PageUp(rows) };
                this.command(Command::MoveValue(to), window, cx);
                cx.stop_propagation();
            }));
        (grid, focused.then_some((s.id, top)))
    }
}

/// A read-only SQL cell's text as shown (without CRs) and its highlights: per-line syntax `spans` over the shown
/// text, and the `running` statement's background (a byte range of `text`).
fn cell_highlights(text: &str, spans: &[Vec<(std::ops::Range<usize>, lenz_content::highlight::Capture)>], running: Option<std::ops::Range<usize>>, palette: &Palette) -> (SharedString, Vec<(std::ops::Range<usize>, HighlightStyle)>) {
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut start = 0;
    // Offsets in the shown text, which drops each line's CR.
    for (n, line) in text.split('\n').enumerate() {
        let len = line.strip_suffix('\r').unwrap_or(line).len();
        for (range, capture) in spans.get(n).into_iter().flatten() {
            let range = range.start.min(len)..range.end.min(len);
            if range.is_empty() { continue; }
            highlights.push((start + range.start..start + range.end, HighlightStyle { color: Some(color(palette.syntax_color(*capture))), ..Default::default() }));
        }
        start += len + 1;
    }
    let shown_at = |at: usize| at - text.get(..at).map_or(0, |t| t.matches('\r').count());
    if let Some(r) = running.map(|r| shown_at(r.start)..shown_at(r.end)) {
        // The running statement's background over its syntax colours.
        let mut marked: Vec<_> = Vec::new();
        for (range, style) in highlights.drain(..) {
            let overlap = range.start.max(r.start)..range.end.min(r.end);
            if overlap.is_empty() { marked.push((range, style)); continue; }
            if range.start < overlap.start { marked.push((range.start..overlap.start, style)); }
            marked.push((overlap.clone(), HighlightStyle { background_color: Some(color(palette.selected_bg)), ..style }));
            if overlap.end < range.end { marked.push((overlap.end..range.end, style)); }
        }
        let covered: Vec<_> = marked.iter().map(|(r, _)| r.clone()).collect();
        let mut at = r.start;
        for c in covered.iter().filter(|c| c.start < r.end && c.end > r.start) {
            if at < c.start { marked.push((at..c.start, HighlightStyle { background_color: Some(color(palette.selected_bg)), ..Default::default() })); }
            at = at.max(c.end);
        }
        if at < r.end { marked.push((at..r.end, HighlightStyle { background_color: Some(color(palette.selected_bg)), ..Default::default() })); }
        marked.sort_by_key(|(r, _)| r.start);
        highlights = marked;
    }
    (text.replace('\r', "").into(), highlights)
}

impl Render for SqlWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.sql.palette();
        let dim = color(palette.dim);
        let book = self.sql.book();
        let name = book.path().and_then(|p| p.file_name()).map_or("Untitled notebook".into(), |n| n.to_string_lossy().into_owned());
        let dirty = if book.dirty(self.session(cx)) { " •" } else { "" };
        let connection = match self.sql.connection() {
            Some((name, true)) => format!("connecting to {name}…"),
            Some((name, false)) => format!("{name} (read-only)"),
            None => "not connected".into(),
        };
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .bg(color(palette.header_bg))
            .border_b_1()
            .border_color(color(palette.border))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(div().font_weight(FontWeight::BOLD).child(format!("{name}{dirty}"))).child(div().text_color(dim).child(connection)))
            .child(self.button("Connect", Command::Connect, &palette, cx))
            .child(self.button("Run", Command::Run, &palette, cx))
            .child(self.button("RunAll", Command::RunAll, &palette, cx))
            .child(self.button("Stop", Command::Stop, &palette, cx))
            .child(self.button("Save", Command::Save, &palette, cx))
            .child(self.button("Commands", Command::ShowCommands, &palette, cx));
        // The focused cell's editor: as many lines as it has and one more, at least 3, at most most of the window.
        let viewport = window.viewport_size();
        let line = code_gui::pane_line_height();
        let lines = self.sql.editor_lines(self.session(cx)).map_or(1, |(n, _)| n);
        let most = ((f32::from(viewport.height) * 0.6 / line).floor() as usize).max(3);
        let editor_size = size(px((f32::from(viewport.width) - 32.0).max(0.0)), px((lines + 1).clamp(3, most) as f32 * line));
        let focused = self.sql.book().focused();
        let count = self.sql.book().cells().len();
        let mut cells = Vec::with_capacity(count);
        for i in 0..count {
            let Some(cell) = self.sql.book().cells().get(i) else { continue };
            let kind = if cell.kind == CellKind::Sql { "SQL" } else { "Markdown" };
            let mut head = format!("[{}] {kind}", i + 1);
            if let Some(total) = cell.total { head += &format!(" · {}", cell.ran_summary(total)); }
            let body = if i == focused {
                div().pl_4().debug_selector(|| "editor".into()).child(self.editor.update(cx, |editor, cx| editor.pane(editor_size, window, cx))).into_any_element()
            } else {
                self.text_cell(i, &palette, cx).into_any_element()
            };
            let results = self.results(i, i == focused, &palette, cx);
            cells.push(div()
                .flex()
                .flex_col()
                .py_1()
                .border_l_2()
                .border_color(color(if i == focused { palette.accent } else { palette.bg }))
                .child(div().px_1().text_color(if i == focused { color(palette.accent) } else { dim }).child(head))
                .child(body)
                .children(results));
        }
        let body = div()
            .id("notebook")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.notebook)
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .children(cells);
        let hint = if self.sql.filtering().is_some() { "Type to filter · Enter done" } else if self.sql.area() == Area::Results {
            "Arrows move · Enter view · s sort · / filter · f more · [ ] results · Esc editor"
        } else { "F5 or Ctrl+Enter Run · Shift+F5 Run All · Ctrl+F2 Stop · F6 Results · F10 Commands" };
        let status = div()
            .flex()
            .flex_row()
            .px_2()
            .h(px(self.line_h()))
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(color(palette.status_bg))
            .child(div().flex_1().overflow_hidden().child(SharedString::from(self.sql.status().unwrap_or_default())))
            .child(div().text_color(dim).child(hint));
        let root = div()
            .id("sql")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::capture_key))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(palette.bg))
            .text_color(color(palette.fg))
            .font(self.font.clone())
            .text_size(px(self.font_size))
            .child(header)
            .child(body)
            .child(status);
        let Some(dialog) = self.sql.dialog().cloned() else { return root };
        let panel = match &dialog {
            Dialog::Commands { selected } => {
                let session = self.session(cx);
                let rows = MENU.iter().map(|c| (c.label().to_owned(), self.sql.ready(c, session).err())).collect();
                div().id("commands").child(Self::title("Commands")).child(self.list("command", rows, *selected, &palette, cx))
            }
            Dialog::Connections { selected } => {
                let rows = self.sql.connections().iter().map(|c| (format!("{} — {}", c.name, c.path.display()), None)).collect();
                div().id("connections").child(Self::title("Connect")).child(self.list("connection", rows, *selected, &palette, cx))
            }
            Dialog::History { selected, filter } => {
                let mut rows: Vec<(String, Option<&'static str>)> = self.sql.history_rows().into_iter().map(|row| (row, None)).collect();
                if rows.is_empty() { rows.push(("No statements yet".into(), Some("Run a statement on this connection first"))); }
                div().id("history").child(Self::title("Query History")).child(div().px_3().child(format!("Filter: {filter}▏")))
                    .child(self.list("entry", rows, *selected, &palette, cx))
            }
            Dialog::Unsaved => div().id("unsaved").child(Self::title("Quit")).child(div().px_3().child("The notebook has unsaved changes."))
                .child(div().flex().flex_row().justify_end().gap_2().p_2()
                    .child(self.button("SaveAndQuit", Command::SaveAndQuit, &palette, cx))
                    .child(self.button("DiscardAndQuit", Command::DiscardAndQuit, &palette, cx))
                    .child(self.button("Cancel", Command::Dismiss, &palette, cx))),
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
        // Over the editor's popups, which paint after the window's other content.
        root.child(gpui::deferred(self.overlay(panel, &palette, cx)).with_priority(2))
    }
}
