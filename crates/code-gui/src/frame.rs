//! The frame around the files, laid out once for painting, clicks and hover alike: the top bar, the pane buttons at the
//! right of the tabs, and the status bar with the panels' switches left and the file's state right. Labels are set in
//! the interface font ([`lenz_gpui::ui::Ui`]); the files keep their cells.
use super::*;
use code_core::session::Running;
use code_core::{chrome::{language_name, position_label}, search::ResultsKind};
use lenz_gpui::{icons as glyphs, ui::{self, Chrome}};

/// The interface's text size, and a length given at a 13 px one.
pub(super) fn ui_size() -> f32 { fonts().ui_size() }
pub(super) fn ui_scale(at_13: f32) -> f32 { at_13 * ui_size() / 13.0 }
pub(super) fn toolbar_h() -> f32 { ui_scale(ui::TOP_BAR_H) }
/// The tabs and every panel's heading.
pub(super) fn tabs_h() -> f32 { ui_scale(ui::PANEL_HEADER_H) }
/// Where the files and the explorer's rows start.
#[cfg(test)]
pub(super) fn body_top() -> f32 { toolbar_h() + tabs_h() }
/// A row of the explorer.
pub(super) fn tree_h() -> f32 { ui_scale(ui::LIST_ROW_H) }
/// The explorer's unit of width: a level of depth is two, a chevron one and a half.
pub(super) fn tree_unit() -> f32 { ui_scale(9.0) }
/// The breadcrumbs' row.
pub(super) fn crumb_h() -> f32 { ui_scale(26.0) }
/// The status bar along the window's bottom: one row, never taller.
pub(super) fn status_h() -> f32 { ui_scale(ui::STATUS_BAR_H) }
/// An icon button's width.
pub(super) fn icon_button() -> f32 { ui_scale(ui::BUTTON_H) }
/// The tool window stripe: wide enough for a button and its air.
pub(super) fn stripe_w() -> f32 { ui_scale(ui::BUTTON_H + 14.0) }
/// Below this window width the stripe gives way.
pub(super) const STRIPE_MIN_WINDOW: f32 = 480.0;

/// A button of the stripe at the window's left edge, as RubyMine's tool window buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StripeItem {
    Explorer,
    Tool(code_core::session::ToolWindow),
}

/// The stripe, drawn left of the view: its width, its top and bottom, its buttons (with whether their window shows),
/// the state of a debugged program, and the bars' look.
pub(super) struct StripePaint {
    pub width: f32,
    pub span: (f32, f32),
    pub buttons: Vec<(Bounds<Pixels>, StripeItem, bool)>,
    pub live: Option<u32>,
    pub bars: Bars,
}

impl StripePaint {
    /// Drawn at `x0, y0` (the view's origin): the strip in the bar's colour with a line at its right, each button's
    /// icon, the shown ones on the bars' pressed fill, the pointer's on a hover fill. A program being debugged has a
    /// dot on Debug, so a paused one is seen while its window is hidden.
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, x0: f32, y0: f32) {
        use code_core::session::ToolWindow as T;
        let c = &self.bars.chrome;
        let left = self.buttons.first().map_or(x0 - self.width, |(b, ..)| x0 + f32::from(b.left()) - (self.width - f32::from(b.size.width)) / 2.0);
        let (top, h) = (y0 + self.span.0, self.span.1 - self.span.0);
        lenz_gpui::fill(window, left, top, self.width, h, c.bar);
        lenz_gpui::fill(window, left + self.width - 1.0, top, 1.0, h, c.line);
        let mouse = window.mouse_position();
        for (b, item, shown) in &self.buttons {
            let (x, y, s) = (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width));
            let at = Bounds { origin: gpui::point(px(x), px(y)), size: b.size };
            if *shown { ui::round(window, x, y, s, s, 5.0, c.on) } else if at.contains(&mouse) { ui::round(window, x, y, s, s, 5.0, c.hover) }
            let glyph = match item {
                StripeItem::Explorer => glyphs::FILES,
                StripeItem::Tool(T::Terminal) => glyphs::TERMINAL,
                StripeItem::Tool(T::Run) => glyphs::PLAY,
                StripeItem::Tool(T::Debug) => glyphs::BUG,
                StripeItem::Tool(T::Agents) => glyphs::SPARKLE,
            };
            let icon = ui_scale(16.0);
            self.bars.ui.icon(window, cx, x + (s - icon) / 2.0, y, s, glyph, icon, if *shown { c.ink.strong } else { c.ink.secondary });
            if let Some(color) = self.live.filter(|_| *item == StripeItem::Tool(T::Debug)) {
                let (d, ring) = (ui_scale(7.0), ui_scale(1.5));
                let (dx, dy) = (x + s - d - ui_scale(3.0), y + ui_scale(3.0));
                ui::round(window, dx - ring, dy - ring, d + 2.0 * ring, d + 2.0 * ring, d, if *shown { c.on } else { c.bar });
                ui::round(window, dx, dy, d, d, d / 2.0, color);
            }
        }
    }
}
fn small() -> f32 { ui_scale(12.0) }

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

/// A bar's button: its x range, command, whether it can run, and its label (empty: an icon alone).
pub type Button = (f32, f32, CommandId, bool, String);

/// The top bar left to right: the menu, back and forward, the open folder and its branch; the search field in the
/// middle; the application's buttons at the right end.
#[derive(Clone, Debug, Default)]
pub(super) struct TopBar {
    pub title: Option<(f32, String)>,
    pub buttons: Vec<Button>,
    /// What the run widget's program is doing: the mark before its name.
    pub running: Option<Running>,
    /// The search field, and whether its room is only an icon's.
    pub field: Option<(Bounds<Pixels>, bool)>,
}

/// What a status bar item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot { Explorer, Terminal, Results, Problems, Message, Restricted, Claude, Sql, Server, Position, Language, Encoding }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone { Quiet, Normal, Off, Attention }

#[derive(Clone, Debug)]
pub(super) struct StatusItem {
    pub slot: Slot,
    pub bounds: Bounds<Pixels>,
    pub icon: Option<char>,
    pub label: String,
    /// A panel's switch while the panel shows.
    pub on: bool,
    pub tone: Tone,
    pub action: Option<CommandId>,
    /// From this narrowness on it leaves the bar ([`FITS`] never), and from `bare` on it is its icon alone.
    drop: u8,
    bare: u8,
}

