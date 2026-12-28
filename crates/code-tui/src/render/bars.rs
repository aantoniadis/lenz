//! The top bar and the status bar.
use super::*;
use code_core::terminal::Panel as Terminals;
use lenz_terminal_ui::frame::{self, fit, keys, switches, text};

/// One cell of the status bar's right side.
struct Item {
    label: String,
    /// The cells it keeps while its text changes, so that nothing beside it moves.
    room: u16,
    tone: u32,
    strong: bool,
    action: Option<CommandId>,
    /// From this narrowness on it leaves the bar; at [`FITS`] it never does.
    drop: u8,
}

/// How far the status bar gives way: each step takes one more kind of item away.
const FITS: u8 = 12;

impl App {
    /// The menu, back and forward, the project and its branch, the command field and help.
    pub(super) fn draw_toolbar(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, p: &Palette) {
        let (buf, state) = (frame.buffer_mut(), self.session.state());
        let base = style(p.fg, p.header_bg);
        fill(buf, area, base);
        if area.is_empty() { return; }
        let end = area.right();
        let open = self.modal.as_ref().is_some_and(|m| matches!(m.kind, Prompt::Menu(_)));
        geometry.app_menu = Rect { width: area.width.min(3), ..area };
        text(buf, area.x, area.y, end, " ☰ ", if open { frame::on(p) } else { base });
        let mut x = geometry.app_menu.right();
        let mut branches = false;
        for (id, label) in self.session.toolbar() {
            // The explorer's switch is in the status bar with the other panels'.
            if id == CommandId::ToggleExplorer { continue; }
            if id == CommandId::GitBranches { branches = true; continue; }
            let label = match id { CommandId::Back => "‹", CommandId::Forward => "›", _ => label };
            let width = label.width() as u16 + 2;
            if x + width > end { break; }
            let ink = if self.session.disabled(id).is_some() { p.dim } else { p.fg };
            geometry.controls.push((id, Rect { x, width, ..area }));
            x = text(buf, x, area.y, end, &format!(" {label} "), base.fg(color(ink)));
        }
        let help = if area.width >= 24 { 3 } else { 0 };
        let end = end - help;
        if help > 0 {
            geometry.help = Rect { x: end, width: help, ..area };
            text(buf, end, area.y, area.right(), " ? ", base);
        }
        // The run widget at the right, as RubyMine's: the configuration Run and Debug start (a list to choose another),
        // ▶ Run and Debug, or ↻ Rerun and ■ Stop while its program runs; it gives way first in a narrow terminal.
        let mut end = end;
        if area.width >= 100 && state.project().is_some() && !state.hidden(CommandId::RunSelectedConfiguration) {
            let widget = self.session.run_widget();
            let ink = |c| base.fg(color(p.readable_on(c, p.header_bg)));
            let mut cells: Vec<(CommandId, String, Style)> = Vec::new();
            if let Some(running) = widget.running { cells.push((CommandId::ChooseRunConfiguration, " ●".to_owned(), ink(running.color(p)))); }
            cells.push((CommandId::ChooseRunConfiguration, format!(" {} ▾ ", fit(widget.name.as_deref().unwrap_or("Add Configuration…"), 24)), base));
            cells.extend(widget.buttons.into_iter().map(|id| match id {
                CommandId::StopLaunch => (id, " ■ ".to_owned(), ink(p.error)),
                CommandId::DebugSelectedConfiguration => (id, " Debug ".to_owned(), ink(p.status[0])),
                CommandId::Relaunch => (id, " ↻ ".to_owned(), ink(p.status[0])),
                _ => (id, " ▶ ".to_owned(), ink(p.status[0])),
            }));
            let width: u16 = cells.iter().map(|(_, l, _)| l.width() as u16).sum();
            if end > x + width + 26 {
                let mut cx = end - width;
                geometry.run_widget = Rect { x: cx, width, ..area };
                end = cx.saturating_sub(1);
                for (id, label, st) in cells {
                    let st = if self.session.disabled_on(id, &On::Chosen).is_some() { base.fg(color(p.dim)) } else { st };
                    let from = cx;
                    cx = text(buf, cx, area.y, area.right(), &label, st);
                    geometry.controls.push((id, Rect { x: from, width: cx - from, ..area }));
                }
            }
        }
        if area.width >= 60 && state.project().is_some() {
            x = text(buf, x + 1, area.y, end, &fit(&self.session.project_title(), 24), base.add_modifier(Modifier::BOLD)) + 1;
        }
        if branches && let Some(branch) = self.session.branch_label() {
            let name = branch.trim_start_matches("⎇ ");
            let room = end.saturating_sub(x + 6).min(32);
            if room >= 3 {
                let label = if self.nerd_icons() { Icon::Branch.label(true, &fit(name, room)).into_owned() } else { format!("⎇ {}", fit(name, room)) };
                let ink = if self.session.disabled(CommandId::GitBranches).is_some() { p.dim } else { p.fg };
                let from = x;
                x = text(buf, x, area.y, end, &format!(" {label} ▾ "), base.fg(color(ink)));
                geometry.controls.push((CommandId::GitBranches, Rect { x: from, width: x - from, ..area }));
            }
        }
        // In the middle of the window, or of the room left where the sides reach past it.
        let width = end.saturating_sub(x + 4).min(46);
        if width < 20 { return; }
        let from = (area.x + (area.width - width) / 2).min(end.saturating_sub(width + 2)).max(x + 2);
        let field = Rect { x: from, width, ..area };
        let ink = style(p.dim, p.bg);
        fill(buf, field, ink);
        let ask = if width < 34 { "Run a command" } else { "Search or run a command" };
        text(buf, from + 1, area.y, field.right(), &Icon::Search.label(self.nerd_icons(), ask), ink);
        text(buf, field.right() - 4, area.y, field.right(), "F10", ink);
        geometry.command_menus.push(field);
    }

