//! Lenz SQL's frame, drawn with the kit the three windows share: a top bar with the active connection and its access,
//! Run beside the console's tabs, the status bar at the window's bottom, and the start screen while there is no
//! connection.
use super::*;
use lenz_gpui::ui::{self, Chrome, Look};

/// A pointer's grip over the one-pixel edge of a panel.
pub(crate) const GRIP: f32 = 12.0;

/// Sizes at a 13 px interface font, scaled to the user's.
impl SqlWindow {
    pub(crate) fn k(&self, at_13: f32) -> f32 { at_13 * self.ui_size / 13.0 }
    /// Text under or beside the interface's: hints, keys, column types.
    pub(crate) fn small(&self) -> gpui::Pixels { px(self.k(12.0)) }
    pub(crate) fn chrome(&self, palette: &Palette) -> Chrome { Chrome::new(palette) }
    pub(crate) fn top_h(&self) -> f32 { self.k(ui::TOP_BAR_H) }
    pub(crate) fn head_h(&self) -> f32 { self.k(ui::PANEL_HEADER_H) }
    pub(crate) fn status_h(&self) -> f32 { self.k(ui::STATUS_BAR_H) }

    /// A command's button in the frame: its icon and, where there is room, `label`. Its name and key, or why it cannot
    /// run now, show under the pointer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tool(&self, id: &'static str, icon: char, label: &'static str, command: Command, look: Look, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let ready = self.sql.ready(&command, self.session(cx));
        let tip = match (&ready, command.key(false)) {
            (Err(why), _) => format!("{} — {why}", command.label()),
            (Ok(()), Some(key)) => format!("{}  {key}", command.label()),
            (Ok(()), None) => command.label().to_owned(),
        };
        ui::button(&self.ui, &self.chrome(palette), palette, self.k(1.0), id, Some(icon), label.into(), Look { disabled: ready.is_err() && !look.on, ..look })
            .tooltip(tip_view(tip, palette))
            .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
    }

    /// A button for one of Lenz Code's commands.
    fn code_tool(&self, id: &'static str, icon: char, command: CommandId, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let session = self.session(cx);
        let (disabled, tip) = (session.disabled(command).is_some(), session.find_tooltip(command));
        ui::button(&self.ui, &self.chrome(palette), palette, self.k(1.0), id, Some(icon), "".into(), Look { disabled, ..Look::default() })
            .tooltip(tip_view(tip, palette))
            .on_click(cx.listener(move |this, _, window, cx| this.code(command, window, cx)))
    }

    /// The menu of Lenz Code's view, under its button.
    fn menu_button(&self, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        ui::button(&self.ui, &self.chrome(palette), palette, self.k(1.0), "app-menu", Some(glyphs::MENU), "".into(), Look::default())
            .tooltip(tip_view("Menu  F10".into(), palette))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.sql.dialog().is_some() || this.sql.diagram().is_some() { return; }
                this.editor.read(cx).focus_handle().focus(window, cx);
                this.editor.update(cx, |v, cx| v.host_menu(cx));
                cx.notify();
            }))
    }

    /// Runs one of Lenz Code's commands with the keys in its view, unless a dialog of Lenz SQL's is open or its
    /// schema diagram covers that view, but for Search Everywhere, which the diagram gives way to.
    pub(crate) fn code(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        if self.sql.dialog().is_some() || self.sql.diagram().is_some() && command != CommandId::SearchEverywhere { return; }
        self.editor.read(cx).focus_handle().focus(window, cx);
        self.editor.update(cx, |v, cx| v.run(command, window, cx));
        cx.notify();
    }

    /// The top bar: the menu, Back and Forward, the active file's connection with its access, the commands' field.
    pub(crate) fn top_bar(&self, width: f32, palette: &Palette, cx: &mut Context<Self>) -> Div {
        let (chrome, k) = (self.chrome(palette), self.k(1.0));
        let place = self.sql.place(self.session(cx));
        let named = width >= 420.0 * k;
        let wide = width >= 700.0 * k;
        let roomy = width >= 960.0 * k;
        let title = self.sql.place_title(self.session(cx));
        let access = place.as_ref().and_then(|p| Some((p.writes?, p.production))).filter(|_| wide).map(|(writes, production)| {
            let (icon, label, command) = if writes { (glyphs::UNLOCK, "Writes allowed", Command::ReadOnly) } else { (glyphs::LOCK, "Read-only", Command::AllowWrites) };
            // Writes on a Production connection are the one state that must not be missed.
            let danger = writes && production;
            self.tool("access", icon, label, command, Look { on: true, small: true, ..Look::default() }, palette, cx).text_size(self.small())
                .when(danger, |b| b.text_color(color(palette.error)))
        });
        let left = div().flex().flex_1().min_w(px(0.0)).items_center().gap(px(2.0 * k)).overflow_hidden()
            .child(self.menu_button(palette, cx))
            .child(self.code_tool("nav-back", glyphs::ARROW_LEFT, CommandId::Back, palette, cx))
            .child(self.code_tool("nav-forward", glyphs::ARROW_RIGHT, CommandId::Forward, palette, cx))
            .when(named, |d| d.child(div().id("place").debug_selector(|| "place".into()).ml(px(8.0 * k)).mr(px(6.0 * k)).flex().items_center().gap(px(8.0 * k)).min_w(px(0.0)).whitespace_nowrap()
                // The connection's colour, when it has one.
                .children(self.sql.active_color(self.session(cx)).map(|c| div().debug_selector(|| "connection-color".into()).flex_none().size(px(8.0 * k)).rounded_full().bg(color(c.rgb()))))
                .child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().font_weight(FontWeight::SEMIBOLD).text_color(color(chrome.ink.strong)).child(title))
                .children(place.as_ref().filter(|_| roomy).map(|p| div().flex_none().text_color(color(chrome.ink.secondary)).child(p.kind)))
                .children(place.as_ref().filter(|_| wide).and_then(|p| p.waits).map(|waits| div().flex_none().text_color(color(chrome.ink.secondary)).child(waits)))
                .children(place.as_ref().filter(|p| p.production).map(|_| div().flex_none().text_color(color(palette.error)).child("Production")))
                .children(access)));
        // The commands: their field in the middle, or its icon in a narrow window.
        let key = Command::ShowCommands.key(false).unwrap_or_default();
        let field = if wide {
            ui::command_field(&self.ui, &chrome, palette, k, (width * 0.3).clamp(240.0 * k, 340.0 * k), "Search or run a command", key)
                .tooltip(tip_view(format!("{}  {key}", Command::ShowCommands.label()), palette))
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::ShowCommands, window, cx))).into_any_element()
        } else {
            self.tool("command-field", glyphs::SEARCH, "", Command::ShowCommands, Look::default(), palette, cx).into_any_element()
        };
        let right = div().flex().when(wide, |d| d.flex_1()).justify_end().items_center().gap(px(2.0 * k))
            .when(place.is_some() && wide, |d| d.child(self.tool("Diagram", glyphs::GRAPH, if roomy { "Diagram" } else { "" }, Command::SchemaDiagram, Look { on: self.sql.diagram().is_some(), ..Look::default() }, palette, cx)));
        div().h(px(self.top_h())).flex_none().flex().items_center().gap(px(10.0 * k)).px(px(8.0 * k)).overflow_hidden()
            .bg(color(chrome.bar)).border_b_1().border_color(color(chrome.line)).text_color(color(chrome.ink.normal))
            .child(left).child(field).child(right)
    }

    /// Stop, Run File and Run over the end of the console's tabs, and the room they take: words where `width` has room.
    pub(crate) fn run_buttons(&self, width: f32, palette: &Palette, cx: &mut Context<Self>) -> Option<(Div, f32)> {
        self.session(cx).state().active()?;
        // A dashboard runs from its own heading.
        if self.sql.board(self.session(cx)).is_some() { return None; }
        let k = self.k(1.0);
        let words = width >= 560.0 * k;
        let label = |s: &'static str| if words { s } else { "" };
        let small = Look { small: true, ..Look::default() };
        let items = [("Stop", glyphs::STOP, label("Stop"), Command::Stop, small), ("RunFile", glyphs::RUN_ALL, label("Run File"), Command::RunFile, small),
            ("Run", glyphs::PLAY, label("Run"), Command::Run, Look { primary: true, ..small })];
        let button = |label: &str| (16.0 + if label.is_empty() { 2.0 * ui::ICON_PAD } else { 2.0 * ui::BUTTON_PAD + ui::ICON_GAP }) * k + self.ui.width(label, self.ui_size, false);
        let room = (items.iter().map(|i| button(i.2)).sum::<f32>() + (2.0 * 4.0 + 2.0 * 8.0) * k).min(width);
        let buttons = items.map(|(id, icon, label, command, look)| self.tool(id, icon, label, command, look, palette, cx));
        // Over Lenz Code's view: a click here must not reach it, or it would close a question of Lenz Code's first.
        Some((div().absolute().occlude().top_0().right_0().w(px(room)).h(px(self.head_h() - 1.0)).flex().items_center().justify_end().gap(px(4.0 * k)).px(px(8.0 * k)).overflow_hidden()
            .bg(color(palette.header_bg)).children(buttons), room))
    }

    /// A list's filter: what is typed in it narrows the rows under it.
    pub(crate) fn find_box(&self, field: TextField, text: String, selector: &'static str, palette: &Palette, cx: &mut Context<Self>) -> Div {
        let k = self.k(1.0);
        div().flex().flex_none().items_center().gap(px(7.0 * k)).h(px(30.0 * k)).mx_3().mb_1().px(px(9.0 * k)).border_1().border_color(color(palette.accent)).rounded(px(6.0)).bg(color(palette.bg))
            .child(ui::glyph(&self.ui, k, glyphs::SEARCH, 14.0).text_color(color(palette.ink(palette.bg).secondary)))
            .child(self.text_box(field, text, selector.into(), palette, cx))
    }

    /// The status bar: the Database panel's switch, what is being said, a run's progress, and the caret's place.
    pub(crate) fn status_bar(&self, palette: &Palette, cx: &mut Context<Self>) -> Div {
        let (chrome, k) = (self.chrome(palette), self.k(1.0));
        let (message, position, room) = self.editor.read(cx).host_status();
        // The caret's place in a text that a page covers says nothing.
        let position = if self.sql.page_in_front(self.session(cx)) { String::new() } else { position };
        let running = self.sql.running_status();
        let item = |id: &'static str, text: String, command: CommandId, cx: &mut Context<Self>| div().id(id).debug_selector(move || id.into()).px(px(7.0 * k)).h_full().flex().items_center()
            .min_w(px(0.0)).overflow_hidden().whitespace_nowrap().cursor_pointer().hover(|d| d.text_color(color(chrome.ink.strong))).child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().child(text))
            .on_click(cx.listener(move |this, _, window, cx| this.code(command, window, cx)));
        let shown = self.sql.panel().shown;
        div().h(px(self.status_h())).flex_none().flex().items_center().px(px(6.0 * k)).overflow_hidden().text_size(self.small())
            .bg(color(chrome.bar)).border_t_1().border_color(color(chrome.line)).text_color(color(chrome.ink.secondary))
            .child(self.tool("panel-switch", glyphs::DATABASE, "Database", Command::TogglePanel, Look { on: shown, small: true, ..Look::default() }, palette, cx))
            .child(div().flex().flex_1().min_w(px(0.0)).h_full()
                .when(!message.is_empty(), |d| d.child(item("status-message", message, CommandId::StatusDetails, cx).text_color(color(chrome.ink.normal)))))
            .children(self.sql.agent_about().map(|text| div().id("status-about").debug_selector(|| "status-about".into()).px(px(7.0 * k)).h_full().flex().items_center().min_w(px(0.0)).max_w(gpui::relative(0.4))
                .overflow_hidden().whitespace_nowrap().cursor_pointer().text_color(color(chrome.ink.normal)).hover(|d| d.text_color(color(chrome.ink.strong)))
                .child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().child(text))
                .tooltip(tip_view(Command::DropAbout.label().into(), palette))
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::DropAbout, window, cx)))))
            .children(self.sql.agent_connections(self.session(cx)).map(|text| div().id("status-agent").debug_selector(|| "status-agent".into()).flex_none().px(px(7.0 * k)).h_full().flex().items_center()
                .whitespace_nowrap().cursor_pointer().hover(|d| d.text_color(color(chrome.ink.strong))).child(text)
                .tooltip(tip_view(Command::AgentConnections.label().into(), palette))
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::AgentConnections, window, cx)))))
            .children(self.sql.answer_waiting().map(|text| div().id("status-answer").debug_selector(|| "status-answer".into()).px(px(7.0 * k)).h_full().flex().items_center().min_w(px(0.0)).max_w(gpui::relative(0.4))
                .overflow_hidden().whitespace_nowrap().cursor_pointer().text_color(color(palette.accent)).hover(|d| d.text_color(color(chrome.ink.strong)))
                .child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().child(text))
                .tooltip(tip_view(Command::ShowAnswer.label().into(), palette))
                .on_click(cx.listener(|this, _, window, cx| this.command(Command::ShowAnswer, window, cx)))))
            .children(running.map(|text| div().debug_selector(|| "status-run".into()).flex_none().px(px(7.0 * k)).whitespace_nowrap().text_color(color(chrome.ink.normal)).child(text)))
            .when(!position.is_empty(), |d| d.child(item("status-position", position, CommandId::GoToLine, cx).flex_none().min_w(px(room + 14.0 * k))))
    }

    /// The start screen, while there is no connection and no file: what to connect, or a file to open. `live`: it takes
    /// clicks, no popup of Lenz Code's being open over it.
    pub(crate) fn start(&self, live: bool, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (k, ink) = (self.k(1.0), palette.ink(palette.bg));
        let kinds = Kind::ALL.into_iter().map(|kind| {
            let id = kind.key();
            let icon = if kind.file() { glyphs::DATABASE } else { glyphs::SERVER };
            div().id(id).debug_selector(move || format!("start-{id}")).h(px(40.0 * k)).px(px(10.0 * k)).flex().items_center().gap(px(10.0 * k)).rounded(px(5.0)).cursor_pointer()
                .hover(|d| d.bg(color(palette.selected_bg)))
                .child(ui::glyph(&self.ui, k, icon, 16.0).text_color(color(palette.accent)))
                .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(color(ink.strong)).child(kind.label()))
                .child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(color(ink.secondary)).child(kind.description()))
                .child(ui::glyph(&self.ui, k, glyphs::CHEVRON_RIGHT, 14.0).text_color(color(ink.secondary)))
                .when(live, |d| d.on_click(cx.listener(move |this, _, window, cx| { this.command(Command::AddConnection, window, cx); this.command(Command::FormKind(kind), window, cx); })))
        }).collect::<Vec<_>>();
        let open = raised(div().id("start-open").debug_selector(|| "start-open".into()).px(px(10.0 * k)), palette, true).flex().flex_none().gap(px(6.0 * k))
            .child("Open a .sql file").child(div().text_size(self.small()).text_color(color(ink.secondary)).child("Ctrl+O"))
            .when(live, |d| d.on_click(cx.listener(|this, _, window, cx| this.code(CommandId::Open, window, cx))));
        div().id("start").absolute().inset_0().when(live, |d| d.occlude()).debug_selector(|| "start".into()).overflow_y_scroll().bg(color(palette.bg)).flex().justify_center().px(px(16.0 * k))
            .child(div().w_full().max_w(px(480.0 * k)).pt(px((self.window_h * 0.16).min(130.0 * k))).pb(px(16.0 * k)).flex().flex_col().flex_none()
                .child(div().px(px(10.0 * k)).text_size(px(self.k(22.0))).line_height(px(self.k(30.0))).font_weight(FontWeight::SEMIBOLD).text_color(color(ink.strong)).child(sql_core::START.0))
                .child(div().px(px(10.0 * k)).pt(px(4.0 * k)).pb(px(18.0 * k)).text_color(color(ink.secondary)).child(sql_core::START.1))
                .children(kinds)
                .child(div().pt(px(20.0 * k)).px(px(10.0 * k)).flex().child(open)))
    }
}