/// The Debug window's picker as its two parts: the program's name, and what follows its chevron.
fn picker_words(text: &str) -> (&str, &str) { text.split_once(" ▾").map_or((text, ""), |(name, more)| (name, more.trim_start_matches(' '))) }

/// The room of the run widget's state mark, before the name.
fn run_mark_w(running: Option<Running>) -> f32 { if running.is_some() { 14.0 } else { 0.0 } }

/// How far the status bar gives way: each step drops or shortens one more kind of item.
const FITS: u8 = 8;

/// A command's icon where a bar shows it as one.
fn button_icon(id: CommandId) -> Option<char> {
    Some(match id {
        CommandId::Back => glyphs::ARROW_LEFT,
        CommandId::Forward => glyphs::ARROW_RIGHT,
        CommandId::GitBranches => glyphs::GIT_BRANCH,
        CommandId::LocateFile => glyphs::TARGET,
        CommandId::SplitRight => glyphs::SPLIT_HORIZONTAL,
        CommandId::RunSelectedConfiguration => glyphs::PLAY,
        CommandId::DebugSelectedConfiguration => glyphs::BUG,
        CommandId::StopLaunch => glyphs::STOP,
        CommandId::Relaunch => glyphs::DEBUG_RESTART,
        #[cfg(feature = "ai")]
        CommandId::ShowAgentPanel => glyphs::SPARKLE,
        _ => return None,
    })
}

impl ReaderView {
    /// The top bar's height: none where a host draws it.
    pub(super) fn bar_h(&self) -> f32 { if self.host_tabs.is_some() { 0.0 } else { toolbar_h() } }
    /// Where the text and the explorer's rows start.
    pub(super) fn body_y(&self) -> f32 { self.bar_h() + tabs_h() }

    /// How far the top and status bars reach left of the view: over the stripe, which stands between them. An agents'
    /// panel at the left stands between the stripe and the view, so there the stripe has the window's whole height.
    pub(super) fn corner(&self) -> f32 {
        if matches!(self.dock, Some((code_core::terminal::Side::Left, _))) { 0.0 } else { self.stripe }
    }

    /// The menu: above the stripe's buttons, in line with them.
    pub(super) fn app_menu_button(&self) -> Bounds<Pixels> {
        let left = if self.corner() > 0.0 { (self.corner() - icon_button()) / 2.0 - self.corner() } else { ui_scale(8.0).min(self.width / 2.0) };
        rect(left, (self.bar_h() - ui_scale(ui::BUTTON_H)) / 2.0, icon_button().min(self.width - left), ui_scale(ui::BUTTON_H))
    }

    pub(super) fn top_bar(&self) -> TopBar {
        if self.bar_h() == 0.0 { return TopBar::default(); }
        let k = ui_scale(1.0);
        let (gap, edge) = (2.0 * k, 8.0 * k);
        let mut x = if self.corner() > 0.0 { 6.0 * k } else { f32::from(self.app_menu_button().right()) + gap };
        let mut bar = TopBar::default();
        let fits = |id: CommandId| (id, self.session.disabled(id).is_none());
        // The explorer's switch is in the status bar with the other panels'.
        let commands: Vec<CommandId> = self.session.toolbar().into_iter().map(|(id, _)| id).filter(|id| *id != CommandId::ToggleExplorer).collect();
        for id in commands.iter().copied().filter(|id| *id != CommandId::GitBranches) {
            let ((id, enabled), end) = (fits(id), x + icon_button());
            if end > self.width - edge { break; }
            bar.buttons.push((x, end, id, enabled, String::new()));
            x = end + gap;
        }
        if self.width >= 560.0 * k && !self.session.state().plain() && self.session.state().project().is_some() {
            let title = self.ui.fit(&self.session.project_title(), ui_size(), true, 200.0 * k).into_owned();
            x += 8.0 * k;
            let w = self.ui.width(&title, ui_size(), true);
            bar.title = Some((x, title));
            x += w + 8.0 * k;
        }
        if commands.contains(&CommandId::GitBranches) && let Some(branch) = self.session.branch_label() {
            // The search button keeps its place right of it.
            let around = (2.0 * (ui::BUTTON_PAD + ui::ICON_GAP) + 16.0 + 14.0) * k;
            let room = (self.width - x - edge - icon_button() - 8.0 * k - around).min(220.0 * k);
            let label = self.ui.fit(branch.trim_start_matches("⎇ "), ui_size(), false, room).into_owned();
            if !label.is_empty() {
                let end = x + around + self.ui.width(&label, ui_size(), false);
                let (id, enabled) = fits(CommandId::GitBranches);
                bar.buttons.push((x, end, id, enabled, label));
                x = end + gap;
            }
        }
        let mut right = self.width - edge;
        #[cfg(feature = "ai")]
        if self.width >= 420.0 * k && !self.session.state().hidden(CommandId::ShowAgentPanel) && self.session.claude_status().is_some() {
            let (id, enabled) = fits(CommandId::ShowAgentPanel);
            bar.buttons.push((right - icon_button(), right, id, enabled, String::new()));
            right -= icon_button() + gap;
        }
        // The run widget, as RubyMine's: the configuration Run and Debug start (a list to choose another), Run and
        // Debug, or Rerun and Stop while its program runs; it gives way first in a narrow window.
        if self.width >= 720.0 * k && self.session.state().project().is_some() && !self.session.state().hidden(CommandId::RunSelectedConfiguration) {
            let widget = self.session.run_widget();
            for id in widget.buttons.into_iter().rev() {
                bar.buttons.push((right - icon_button(), right, id, self.session.disabled_on(id, &On::Chosen).is_none(), String::new()));
                right -= icon_button() + gap;
            }
            let name = widget.name.as_deref().unwrap_or("Add Configuration…");
            bar.running = widget.running;
            let around = (2.0 * ui::BUTTON_PAD + ui::ICON_GAP + 14.0 + run_mark_w(widget.running)) * k;
            let room = (right - x - 380.0 * k - around).min(220.0 * k);
            let label = self.ui.fit(name, ui_size(), false, room).into_owned();
            if room > 40.0 * k && !label.is_empty() {
                let w = around + self.ui.width(&label, ui_size(), false);
                let (id, enabled) = fits(CommandId::ChooseRunConfiguration);
                bar.buttons.push((right - w, right, id, enabled, label));
                right -= w + 6.0 * k;
            }
        }
        // In the middle of the window, or of the room left where the sides reach past it.
        let (from, to) = (x + 10.0 * k, right - 10.0 * k);
        let (h, middle) = (ui_scale(ui::BUTTON_H), self.width / 2.0);
        let y = (self.bar_h() - h) / 2.0;
        let centred = (2.0 * (middle - from).min(to - middle)).min(340.0 * k);
        bar.field = if centred >= 240.0 * k { Some((rect(middle - centred / 2.0, y, centred, h), false)) }
            else if to - from >= 170.0 * k { let w = (to - from).min(340.0 * k); Some((rect((middle - w / 2.0).clamp(from, to - w), y, w, h), false)) }
            else if right - x >= icon_button() { Some((rect(right - icon_button(), y, icon_button(), h), true)) }
            else { None };
        bar
    }