    /// The panels' switches at the left, what there is to say next to them, the file's and the project's state at the
    /// right. Everything keeps its place while its text changes, and gives way from the least needed as the bar narrows.
    pub(super) fn draw_status(&self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, p: &Palette) {
        let (buf, state) = (frame.buffer_mut(), self.session.state());
        let base = style(p.fg, p.header_bg);
        fill(buf, area, base);
        if area.is_empty() { return; }
        if self.focus == Focus::Tree && let Some(row) = state.tree_rows().nth(self.tree_at)
            && let Some(hint) = state.archive_tree().hint(&row.path) {
            let path = state.archive_tree().display_path(&row.path).filter(|_| area.width >= 80);
            let menu = keys(buf, area, &[("F10", if area.width >= 80 { "commands" } else { "" })], p);
            let end = menu.first().map_or(area.right(), |menu| menu.x.max(area.x)).saturating_sub(1);
            geometry.command_menus.extend(menu);
            text(buf, area.x + 1, area.y, end, &fit(&path.map_or_else(|| hint.to_owned(), |path| format!("{hint} · {path}")), end.saturating_sub(area.x + 1)), base);
            return;
        }
        // A narrow bar is the save's alone while there is something to say about it.
        let saving = area.width < 60 && state.active().and_then(|tab| state.view(tab.id())).is_some_and(|view| view.save_status().message().is_some());
        let mut left = if saving { Vec::new() } else { self.panel_switches() };
        let mut right = if saving { Vec::new() } else { self.status_items(p) };
        let message = self.session.status_message();
        // A terminal has no pointer hover: with nothing more specific to say, the caret line's test run control does.
        let message = if message.is_empty() { self.session.caret_debug_tooltip().or_else(|| self.session.caret_test_tooltip()).or_else(|| self.session.caret_hierarchy_tooltip()).unwrap_or(message) } else { message };
        let (mut menu, mut said) = ("commands", 0);
        for step in 0..=FITS {
            // What is said comes before the language and the panels' switches, and is cut once they have gone.
            said = if message.is_empty() { 0 } else { (message.width() as u16).min(match step { 0..5 => 64, 5..8 => 40, _ => 16 }) + 2 };
            // Only a bar too narrow for the panels' switches takes back the room kept for longer texts.
            if step >= 4 { menu = ""; for item in &mut right { item.room = 0; } }
            left.retain(|(.., drop)| *drop > step);
            right.retain(|item| item.drop > step || item.drop == FITS);
            let switches: u16 = left.iter().map(|(label, ..)| label.width() as u16 + 3).sum();
            let items: u16 = right.iter().map(|item| width(item) + 3).sum();
            if switches + items + said + menu.width() as u16 + 6 <= area.width { break; }
        }
        let shown = switches(buf, area, left.iter().map(|(label, on, id, _)| (label.as_str(), *on, *on || self.session.disabled(*id).is_none())), p);
        geometry.controls.extend(left.iter().zip(&shown).map(|((_, _, id, _), cell)| (*id, *cell)));
        let from = shown.last().map_or(area.x, |cell| cell.right()) + 1;
        let hint = keys(buf, area, &[("F10", menu)], p).first().copied().filter(|cell| cell.x >= area.x).unwrap_or_default();
        geometry.command_menus.push(hint);
        // From the right end; the server and the SQL dialect are cut rather than left out.
        let mut end = if hint.is_empty() { area.right() } else { hint.x.saturating_sub(3) }.max(from);
        for item in right.iter().rev() {
            let free = end.saturating_sub(from);
            let w = width(item).min(if item.drop == FITS && said > 0 { (area.width / 3).max(free.saturating_sub(said)) } else { free }).min(free);
            if w < 3 { continue; }
            let x = end - w;
            let ink = base.fg(color(p.readable_on(item.tone, p.header_bg)));
            let label = fit(&item.label, w);
            text(buf, x, area.y, end, &label, if item.strong { ink.add_modifier(Modifier::BOLD) } else { ink });
            if let Some(id) = item.action { geometry.controls.push((id, Rect { x, width: label.width() as u16, ..area })); }
            end = x.saturating_sub(3).max(from);
        }
        // A cell is a control only while it says something; blank space between cells does nothing.
        let room = (end + 1).saturating_sub(from).min(area.right().saturating_sub(from));
        if message.is_empty() || room < 2 { return; }
        let label = fit(&message, room);
        text(buf, from, area.y, from + room, &label, base);
        geometry.controls.push((CommandId::StatusDetails, Rect { x: from, width: label.width() as u16, ..area }));
    }

