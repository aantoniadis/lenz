//! Lenz SQL's GPUI window: translates keys and clicks into `sql-core` commands and draws its state. The `lenz-sql`
//! binary runs [`run`].
#![forbid(unsafe_code)]

use gpui::{
    App, Context, Div, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, ScrollHandle, SharedString,
    Stateful, TitlebarOptions, Window, WindowHandle, WindowOptions, div, point, prelude::*, px,
};
use lenz_content::{appearance::FontPreferences, theme::Palette};
use lenz_gpui::color;
use sql_core::{Command, Config, Dialog, Effect, MENU, Move, Sql};

#[cfg(test)]
mod tests;

/// Run Lenz SQL until its window closes.
pub fn run() {
    let (fonts, notices) = lenz_content::appearance::load();
    for notice in notices { eprintln!("lenz-sql: {notice}"); }
    gpui_platform::application().run(move |cx: &mut App| {
        if let Err(e) = open_window(cx, Config::from_env, fonts) {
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

/// Open Lenz SQL's window; `make` builds its settings for the desktop's appearance (dark or not).
pub fn open_window(cx: &mut App, make: impl FnOnce(bool) -> Config + 'static, fonts: FontPreferences) -> Result<WindowHandle<SqlWindow>, String> {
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
        let view = cx.new(|cx| SqlWindow {
            sql: Sql::new(make(dark)),
            focus: cx.focus_handle(),
            about: ScrollHandle::new(),
            menu: ScrollHandle::new(),
            font,
            font_size: fonts.font_size,
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    })
    .map_err(|e| e.to_string())
}

pub struct SqlWindow {
    pub(crate) sql: Sql,
    focus: FocusHandle,
    /// The About dialog's scroll, and the command menu's.
    pub(crate) about: ScrollHandle,
    menu: ScrollHandle,
    font: gpui::Font,
    font_size: f32,
}

impl SqlWindow {
    /// The core state this window presents.
    pub fn sql(&self) -> &Sql {
        &self.sql
    }

    fn line_h(&self) -> f32 {
        (self.font_size * 1.4).round()
    }

    /// Route a key to the open dialog first, else to the window's commands.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let ctrl = keystroke.modifiers.control || keystroke.modifiers.platform;
        let command = match (self.sql.dialog(), keystroke.key.as_str()) {
            (_, "q") if ctrl => Command::Quit,
            (Some(Dialog::Commands { .. }), key) => match key {
                "up" => Command::MenuMove(Move::Up),
                "down" => Command::MenuMove(Move::Down),
                "home" | "pageup" => Command::MenuMove(Move::First),
                "end" | "pagedown" => Command::MenuMove(Move::Last),
                "enter" => Command::MenuRun,
                "escape" | "f10" => Command::Dismiss,
                _ => return,
            },
            (Some(Dialog::About), key) => {
                let page = f32::from(self.about.bounds().size.height).max(self.line_h());
                let by = match key {
                    "up" => self.line_h(),
                    "down" => -self.line_h(),
                    "pageup" => page,
                    "pagedown" => -page,
                    "home" => f32::INFINITY,
                    "end" => f32::NEG_INFINITY,
                    "escape" | "enter" => {
                        cx.stop_propagation();
                        return self.command(Command::Dismiss, window, cx);
                    }
                    _ => return,
                };
                // Clamped here as well as at layout, so Up after End moves at once.
                let max = f32::from(self.about.max_offset().y).max(0.0);
                let top = (f32::from(self.about.offset().y) + by).clamp(-max, 0.0);
                self.about.set_offset(point(px(0.0), px(top)));
                cx.stop_propagation();
                return cx.notify();
            }
            (None, "f10") => Command::ShowCommands,
            (None, "r") if ctrl => Command::Reload,
            (None, _) => return,
        };
        cx.stop_propagation();
        self.command(command, window, cx);
    }

    /// Run a command; a refused one leaves its reason as the core's notice.
    fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match self.sql.run(command).unwrap_or(Effect::None) {
            Effect::None => {}
            Effect::Quit => return window.remove_window(),
        }
        match self.sql.dialog() {
            Some(Dialog::About) => {}
            Some(Dialog::Commands { selected }) => self.menu.scroll_to_item(selected),
            None => self.about.set_offset(point(px(0.0), px(0.0))),
        }
        cx.notify();
    }

    /// A button for `command`, with its core label; `id` names it for tests.
    fn button(&self, id: &'static str, command: Command, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .px_2()
            .rounded_sm()
            .cursor_pointer()
            .bg(color(palette.status_bg))
            .child(command.label())
            .on_click(cx.listener(move |this, _, window, cx| this.command(command, window, cx)))
    }

    /// A dialog's box over a dimmed window; a click beside it closes it.
    fn overlay(&self, panel: Stateful<Div>, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let panel = lenz_gpui::popup::dialog(panel, palette)
            .w_full()
            .max_w(px(440.0))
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

    fn title(text: &'static str) -> Div {
        div().px_3().py_1().font_weight(FontWeight::BOLD).child(text)
    }
}

impl Render for SqlWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.sql.palette();
        let dim = color(palette.dim);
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
            .child(div().flex_1().overflow_hidden().font_weight(FontWeight::BOLD).child(sql_core::APP_NAME))
            .child(self.button("Commands", Command::ShowCommands, &palette, cx))
            .child(self.button("Reload", Command::Reload, &palette, cx));
        let body = div()
            .id("connections")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::BOLD).child("Connections"))
            .child("No connections yet.")
            .child(div().text_color(dim).child(self.sql.connections_hint()))
            .child(div().pt_2().text_color(dim).child("F10 Commands · Ctrl+R Reload · Ctrl+Q Quit"));
        let status = div()
            .px_2()
            .h(px(self.line_h()))
            .overflow_hidden()
            .bg(color(palette.status_bg))
            .child(SharedString::from(self.sql.notice().unwrap_or_default().to_owned()));
        let root = div()
            .id("sql")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.focus.focus(window, cx)))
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
        match self.sql.dialog() {
            None => root,
            Some(Dialog::Commands { selected }) => {
                let rows = MENU.iter().enumerate().map(|(i, &command)| {
                    let reason = self.sql.ready(command).err();
                    div()
                        .id(("command", i))
                        .debug_selector(move || format!("command-{i}"))
                        .mx_1()
                        .px_2()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(i == selected, |row| row.bg(color(lenz_gpui::popup::selected(&palette))))
                        .when(reason.is_some(), |row| row.text_color(dim))
                        .child(command.label())
                        .when_some(reason, |row, why| row.child(div().text_size(px(self.font_size * 0.9)).child(why)))
                        .on_click(cx.listener(move |this, _, window, cx| this.command(Command::MenuPick(i), window, cx)))
                });
                let list = div().id("menu").flex_1().min_h(px(0.0)).overflow_y_scroll().track_scroll(&self.menu).pb_1().children(rows);
                let panel = div().id("commands").child(Self::title("Commands")).child(list);
                root.child(self.overlay(panel, &palette, cx))
            }
            Some(Dialog::About) => {
                let lines = std::iter::once(lenz_content::about::version_line("lenz-sql"))
                    .chain(lenz_content::about::ROWS.iter().map(|(label, value)| format!("{label}: {value}")));
                let text = div()
                    .id("about")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.about)
                    .px_3()
                    .children(lines.map(|line| div().child(line)));
                let close = div().flex().justify_end().p_2().child(self.button("Close", Command::Dismiss, &palette, cx));
                let panel = div().id("about-box").child(Self::title(Command::About.label())).child(text).child(close);
                root.child(self.overlay(panel, &palette, cx))
            }
        }
    }
}