    /// The top bar's buttons; what does not fit remains in the search field and the menu.
    pub fn nav_buttons(&self) -> Vec<Button> { self.top_bar().buttons }

    /// The search field, or its icon in a narrow window: one click from every command.
    pub(super) fn commands_button(&self) -> Option<Bounds<Pixels>> { self.top_bar().field.map(|f| f.0) }

    /// The explorer's heading buttons, in window coordinates (as [`Self::nav_buttons`]): select the opened file.
    pub fn explorer_buttons(&self) -> Vec<Button> {
        if self.sidebar_w <= 0.0 { return Vec::new(); }
        let (id, right) = (CommandId::LocateFile, self.sidebar_w - ui_scale(8.0));
        vec![((right - icon_button()).max(0.0), right, id, self.session.disabled(id).is_none(), String::new())]
    }

    /// Split Right and the shown tab's menu, at the right end of the top row of tabs: their left edges, where they fit.
    pub(super) fn tab_buttons(&self) -> Option<(u8, [f32; 2])> {
        let g = self.panes.iter().filter(|g| g.bar.2 == self.bar_h()).max_by(|a, b| a.bar.1.total_cmp(&b.bar.1))?;
        let state = self.session.state();
        if state.active().is_none() || state.hidden(CommandId::SplitRight) || g.bar.1 - self.host_tabs.unwrap_or(0.0) - g.bar.0 < ui_scale(260.0) { return None; }
        let more = g.bar.1 - self.host_tabs.unwrap_or(0.0) - ui_scale(6.0) - icon_button();
        Some((g.pane, [more - icon_button() - ui_scale(2.0), more]))
    }

    /// Where a pane's tabs end: at its buttons, or its bar's end.
    pub(super) fn tabs_end(&self, g: &PaneGeom) -> f32 {
        let host = if g.bar.2 == self.bar_h() && g.bar.1 >= self.width { self.host_tabs.unwrap_or(0.0) } else { 0.0 };
        self.tab_buttons().filter(|b| b.0 == g.pane).map_or((g.bar.1 - host).max(g.bar.0), |(_, [split, _])| split - ui_scale(4.0))
    }

    /// The button of the tabs' row at a point: `Ok` a command, `Err` the shown tab's menu under its button.
    pub(super) fn tab_button_at(&self, x: f32, y: f32) -> Option<Result<CommandId, f32>> {
        let (_, [split, more]) = self.tab_buttons().filter(|_| (self.bar_h()..self.body_y()).contains(&y))?;
        if (split..split + icon_button()).contains(&x) { Some(Ok(CommandId::SplitRight)) }
        else if (more..more + icon_button()).contains(&x) { Some(Err(more)) }
        else { None }
    }