    /// The caret's place, and the cells it keeps: every line of the open file, and columns to 999.
    pub(crate) fn position(&self) -> (String, u16) {
        let state = self.session.state();
        let lines = state.active().and_then(|tab| state.view(tab.id())).map_or(0, |view| view.line_count());
        (code_core::chrome::position_label(&self.session.status_position()), 12 + number_cells(lines.max(100)) + if state.vim_status().is_some() { 13 } else { 0 })
    }

    /// Where a host's buttons go: the end of the tab row of the pane at `screen`'s top right, unless they would leave
    /// the tabs too little room.
    pub(super) fn host_tools_area(&self, pane: Rect, screen: Rect) -> Rect {
        let width = self.host.tools.iter().map(|(label, _)| label.width() as u16 + 1).sum::<u16>();
        let fits = width > 0 && pane.height > 0 && pane.y == screen.y && pane.right() == screen.right() && pane.width >= width + 16;
        if fits { Rect { x: pane.right() - width, width, height: 1, ..pane } } else { Rect::default() }
    }

    pub(super) fn draw_host_tools(&self, buf: &mut Buffer, geometry: &mut Geometry, area: Rect, p: &Palette) {
        fill(buf, area, style(p.fg, p.header_bg));
        let mut x = area.x;
        for (label, look) in &self.host.tools {
            let from = x;
            x = text(buf, x, area.y, area.right(), label, *look);
            geometry.host_tools.push(Rect { x: from, width: x - from, ..area });
            x += 1;
        }
    }

    /// The panels: each one's name, whether it shows, its command, and when it leaves a narrow bar.
    fn panel_switches(&self) -> Vec<(String, bool, CommandId, u8)> {
        let state = self.session.state();
        let problems = state.results().is_some_and(|r| r.results_kind() == code_core::search::ResultsKind::Problems);
        let hidden = self.session.hidden_results_label();
        vec![
            ("Explorer".into(), state.shows_explorer() && self.tree_shown, CommandId::ToggleExplorer, 7),
            ("Terminal".into(), state.terminal().view(Terminals::Shells).shown(), CommandId::ShowTerminal, 6),
            ("Problems".into(), problems, if problems { CommandId::ToggleResults } else { CommandId::ShowProblems }, 3),
            // Last, as its count comes and goes.
            (hidden.unwrap_or_else(|| "Results".into()), state.results().is_some() && !problems, CommandId::ToggleResults, 5),
        ]
    }

    /// The bar's right side, from left to right.
    fn status_items(&self, p: &Palette) -> Vec<Item> {
        use code_core::semantics::Status;
        let state = self.session.state();
        let mut items = Vec::new();
        let mut put = |label: String, room: u16, tone, strong, action, drop| if !label.is_empty() { items.push(Item { label, room, tone, strong, action, drop }) };
        // While the open folder is not trusted, Lenz runs no code from it: a click opens the folder-trust dialog.
        if let Some(label) = self.session.restricted_label() { put(label.into(), 0, p.accent, true, Some(CommandId::FolderTrust), 10); }
        // The agent in Lenz's terminal: a click does what it needs next.
        if let Some((status, id)) = self.session.claude_status().zip(self.session.claude_click()) {
            let (tone, drop) = if status.waits() { (p.accent, 11) } else { (p.dim, 8) };
            put(status.label(), 0, tone, status.waits(), Some(id), drop);
        }
        // The SQL dialect the file is written for, "not set" included: never assumed, always visible. A host's warning
        // about the active file (Lenz SQL's Production connections) colours it.
        if let Some(label) = self.session.sql_dialect_label() {
            let warns = state.host_warns_active();
            put(label, 0, if warns { p.error } else { p.dim }, warns, (!state.hidden(CommandId::SqlDialect)).then_some(CommandId::SqlDialect), FITS);
        }
        let (server, action) = self.session.language_server_control();
        let attention = state.provider().is_some_and(|v| matches!(v.status, Status::Missing(_) | Status::Failed(_)));
        put(server, 14, if attention { p.accent } else { p.dim }, attention, (!state.hidden(action)).then_some(action), FITS);
        let (mut place, mut room) = self.position();
        if let Some((index, count)) = self.independent_view {
            place = format!("{place} · View {index}/{count}").trim_start_matches(" · ").to_owned();
            room += 11;
        }
        put(place, room, p.fg, false, Some(CommandId::GoToLine), 9);
        if let Some(doc) = state.current_source().filter(|d| d.image().is_none()) {
            put(doc.language().map_or_else(|| code_core::chrome::PLAIN_TEXT.to_owned(), code_core::chrome::language_name), 10, p.dim, false, None, 2);
            put(doc.encoding().to_owned(), 5, p.dim, false, Some(CommandId::StatusDetails), 1);
        }
        items
    }
}

fn width(item: &Item) -> u16 { (item.label.width() as u16).max(item.room) }