    /// The status bar's items as drawn: the panels' switches left, what is being said next to them, state at the right.
    pub(super) fn status_items(&self) -> Vec<StatusItem> {
        if self.status_h() == 0.0 { return Vec::new(); }
        let state = self.session.state();
        let plain = state.plain();
        let item = |slot, icon, label: String, tone, action, drop| StatusItem { slot, bounds: Bounds::default(), icon, label, on: false, tone, action, drop, bare: FITS };
        let switch = |slot, icon, label: &str, on, action: CommandId| {
            let tone = if on || self.session.disabled(action).is_none() { Tone::Normal } else { Tone::Off };
            StatusItem { on, bare: 3, ..item(slot, Some(icon), label.to_owned(), tone, Some(action), 5) }
        };
        let mut left = Vec::new();
        if !plain {
            // The stripe has these two while it shows.
            if self.stripe <= 0.0 {
                left.push(switch(Slot::Explorer, glyphs::FILES, "Explorer", state.shows_explorer() && self.tree_shown, CommandId::ToggleExplorer));
                left.push(switch(Slot::Terminal, glyphs::TERMINAL, "Terminal", state.terminal().view(code_core::terminal::Panel::Shells).shown(), CommandId::ShowTerminal));
            }
            let problems = state.results().is_some_and(|r| r.results_kind() == ResultsKind::Problems);
            let hidden = self.session.hidden_results_label();
            left.push(StatusItem { drop: if hidden.is_some() { 6 } else { 5 }, ..switch(Slot::Results, glyphs::SEARCH, hidden.as_deref().unwrap_or("Results"), state.results().is_some_and(|r| !r.is_debug()) && !problems, CommandId::ToggleResults) });
            left.push(switch(Slot::Problems, glyphs::WARNING, "Problems", problems, if problems { CommandId::ToggleResults } else { CommandId::ShowProblems }));
        }
        let mut right = Vec::new();
        if let Some(label) = self.session.restricted_label() {
            right.push(item(Slot::Restricted, Some(glyphs::SHIELD), label.to_owned(), Tone::Attention, Some(CommandId::FolderTrust), 7));
        }
        if let Some(status) = self.session.claude_status() {
            let (tone, drop) = if status.waits() { (Tone::Attention, 6) } else { (Tone::Quiet, 4) };
            right.push(item(Slot::Claude, Some(glyphs::SPARKLE), status.label(), tone, None, drop));
        }
        // The SQL dialect (or "not set") beside the server, never assumed; a host's own item under a host.
        if let Some(sql) = self.session.sql_dialect_label().filter(|s| !s.is_empty()) {
            let action = (!state.hidden(CommandId::SqlDialect)).then_some(CommandId::SqlDialect);
            // A host's warning about the active file (Lenz SQL's Production connections) colours it.
            right.push(item(Slot::Sql, None, sql, if state.host_warns_active() { Tone::Attention } else { Tone::Quiet }, action, FITS));
        }
        let (server, action) = self.session.language_server_control();
        if !server.is_empty() {
            use code_core::semantics::Status;
            // What it indexes changes all the time: cut to the item's room, whole in the server's dialog.
            let indexing = state.provider().is_some_and(|v| matches!(v.status, Status::Indexing(_)));
            let server = if indexing { self.ui.fit(&server, small(), false, self.server_room()).into_owned() } else { server };
            let attention = state.provider().is_some_and(|v| matches!(v.status, Status::Missing(_) | Status::Failed(_)));
            right.push(item(Slot::Server, None, server, if attention { Tone::Attention } else { Tone::Quiet }, (!state.hidden(action)).then_some(action), FITS));
        }
        let position = position_label(&self.session.status_position());
        let digit = self.widest_digit();
        let width = |s: &str| self.ui.width(s, small(), false);
        // The items keep their places while their texts change: each has the room of the longest text it usually shows.
        // Only a window too narrow for the panels' switches takes that room back.
        let tight = std::cell::Cell::new(false);
        let room = |i: &StatusItem| match i.slot {
            _ if tight.get() => 0.0,
            Slot::Results => width("Results ()") + 3.0 * digit,
            Slot::Claude => width("Agent: not connected"),
            Slot::Server => self.server_room(),
            Slot::Position => self.position_room(),
            Slot::Language => ["JavaScript", "TypeScript", code_core::chrome::PLAIN_TEXT].map(width).into_iter().fold(0.0, f32::max),
            Slot::Encoding => width("UTF-8"),
            _ => 0.0,
        };
        if !position.is_empty() { right.push(item(Slot::Position, None, position, Tone::Quiet, Some(CommandId::GoToLine), 6)); }
        if !plain && let Some(doc) = state.current_source().filter(|d| d.image().is_none()) {
            right.push(item(Slot::Language, None, doc.language().map_or_else(|| code_core::chrome::PLAIN_TEXT.to_owned(), language_name), Tone::Quiet, None, 2));
            right.push(item(Slot::Encoding, None, doc.encoding().to_owned(), Tone::Quiet, Some(CommandId::StatusDetails), 1));
        }
        let message = self.session.status_message();
        let (k, h, y) = (ui_scale(1.0), self.status_h(), self.height - self.status_h());
        let edge = (6.0 * k).min(self.width / 2.0);
        let whole = (self.width + self.corner() - 2.0 * edge).max(0.0);
        let wide = |i: &StatusItem| 14.0 * k + i.icon.map_or(0.0, |_| 14.0 * k) + if i.label.is_empty() { 0.0 } else { width(&i.label).max(room(i)) + i.icon.map_or(0.0, |_| 5.0 * k) };
        let said = if message.is_empty() { 0.0 } else { (self.ui.width(&message, small(), false) + 14.0 * k).min(180.0 * k) };
        for step in 0..FITS {
            tight.set(step >= 4);
            for items in [&mut left, &mut right] {
                items.retain(|i| i.drop > step);
                for i in items.iter_mut().filter(|i| i.bare <= step) { i.label = String::new(); }
            }
            if left.iter().chain(&right).map(&wide).sum::<f32>() + said <= whole { break; }
        }
        let mut x = edge - self.corner();
        for i in &mut left {
            let w = wide(i);
            i.bounds = rect(x, y, w, h);
            x += w;
        }
        // What cannot give way is cut: the server's and the SQL item share the room with the message.
        let mut end = self.width - edge;
        let share = if right.iter().any(|i| i.slot == Slot::Sql) && right.iter().any(|i| i.slot == Slot::Server) { 0.35 } else if plain { 0.6 } else { 0.5 };
        for i in right.iter_mut().rev() {
            let w = wide(i).min((end - x).max(0.0)).min(if i.drop == FITS && said > 0.0 { (whole * share).max(end - x - said) } else { f32::MAX });
            if w < wide(i) { i.label = self.ui.fit(&i.label, small(), false, w - 14.0 * k - i.icon.map_or(0.0, |_| 19.0 * k)).into_owned(); }
            end -= w;
            i.bounds = rect(end, y, w, h);
        }
        if !message.is_empty() {
            let room = (end - x).max(0.0);
            let label = self.ui.fit(&message, small(), false, room - 14.0 * k).into_owned();
            let w = if label.is_empty() { 0.0 } else { self.ui.width(&label, small(), false) + 14.0 * k };
            let action = (!label.is_empty()).then_some(CommandId::StatusDetails);
            left.push(StatusItem { label, bounds: rect(x, y, w.min(room), h), ..item(Slot::Message, None, String::new(), Tone::Normal, action, FITS) });
        }
        left.append(&mut right);
        left
    }

    fn widest_digit(&self) -> f32 { ('0'..='9').map(|c| self.ui.width(c.encode_utf8(&mut [0; 4]), small(), false)).fold(0.0, f32::max) }

    fn server_room(&self) -> f32 { self.ui.width("LSP indexing %…", small(), false) + 3.0 * self.widest_digit() }

    /// The room of the caret's place: every line of the open file and columns to 999, whichever digits they have.
    pub(super) fn position_room(&self) -> f32 {
        let state = self.session.state();
        let lines = state.active().and_then(|tab| state.view(tab.id())).map_or(0, |view| view.line_count());
        let digits = lines.max(1000).ilog10() + 1 + 3;
        let mode = if state.vim_status().is_some() { "VISUAL LINE  " } else { "" };
        self.ui.width(mode, small(), false) + self.ui.width("Ln , Col ", small(), false) + digits as f32 * self.widest_digit()
    }

    /// One status bar item where it is drawn, and its label.
    pub(super) fn status_item(&self, slot: Slot) -> Option<(Bounds<Pixels>, String)> {
        self.status_items().into_iter().find(|i| i.slot == slot).map(|i| (i.bounds, i.label))
    }

    /// The item under `at` and what a click does; blank space is no control.
    pub(super) fn status_action_at(&self, at: gpui::Point<Pixels>) -> Option<CommandId> {
        let item = self.status_items().into_iter().find(|i| i.bounds.contains(&at))?;
        if item.slot == Slot::Claude { self.session.claude_click() } else { item.action }
    }

    /// A panel heading's buttons, packed to the right end of `left..left + width` at `top`, in their given order.
    pub(super) fn heading_buttons(&self, left: f32, width: f32, top: f32, labels: Vec<(CommandId, &'static str)>) -> Vec<(Bounds<Pixels>, CommandId, &'static str)> {
        let (icon, edge) = if width < ui_scale(360.0) { (19.0, 2.0) } else { (24.0, 6.0) };
        let (mut right, icon) = (left + width - ui_scale(edge), ui_scale(icon));
        let mut buttons: Vec<_> = labels.into_iter().rev().map(|(id, label)| {
            let w = heading_icon(label).map_or_else(|| self.ui.width(label, small(), false) + ui_scale(16.0), |_| icon).min((right - left).max(0.0));
            right -= w;
            (rect(right, top, w, tabs_h()), id, label)
        }).collect();
        buttons.reverse();
        buttons
    }

    /// The debug toolbar, right-aligned in the panel's heading: its icons in RubyMine's groups (Rerun and Stop; Resume
    /// and Pause; the steps; Evaluate and Watch; the breakpoints), then Hide (–) and ×.
    pub(super) fn debug_toolbar_buttons(&self) -> Vec<(Bounds<Pixels>, CommandId, &'static str)> {
        use code_core::session::DebugTool as T;
        let (top, side, gap) = (self.panel_top, icon_button(), ui_scale(10.0));
        let mut right = self.width - ui_scale(6.0);
        let mut buttons: Vec<_> = self.session.results_controls().into_iter().rev().map(|(id, label)| {
            let label = if id == CommandId::ToggleResults { "–" } else { label };
            let w = if T::of(id).is_some() { side } else { ui_scale(24.0) };
            right -= w;
            let b = (rect(right.max(0.0), top, if right < 0.0 { 0.0 } else { w }, tabs_h()), id, label);
            // A little room before each group, and between the toolbar and Hide.
            if matches!(T::of(id), Some(T::Rerun | T::Resume | T::StepOver | T::Evaluate | T::Breakpoints)) { right -= gap; }
            if id == CommandId::ToggleResults { right -= gap; }
            b
        }).collect();
        buttons.reverse();
        // The picker, last here, stands before the title: as wide as its words, or as the toolbar leaves it.
        if let Some(text) = self.session.results_header().and_then(|h| h.picker) {
            let (k, from) = (ui_scale(1.0), ui_scale(20.0));
            let (name, more) = picker_words(&text);
            let wide = self.ui.width(name, ui_size(), true) + (2.0 * ui::BUTTON_PAD + ui::ICON_GAP + 14.0) * k + if more.is_empty() { 0.0 } else { self.ui.width(more, small(), false) + ui::ICON_GAP * k };
            let w = wide.min(right - gap - from);
            if w >= ui_scale(44.0) { buttons.push((rect(from, top, w, tabs_h()), CommandId::ChooseDebugSession, "")); }
        }
        buttons
    }

    /// The stripe's buttons, in this view's coordinates (left of 0): the Explorer at the top, the windows that share
    /// the bottom (the core's list) at its foot, above the status bar.
    pub(super) fn stripe_buttons(&self) -> Vec<(Bounds<Pixels>, StripeItem, bool)> {
        if self.stripe <= 0.0 { return Vec::new() }
        let left = -self.stripe - match self.dock { Some((code_core::terminal::Side::Left, w)) => w, _ => 0.0 };
        let side = icon_button();
        let x = left + (self.stripe - side) / 2.0;
        let gap = ui_scale(6.0);
        let mut out = vec![(rect(x, self.bar_h() + gap, side, side), StripeItem::Explorer, self.sidebar_w > 0.0)];
        let tools = self.session.state().tool_windows();
        let mut y = self.height - self.status_h() - gap - tools.len() as f32 * (side + gap);
        for (tool, shown) in tools {
            out.push((rect(x, y, side, side), StripeItem::Tool(tool), shown));
            y += side + gap;
        }
        out
    }

    /// The command a stripe button runs.
    fn stripe_command(item: StripeItem) -> CommandId {
        match item { StripeItem::Explorer => CommandId::ToggleExplorer, StripeItem::Tool(t) => t.command() }
    }

    /// A click on the stripe: its window comes to the bottom or goes. True when it was there.
    pub(super) fn stripe_click(&mut self, at: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (top, bottom) = self.stripe_span();
        if !(top..bottom).contains(&f32::from(at.y)) { return false }
        if self.stripe <= 0.0 || f32::from(at.x) >= -match self.dock { Some((code_core::terminal::Side::Left, w)) => w, _ => 0.0 } { return false }
        match self.stripe_buttons().into_iter().find(|(b, ..)| b.contains(&at)) {
            Some((_, StripeItem::Tool(tool), _)) => self.dispatch(Command::ToggleToolWindow(tool), cx),
            Some((_, item, _)) => self.run_command(Self::stripe_command(item), window, cx),
            None => {}
        }
        cx.notify();
        true
    }

    /// The stripe as it is drawn this frame.
    pub(super) fn stripe_paint(&self) -> Option<StripePaint> {
        let live = self.session.state().debug().map(|d| &d.debugger).filter(|g| *g.status() != code_core::debug::Status::Ended);
        (self.stripe > 0.0).then(|| StripePaint { width: self.stripe, span: self.stripe_span(), buttons: self.stripe_buttons(), live: live.map(|g| debug_panel::state_color(g, self.session.state().palette())), bars: self.bars() })
    }

    /// The stripe's top and bottom: between the top and status bars where they reach over it.
    fn stripe_span(&self) -> (f32, f32) {
        if self.corner() > 0.0 { (self.bar_h(), self.height - self.status_h()) } else { (0.0, self.height) }
    }

    /// What names the icon button at `at`: its command and keys, or why it cannot run now.
    pub(super) fn button_tip(&self, at: gpui::Point<Pixels>) -> Option<String> {
        if let Some((_, item, _)) = self.stripe_buttons().into_iter().find(|(b, ..)| b.contains(&at)) {
            return Some(self.session.find_tooltip(Self::stripe_command(item)));
        }
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let over = |buttons: Vec<Button>| buttons.into_iter().find(|b| (b.0..b.1).contains(&x)).map(|b| self.session.tooltip_on(b.2, &On::Chosen));
        if (0.0..toolbar_h()).contains(&y) { return over(self.nav_buttons()); }
        if (self.bar_h()..self.body_y()).contains(&y) {
            return over(self.explorer_buttons()).or_else(|| self.tab_button_at(x, y).map(|b| b.map_or_else(|_| "Tab actions".into(), |id| self.session.find_tooltip(id))));
        }
        // The debug toolbar's icons: their names and keys, or why they cannot run now.
        if self.debug_panel_shown() && let Some((_, id, _)) = self.results_buttons().into_iter().find(|(b, ..)| b.contains(&at)) {
            return Some(self.session.tooltip_on(id, &On::Session));
        }
        if let Some(id) = self.test_button_at(at) { return Some(self.session.find_tooltip(id)); }
        // A switch cut to its icon keeps its name here.
        self.status_items().into_iter().find(|i| i.label.is_empty() && i.bounds.contains(&at)).and_then(|i| i.action).map(|id| self.session.find_tooltip(id))
    }

    /// The bars' look for this frame.
    pub(super) fn bars(&self) -> Bars {
        Bars {
            h: self.bar_h(),
            ui: self.ui.clone(),
            chrome: Chrome::new(self.session.state().palette()),
            menu: self.app_menu_button(),
            menu_on: self.app_menu_hover || matches!(self.modal, Some(Modal::AppMenu { .. } | Modal::CommandGroup { .. })),
            top: self.top_bar(),
            field_on: self.commands_hover,
            explorer: self.explorer_buttons(),
            explorer_title: self.explorer_title(),
            tabs: self.tab_buttons().map(|(_, at)| (at, self.session.disabled(CommandId::SplitRight).is_none())),
            more_on: self.more_hover,
            status: self.status_items(),
            hover: self.nav_hover,
            bar_hover: self.bar_hover,
            corner: self.corner(),
            sidebar: self.sidebar_w,
            #[cfg(feature = "ai")]
            agents: self.session.state().terminal().view(code_core::terminal::Panel::Agents).shown(),
        }
    }
}

pub(super) struct Bars {
    /// The top bar's height.
    pub(super) h: f32,
    pub ui: ui::Ui,
    pub chrome: Chrome,
    menu: Bounds<Pixels>,
    menu_on: bool,
    top: TopBar,
    field_on: bool,
    explorer: Vec<Button>,
    explorer_title: String,
    tabs: Option<([f32; 2], bool)>,
    more_on: bool,
    status: Vec<StatusItem>,
    hover: Option<CommandId>,
    /// The hovered button is the top bar's: another window's button of the same command does not light with it.
    bar_hover: bool,
    corner: f32,
    sidebar: f32,
    #[cfg(feature = "ai")]
    agents: bool,
}

/// The signs among a heading's labels are drawn as icons.
fn heading_icon(label: &str) -> Option<char> {
    Some(match label {
        "‹" => glyphs::CHEVRON_LEFT,
        "›" => glyphs::CHEVRON_RIGHT,
        "×" => glyphs::CLOSE,
        "+" => glyphs::ADD,
        "–" => glyphs::CHEVRON_DOWN,
        "■" => glyphs::STOP,
        "↻" => glyphs::DEBUG_RESTART,
        "⇄" => glyphs::LAYOUT_SIDEBAR_RIGHT,
        _ => return None,
    })
}

impl Bars {
    /// A panel's heading strip, `(x, y, w, h)`, with a line above and below it.
    pub(super) fn paint_heading(&self, window: &mut Window, _cx: &mut App, (x, y, w, h): (f32, f32, f32, f32), ground: u32) {
        lenz_gpui::fill(window, x, y, w, h, ground);
        lenz_gpui::fill(window, x, y, w, 1.0, self.chrome.line);
        lenz_gpui::fill(window, x, y + h - 1.0, w, 1.0, self.chrome.line);
    }

    /// One of [`ReaderView::heading_buttons`], in the row its bounds span.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_heading_button(&self, window: &mut Window, cx: &mut App, x0: f32, y0: f32, b: Bounds<Pixels>, id: CommandId, label: &str, enabled: bool) {
        let (x, y, w, h) = (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
        if w <= 0.0 { return; }
        let side = ui_scale(ui::SMALL_BUTTON_H).min(h);
        if enabled && !self.bar_hover && self.hover == Some(id) { ui::round(window, x, y + (h - side) / 2.0, w, side, 5.0, self.chrome.hover); }
        let color = if enabled { self.chrome.ink.normal } else { self.chrome.ink.disabled };
        match heading_icon(label) {
            Some(glyph) => { let size = ui_scale(14.0).min(w); self.ui.icon(window, cx, x + (w - size) / 2.0, y, h, glyph, size, color); }
            None => { let shown = self.ui.fit(label, small(), false, w); self.ui.text(window, cx, x + ((w - self.ui.width(&shown, small(), false)) / 2.0).max(0.0), y, h, &shown, small(), false, color); }
        }
    }

    /// The Debug window's picker: the shown program's name, a chevron, as it opens a list, and how many others are paused.
    pub(super) fn paint_debug_picker(&self, window: &mut Window, cx: &mut App, x0: f32, y0: f32, b: Bounds<Pixels>, text: &str) {
        let (x, y, w, h, k) = (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height), ui_scale(1.0));
        let bh = ui_scale(ui::SMALL_BUTTON_H).min(h);
        if !self.bar_hover && self.hover == Some(CommandId::ChooseDebugSession) { ui::round(window, x, y + (h - bh) / 2.0, w, bh, 5.0, self.chrome.hover); }
        let (name, more) = picker_words(text);
        let (pad, gap, chevron) = (ui::BUTTON_PAD * k, ui::ICON_GAP * k, 14.0 * k);
        let name = self.ui.fit(name, ui_size(), true, w - 2.0 * pad - gap - chevron);
        self.ui.text(window, cx, x + pad, y, h, &name, ui_size(), true, self.chrome.ink.strong);
        let at = x + pad + self.ui.width(&name, ui_size(), true) + gap;
        self.ui.icon(window, cx, at, y, h, glyphs::CHEVRON_DOWN, chevron, self.chrome.ink.secondary);
        let at = at + chevron + gap;
        let more = self.ui.fit(more, small(), false, x + w - pad - at);
        self.ui.text(window, cx, at, y, h, &more, small(), false, self.chrome.ink.secondary);
    }

    /// One of the debug toolbar's icons: Resume green and Stop red, the two that decide what the program does; the rest
    /// in the bar's ink; the breakpoints the gutter's dot; dimmed when it cannot run now; Mute Breakpoints filled and
    /// red while on.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_debug_tool(&self, window: &mut Window, cx: &mut App, x0: f32, y0: f32, b: Bounds<Pixels>, id: CommandId, tool: code_core::session::DebugTool, enabled: bool, on: bool, p: &lenz_content::theme::Palette) {
        use code_core::session::DebugTool as T;
        let (x, y, w, h) = (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
        if w <= 0.0 { return; }
        let (side, icon) = (icon_button().min(w), ui_scale(16.0).min(w));
        if on || enabled && !self.bar_hover && self.hover == Some(id) { ui::round(window, x + (w - side) / 2.0, y + (h - side) / 2.0, side, side, 5.0, if on { self.chrome.on } else { self.chrome.hover }); }
        let (glyph, tone) = match tool {
            T::Rerun => (glyphs::DEBUG_RESTART, None),
            T::Stop => (glyphs::STOP, Some(p.error)),
            T::Resume => (glyphs::DEBUG_CONTINUE, Some(p.status[0])),
            T::Pause => (glyphs::DEBUG_PAUSE, None),
            T::StepOver => (glyphs::DEBUG_STEP_OVER, None),
            T::StepInto => (glyphs::DEBUG_STEP_INTO, None),
            T::StepOut => (glyphs::DEBUG_STEP_OUT, None),
            T::Evaluate => (glyphs::SYMBOL_OPERATOR, None),
            T::Watch => (glyphs::EYE, None),
            T::Breakpoints => (glyphs::CIRCLE_LARGE_FILLED, Some(p.error)),
            T::Mute => (glyphs::CIRCLE_SLASH, on.then_some(p.error)),
        };
        let color = match (enabled, tone) { (false, _) => self.chrome.ink.disabled, (true, Some(t)) => p.readable_on(t, p.sidebar_bg), (true, None) => self.chrome.ink.normal };
        let icon = if tool == T::Breakpoints { icon * 0.72 } else { icon };
        self.ui.icon(window, cx, x + (w - icon) / 2.0, y, h, glyph, icon, color);
    }

    /// A 26 px button at `x`, centred in the row `y..y + h`: its fill, then its icon and colour.
    #[allow(clippy::too_many_arguments)]
    fn icon(&self, window: &mut Window, cx: &mut App, x: f32, y: f32, h: f32, glyph: char, enabled: bool, on: bool, hover: bool) {
        let (side, icon) = (icon_button(), ui_scale(16.0));
        if on || hover && enabled { ui::round(window, x, y + (h - side) / 2.0, side, side, 5.0, if on { self.chrome.on } else { self.chrome.hover }); }
        let ink = &self.chrome.ink;
        self.ui.icon(window, cx, x + (side - icon) / 2.0, y, h, glyph, icon, if !enabled { ink.disabled } else if on { ink.strong } else { ink.normal });
    }

    /// The top bar, unless a host draws it, and the explorer's heading.
    pub(super) fn paint_top(&self, window: &mut Window, cx: &mut App, p: &lenz_content::theme::Palette, x0: f32, y0: f32, w: f32) {
        if self.h > 0.0 { self.paint_bar(window, cx, p, x0, y0, w); }
        let k = ui_scale(1.0);
        if self.sidebar > 0.0 {
            let (y, h) = (y0 + self.h, tabs_h());
            let end = self.explorer.first().map_or(self.sidebar, |b| b.0) - 8.0 * k;
            let ink = p.ink(p.sidebar_bg);
            lenz_gpui::fill(window, x0, y, self.sidebar, h, p.sidebar_bg);
            self.ui.text(window, cx, x0 + 12.0 * k, y, h, &self.ui.fit(&self.explorer_title, ui_size(), true, end - 12.0 * k), ui_size(), true, ink.strong);
            for (from, _, id, enabled, _) in &self.explorer {
                if let Some(glyph) = button_icon(*id) { self.icon(window, cx, x0 + from, y, h, glyph, *enabled, false, self.hover == Some(*id)); }
            }
        }
    }

    fn paint_bar(&self, window: &mut Window, cx: &mut App, p: &lenz_content::theme::Palette, x0: f32, y0: f32, w: f32) {
        let (h, k, c) = (self.h, ui_scale(1.0), &self.chrome);
        lenz_gpui::fill(window, x0 - self.corner, y0, w + self.corner, h, c.bar);
        lenz_gpui::fill(window, x0 - self.corner, y0 + h - 1.0, w + self.corner, 1.0, c.line);
        self.icon(window, cx, x0 + f32::from(self.menu.left()), y0, h, glyphs::MENU, true, false, self.menu_on);
        for (from, _, id, enabled, label) in &self.top.buttons {
            #[cfg(feature = "ai")]
            let on = *id == CommandId::ShowAgentPanel && self.agents;
            #[cfg(not(feature = "ai"))]
            let on = false;
            let hover = self.bar_hover && self.hover == Some(*id);
            // The run widget's configuration: what its program is doing, its name, and a chevron, as it opens a list.
            if *id == CommandId::ChooseRunConfiguration {
                let (bh, text, mark) = (ui_scale(ui::BUTTON_H), self.ui.width(label, ui_size(), false), run_mark_w(self.top.running));
                if hover { ui::round(window, x0 + from, y0 + (h - bh) / 2.0, text + (2.0 * ui::BUTTON_PAD + ui::ICON_GAP + 14.0 + mark) * k, bh, 5.0, c.hover); }
                let at = x0 + from + ui::BUTTON_PAD * k;
                if let Some(running) = self.top.running { ui::round(window, at, y0 + (h - 8.0 * k) / 2.0, 8.0 * k, 8.0 * k, 4.0, p.readable_on(running.color(p), c.bar)); }
                let at = at + mark * k;
                self.ui.text(window, cx, at, y0, h, label, ui_size(), false, if *enabled { c.ink.strong } else { c.ink.disabled });
                self.ui.icon(window, cx, at + text + ui::ICON_GAP * k, y0, h, glyphs::CHEVRON_DOWN, 14.0 * k, c.ink.secondary);
                continue;
            }
            // Run, Rerun and Debug in the green of things added, Stop in the error's red, as the run widgets of IDEs.
            if matches!(id, CommandId::RunSelectedConfiguration | CommandId::DebugSelectedConfiguration | CommandId::StopLaunch | CommandId::Relaunch) && let Some(glyph) = button_icon(*id) {
                let (side, icon) = (icon_button(), ui_scale(16.0));
                if hover && *enabled { ui::round(window, x0 + from, y0 + (h - side) / 2.0, side, side, 5.0, c.hover); }
                let tone = if *id == CommandId::StopLaunch { p.error } else { p.status[0] };
                let color = if *enabled { p.readable_on(tone, c.bar) } else { c.ink.disabled };
                self.ui.icon(window, cx, x0 + from + (side - icon) / 2.0, y0, h, glyph, icon, color);
                continue;
            }
            let Some(glyph) = button_icon(*id) else { continue };
            if label.is_empty() { self.icon(window, cx, x0 + from, y0, h, glyph, *enabled, on, hover); continue; }
            // The branch: its icon, its name, and a chevron, as it opens a list.
            let (bh, text) = (ui_scale(ui::BUTTON_H), self.ui.width(label, ui_size(), false));
            let x = x0 + from + ui::BUTTON_PAD * k;
            if hover { ui::round(window, x0 + from, y0 + (h - bh) / 2.0, text + (2.0 * (ui::BUTTON_PAD + ui::ICON_GAP) + 30.0) * k, bh, 5.0, c.hover); }
            self.ui.icon(window, cx, x, y0, h, glyph, 16.0 * k, c.ink.normal);
            let at = x + (16.0 + ui::ICON_GAP) * k;
            self.ui.text(window, cx, at, y0, h, label, ui_size(), false, if *enabled { c.ink.normal } else { c.ink.disabled });
            self.ui.icon(window, cx, at + text + ui::ICON_GAP * k, y0, h, glyphs::CHEVRON_DOWN, 14.0 * k, c.ink.secondary);
        }
        if let Some((x, title)) = &self.top.title { self.ui.text(window, cx, x0 + x, y0, h, title, ui_size(), true, c.ink.strong); }
        if let Some((b, bare)) = &self.top.field {
            let (x, y, w, bh) = (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
            if *bare { self.icon(window, cx, x, y0, h, glyphs::SEARCH, true, false, self.field_on); }
            else {
                let ink = p.ink(p.bg);
                let color = if self.field_on { ink.normal } else { ink.secondary };
                ui::outline(window, x, y, w, bh, 6.0, p.bg, if self.field_on { lenz_content::theme::mix(c.line, p.fg, 0.3) } else { c.line });
                let pad = ui::BUTTON_PAD * k;
                self.ui.icon(window, cx, x + pad, y, bh, glyphs::SEARCH, 14.0 * k, color);
                let key = if cfg!(target_os = "macos") { "Cmd+Shift+P" } else { "Ctrl+Shift+P" };
                let kw = self.ui.width(key, small(), false);
                let from = x + pad + 21.0 * k;
                let room = x + w - pad - from;
                let key_fits = room >= kw + 12.0 * k + self.ui.width(SEARCH, ui_size(), false);
                if key_fits { self.ui.text(window, cx, x + w - pad - kw, y, bh, key, small(), false, color); }
                self.ui.text(window, cx, from, y, bh, &self.ui.fit(SEARCH, ui_size(), false, room), ui_size(), false, color);
            }
        }
    }

    /// Split Right and the tab's menu, over the end of the tabs' row.
    pub(super) fn paint_tab_buttons(&self, window: &mut Window, cx: &mut App, x0: f32, y0: f32) {
        let Some(([split, more], enabled)) = self.tabs else { return };
        let (y, h) = (y0 + self.h, tabs_h());
        self.icon(window, cx, x0 + split, y, h - 1.0, glyphs::SPLIT_HORIZONTAL, enabled, false, self.hover == Some(CommandId::SplitRight));
        self.icon(window, cx, x0 + more, y, h - 1.0, glyphs::ELLIPSIS, true, false, self.more_on);
    }

    pub(super) fn paint_status(&self, window: &mut Window, cx: &mut App, p: &lenz_content::theme::Palette, x0: f32, y: f32, w: f32) {
        let (h, k, c) = (status_h(), ui_scale(1.0), &self.chrome);
        lenz_gpui::fill(window, x0 - self.corner, y, w + self.corner, h, c.bar);
        lenz_gpui::fill(window, x0 - self.corner, y, w + self.corner, 1.0, c.line);
        for i in &self.status {
            let (x, w) = (x0 + f32::from(i.bounds.left()), f32::from(i.bounds.size.width));
            let hover = i.action.is_some() && self.hover == i.action && i.tone != Tone::Off;
            if i.on || hover { ui::round(window, x, y + 4.0 * k, w, h - 7.0 * k, 5.0, if i.on { c.on } else { c.hover }); }
            let color = match i.tone {
                Tone::Attention => p.readable_on(p.error, c.bar),
                Tone::Off => c.ink.disabled,
                Tone::Normal if i.on => c.ink.strong,
                Tone::Normal => c.ink.normal,
                Tone::Quiet => c.ink.secondary,
            };
            let mut at = x + 7.0 * k;
            if let Some(glyph) = i.icon {
                self.ui.icon(window, cx, at, y, h, glyph, 14.0 * k, color);
                at += 19.0 * k;
            }
            self.ui.text(window, cx, at, y, h, &i.label, small(), false, color);
        }
    }
}

const SEARCH: &str = "Search or run a command";

#[cfg(test)]
#[test]
fn positions_are_said_in_words_and_languages_by_their_names() {
    assert_eq!(position_label("7:16"), "Ln 7, Col 16");
    assert_eq!(position_label("NORMAL  7:16"), "NORMAL  Ln 7, Col 16");
    assert_eq!((position_label("Line 7"), position_label("NORMAL  Line 7")), ("Ln 7".into(), "NORMAL  Ln 7".into()));
    assert_eq!((position_label("640×480"), position_label("")), ("640×480".into(), String::new()));
    use lenz_content::highlight::Language as L;
    assert_eq!([L::Rust, L::Cpp, L::JavaScript, L::Env].map(language_name), ["Rust", "C++", "JavaScript", "Env"]);
}
