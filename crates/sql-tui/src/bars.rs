//! Lenz SQL's frame: the top bar with the active file's connection and its access, Run at the end of the console's
//! tabs, the status bar, and the start screen while there is no connection.
use code_core::session::CommandId;
use code_tui::Parts;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::{icons::Icon, theme::{Palette, blend}};
use lenz_terminal_ui::frame::{self, Button, fit, look, text};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}};
use sql_core::{Area, Command, connections::Kind};
use unicode_width::UnicodeWidthStr;

use super::{App, fill, style};

/// What a click on a cell of the frame does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Press {
    Sql(Command),
    Code(CommandId),
    /// Lenz Code's menu, and its help.
    Menu,
    Help,
    /// A row of the start screen.
    Start(usize),
}

/// The start screen's rows: each kind of database, then a file.
const START_ROWS: usize = Kind::ALL.len() + 1;

impl App {
    /// The menu, back and forward, the connection and its access, the commands' field and help.
    pub(crate) fn draw_top(&mut self, buf: &mut Buffer, area: Rect, p: &Palette) {
        let base = style(p.fg, p.header_bg);
        fill(buf, area, base);
        if area.is_empty() { return; }
        let session = self.editor.session();
        let nerd = self.editor.0.nerd_icons();
        let mut at = vec![(Rect { width: area.width.min(3), ..area }, Press::Menu)];
        let mut x = text(buf, area.x, area.y, area.right(), " ☰ ", base);
        for (id, label) in [(CommandId::Back, " ‹ "), (CommandId::Forward, " › ")] {
            if x + 3 > area.right() { break; }
            at.push((Rect { x, width: 3, ..area }, Press::Code(id)));
            x = text(buf, x, area.y, area.right(), label, if session.disabled(id).is_some() { style(p.dim, p.header_bg) } else { base });
        }
        let help = if area.width >= 24 { 3 } else { 0 };
        let end = area.right() - help;
        if help > 0 {
            at.push((Rect { x: end, width: help, ..area }, Press::Help));
            text(buf, end, area.y, area.right(), " ? ", base);
        }
        // The connection: its colour, when it has one, its name and kind, and whether it can write.
        let ink = |rgb: u32| style(p.readable_on(rgb, p.header_bg), p.header_bg);
        let place = self.sql.place(session);
        if area.width >= 40 {
            x += 1;
            if let Some(c) = self.sql.active_color(session) { x = text(buf, x, area.y, end, "● ", ink(c.rgb())); }
            x = text(buf, x, area.y, end, &fit(&self.sql.place_title(session), (area.width / 4).min(32)), base.add_modifier(Modifier::BOLD)) + 2;
        }
        if let Some(place) = place.filter(|_| area.width >= 60) {
            if area.width >= 100 { x = text(buf, x, area.y, end, place.kind, style(p.dim, p.header_bg)) + 2; }
            if place.production { x = text(buf, x, area.y, end, "Production", ink(p.error).add_modifier(Modifier::BOLD)) + 2; }
            if let Some(waits) = place.waits { x = text(buf, x, area.y, end, waits, style(p.dim, p.header_bg)) + 2; }
            if let Some(writes) = place.writes {
                let (label, command) = if writes { ("Writes allowed", Command::ReadOnly) } else { ("Read-only", Command::AllowWrites) };
                let label = if nerd { format!(" {} {label} ", if writes { '\u{f09c}' } else { '\u{f023}' }) } else { format!(" {label} ") };
                let mut ink = look(Button::Plain, p.header_bg, p);
                // Writes on a Production connection are the one state that must not be missed.
                if writes && place.production { ink = look(Button::Danger, p.header_bg, p); }
                if x + (label.width() as u16) <= end {
                    let from = x;
                    x = text(buf, x, area.y, end, &label, ink);
                    at.push((Rect { x: from, width: x - from, ..area }, Press::Sql(command)));
                }
            }
        }
        // In the middle of the window, or of the room left where the left side reaches past it.
        let width = end.saturating_sub(x + 4).min(46);
        if width >= 20 {
            let from = (area.x + (area.width - width) / 2).min(end.saturating_sub(width + 2)).max(x + 2);
            let field = Rect { x: from, width, ..area };
            let ink = style(p.dim, p.bg);
            fill(buf, field, ink);
            let key = Command::ShowCommands.key(true).unwrap_or_default();
            text(buf, from + 1, area.y, field.right(), &Icon::Search.label(nerd, if width < 34 { "Run a command" } else { "Search or run a command" }), ink);
            text(buf, field.right() - key.width() as u16 - 1, area.y, field.right(), key, ink);
            at.push((field, Press::Sql(Command::ShowCommands)));
        }
        self.bars_at.extend(at);
    }

    /// The Database panel's switch, what is being said, a run's progress, the caret's place or the keys of the grid and
    /// the panel, and the commands' key.
    pub(crate) fn draw_status(&mut self, buf: &mut Buffer, area: Rect, p: &Palette) {
        let base = style(p.fg, p.header_bg);
        fill(buf, area, base);
        if area.is_empty() { return; }
        let session = self.editor.session();
        let mut at = Vec::new();
        let mut from = area.x + 1;
        let command = Command::TogglePanel;
        let ready = self.sql.ready(&command, session).is_ok();
        if area.width >= 50 && let Some(cell) = frame::switches(buf, area, [("Database", self.sql.panel().shown, ready)], p).first() {
            at.push((*cell, Press::Sql(command)));
            from = cell.right() + 1;
        }
        let commands = [(Command::ShowCommands.key(true).unwrap_or_default(), if area.width >= 60 { "commands" } else { "" })];
        let cell = frame::keys(buf, area, &commands, p).first().copied().filter(|c| c.x >= from).unwrap_or_default();
        at.push((cell, Press::Sql(Command::ShowCommands)));
        let mut end = if cell.is_empty() { area.right() } else { cell.x.saturating_sub(3) }.max(from);
        // The caret's place while the keyboard is in the file; it keeps its cells while it changes.
        let area_now = self.sql.area();
        let (place, room) = self.editor.0.position();
        if area_now == Area::Editor && !place.is_empty() && end.saturating_sub(from) >= room + 16 {
            let x = end - room.max(place.width() as u16);
            text(buf, x, area.y, end, &place, base);
            at.push((Rect { x, width: place.width() as u16, ..area }, Press::Code(CommandId::GoToLine)));
            end = x - 3;
        }
        if let Some(running) = self.sql.running_status() {
            let label = fit(&running, end.saturating_sub(from));
            let x = end - label.width() as u16;
            text(buf, x, area.y, end, &label, base.add_modifier(Modifier::BOLD));
            end = x.saturating_sub(3).max(from);
        }
        if area.width >= 80 && let Some(agent) = self.sql.agent_connections(session) {
            let label = fit(&agent, end.saturating_sub(from) / 3);
            let x = end - label.width() as u16;
            text(buf, x, area.y, end, &label, base);
            at.push((Rect { x, width: label.width() as u16, ..area }, Press::Sql(Command::AgentConnections)));
            end = x.saturating_sub(3).max(from);
        }
        if let Some(about) = self.sql.agent_about() {
            // The × stays where its words are cut.
            let room = end.saturating_sub(from) / 2;
            let label = if about.width() > usize::from(room) { format!("{} ×", fit(about.trim_end_matches(" ×"), room.saturating_sub(2))) } else { about };
            let x = end.saturating_sub(label.width() as u16);
            text(buf, x, area.y, end, &label, base.add_modifier(Modifier::BOLD));
            at.push((Rect { x, width: label.width() as u16, ..area }, Press::Sql(Command::DropAbout)));
            end = x.saturating_sub(3).max(from);
        }
        if let Some(answer) = self.sql.answer_waiting() {
            let label = fit(&answer, end.saturating_sub(from) / 2);
            let x = end - label.width() as u16;
            text(buf, x, area.y, end, &label, base.fg(Color::from_u32(p.accent)).add_modifier(Modifier::BOLD));
            at.push((Rect { x, width: label.width() as u16, ..area }, Press::Sql(Command::ShowAnswer)));
            end = x.saturating_sub(3).max(from);
        }
        let message = session.status_message();
        let free = end.saturating_sub(from);
        let keys = self.area_keys();
        // What is said has the room the keys leave, and a third of it at least.
        let wanted = keys.iter().map(|(key, does)| (key.width() + does.width() + 4) as u16).sum::<u16>();
        let said = (message.width() as u16).min(if keys.is_empty() { free } else { free.saturating_sub(wanted + 3).max(free / 3) });
        if said >= 2 {
            text(buf, from, area.y, from + said, &fit(&message, said), base);
            at.push((Rect { x: from, width: said, ..area }, Press::Code(CommandId::StatusDetails)));
        }
        if !keys.is_empty() {
            let x = from + if said > 0 { said + 3 } else { 0 };
            frame::keys(buf, Rect { x, width: (end + 1).saturating_sub(x), ..area }, &keys, p);
        }
        self.bars_at.extend(at);
    }

    /// The keys of what has the keyboard. As the bar narrows the last two stay, then the first.
    fn area_keys(&self) -> Vec<(&'static str, &'static str)> {
        let session = self.editor.session();
        let shown = self.sql.results(session).and_then(|r| r.shown());
        if self.sql.dialog().is_some() { return Vec::new(); }
        if let Some(d) = self.sql.diagram() { return if d.finding { crate::diagram::FIND_KEYS } else { crate::diagram::KEYS }.to_vec(); }
        if self.sql.typing(session).is_some() { return vec![("Tab", "next column"), ("Enter", "keeps"), ("Esc", "drops")]; }
        if self.sql.filtering(session).is_some() { return vec![("Enter", "back to the rows")]; }
        if let (Area::Results, Some(b)) = (self.sql.area(), self.sql.board(session)) { return b.keys().to_vec(); }
        match self.sql.area() {
            Area::Editor if shown.is_some() => vec![("F6", "results")],
            Area::Editor => Vec::new(),
            Area::Panel => vec![("Enter", "opens"), ("Ctrl+F", "find"), ("F2", "edit"), ("Shift+F10", "menu"), ("Esc", "editor")],
            Area::Results if shown.is_some_and(|s| s.plot.is_some()) => vec![("Enter", "edit chart"), ("e", "export"), ("c", "table"), ("Esc", "editor")],
            Area::Results if shown.is_some_and(|s| s.edit.as_ref().is_some_and(|e| e.key.is_ok())) =>
                if shown.is_some_and(|s| s.edits.is_empty()) { vec![("Enter", "edit"), ("Ins", "add"), ("Del", "delete"), ("n", "NULL"), ("v", "value"), ("/", "filter"), ("s", "sort"), ("y", "copy"), ("D", "duplicate"), ("Shift+F10", "menu"), ("Esc", "editor")] }
                else { vec![("Enter", "edit"), ("Ctrl+S", "apply"), ("u", "revert"), ("P", "preview"), ("Ins", "add"), ("Del", "delete"), ("n", "NULL"), ("Shift+F10", "menu"), ("Esc", "editor")] },
            Area::Results => vec![("v", "value"), ("/", "filter"), ("s", "sort"), ("y", "copy"), ("e", "export"), ("c", "chart"), ("=", "by value"), ("F", "column"), ("Shift+F10", "menu"), ("Esc", "editor")],
        }
    }

    /// What Lenz Code's view of `area`'s size shows for Lenz SQL, and what a click on each of its buttons runs.
    pub(crate) fn parts(&self, area: Rect, p: &Palette) -> (Parts, Vec<Command>) {
        let session = self.editor.session();
        let mut parts = Parts::default();
        if self.starting() { parts.page = Some(self.start_page(area, p).0); }
        // A dashboard runs from its own heading.
        if session.state().active().is_none() || self.sql.board(session).is_some() { return (parts, Vec::new()); }
        let quiet = style(p.dim, p.header_bg);
        let ink = |ready: bool| style(if ready { p.fg } else { p.dim }, p.header_bg);
        let ready = |c: &Command| self.sql.ready(c, session).is_ok();
        let mut commands = Vec::new();
        let mut put = |label: String, look: Style, command: Command| { parts.tools.push((label, look)); commands.push(command); };
        let wide = area.width >= 70;
        if ready(&Command::Stop) { put(" Stop ".into(), look(Button::Danger, p.header_bg, p), Command::Stop); }
        if wide { put(" Run File ".into(), ink(ready(&Command::RunFile)), Command::RunFile); }
        put(" ▶ Run ".into(), look(if ready(&Command::Run) { Button::Main } else { Button::Off }, p.header_bg, p), Command::Run);
        if wide { put(Command::Run.key(true).unwrap_or_default().into(), quiet, Command::Run); }
        (parts, commands)
    }

    /// The start screen shows: no connection yet, and no file.
    pub(crate) fn starting(&self) -> bool { self.sql.connections().is_empty() && self.editor.session().state().active().is_none() }

    /// The start screen has the keyboard: nothing is open over it.
    fn start_live(&self) -> bool { self.starting() && !self.editor.session().state().terminal().focused() && self.sql.dialog().is_none() && !self.editor.0.modal() && self.sql.area() == Area::Editor }

    /// The start screen on a page of `area`'s size, and its rows there.
    fn start_page(&self, area: Rect, p: &Palette) -> (Buffer, Vec<Rect>) {
        let page = Rect::new(0, 0, area.width, area.height);
        let mut buf = Buffer::empty(page);
        let base = style(p.fg, p.bg);
        fill(&mut buf, page, base);
        let dim = style(p.dim, p.bg);
        let width = page.width.saturating_sub(2).min(70);
        let x = (page.width - width) / 2;
        let rows = START_ROWS as u16;
        // A low window keeps the rows and drops the words over them.
        let head = if page.height >= rows + 5 { 4 } else { 0 };
        let y = page.height.saturating_sub(head + rows) / 4;
        if head > 0 {
            text(&mut buf, x + 3, y, x + width, sql_core::START.0, base.add_modifier(Modifier::BOLD));
            text(&mut buf, x + 3, y + 1, x + width, &fit(sql_core::START.1, width.saturating_sub(4)), dim);
        }
        let nerd = self.editor.0.nerd_icons();
        let names = Kind::ALL.iter().map(|k| k.label().width()).max().unwrap_or(0) as u16;
        let first = (self.start_at + 1).saturating_sub(usize::from(page.height.saturating_sub(head)));
        let mut at = vec![Rect::default(); START_ROWS];
        for (i, cell) in at.iter_mut().enumerate().skip(first) {
            // A file apart from the databases.
            let line = y + head + (i - first) as u16 + u16::from(i == START_ROWS - 1 && page.height > y + head + rows);
            if line >= page.height { break; }
            *cell = Rect { x, y: line, width, height: 1 };
            let on = i == self.start_at;
            let row = if on { frame::on(p) } else { base };
            fill(&mut buf, *cell, row);
            if on { frame::mark(&mut buf, x, line, p); }
            let dim = row.fg(frame::color(p.dim));
            let (glyph, label, about) = match Kind::ALL.get(i) {
                Some(k) => (if k.file() { '\u{f1c0}' } else { '\u{f233}' }, k.label(), k.description()),
                None => ('\u{f15b}', "Open a .sql file", "Ctrl+O"),
            };
            let mut at = cell.x + 3;
            if nerd { at = text(&mut buf, at, line, cell.right(), &glyph.to_string(), row.fg(frame::color(p.readable_on(p.accent, p.bg)))) + 2; }
            let end = text(&mut buf, at, line, cell.right(), label, row);
            let key = if on { "Enter " } else { "" };
            let about_x = if i < Kind::ALL.len() { at + names + 3 } else { end + 3 };
            let about_end = cell.right().saturating_sub(key.width() as u16 + 1);
            if about_x < about_end { text(&mut buf, about_x, line, about_end, &fit(about, about_end - about_x), dim); }
            if cell.width >= 40 { text(&mut buf, cell.right() - key.width() as u16, line, cell.right(), key, dim); }
        }
        (buf, at)
    }

    /// A choice of the start screen: a new connection of its kind, or a file.
    fn start_run(&mut self, i: usize) {
        self.start_at = i;
        match Kind::ALL.get(i) {
            Some(kind) => { self.command(Command::AddConnection); self.command(Command::FormKind(*kind)); }
            None => self.editor.0.run(CommandId::Open),
        }
    }

    /// The start screen's keys: Up and Down choose, Enter opens. Returns whether the key was its.
    pub(crate) fn start_key(&mut self, key: KeyEvent) -> bool {
        if !self.start_live() || !key.modifiers.difference(KeyModifiers::SHIFT).is_empty() { return false; }
        match key.code {
            KeyCode::Up => self.start_at = self.start_at.saturating_sub(1),
            KeyCode::Down => self.start_at = (self.start_at + 1).min(START_ROWS - 1),
            KeyCode::Enter => self.start_run(self.start_at),
            _ => return false,
        }
        true
    }

    /// The pointer over the frame: a press on one of its cells. Returns whether it was the frame's.
    pub(crate) fn bars_mouse(&mut self, mouse: MouseEvent) -> bool {
        if self.sql.dialog().is_some() || mouse.kind != MouseEventKind::Down(MouseButton::Left) { return false; }
        let Some((_, press)) = self.bars_at.iter().find(|(r, _)| r.contains((mouse.column, mouse.row).into())).cloned() else {
            return self.rows_at.contains(&mouse.row);
        };
        match press {
            Press::Sql(command) => self.command(command),
            Press::Code(id) => self.editor.0.run(id),
            Press::Menu => self.editor.0.open_menu(),
            Press::Help => self.editor.0.open_help(),
            Press::Start(i) => self.start_run(i),
        }
        true
    }

    /// Where the start screen's rows are, for clicks, with the view at `code`.
    pub(crate) fn place_start(&mut self, code: Rect, p: &Palette) {
        if !self.start_live() { return; }
        let rows = self.start_page(code, p).1;
        self.bars_at.extend(rows.into_iter().enumerate().filter(|(_, r)| !r.is_empty()).map(|(i, r)| (Rect { x: r.x + code.x, y: r.y + code.y, ..r }, Press::Start(i))));
    }

    /// Under a dialog of Lenz Code's, the rest of the window is as dark as its page.
    pub(crate) fn dim_around(&self, buf: &mut Buffer, code: Rect, own: Rect, p: &Palette) {
        if !self.editor.0.dims() { return; }
        let full = buf.area;
        frame::dim(buf, Rect { height: code.y - full.y, ..full }, p);
        frame::dim(buf, Rect { y: code.bottom(), height: full.bottom() - code.bottom(), ..full }, p);
        frame::dim(buf, Rect { x: code.right(), width: full.right() - code.right(), ..code }, p);
        frame::dim(buf, own, p);
    }
}

/// A list's group: its name, then a thin rule to `width`.
pub(crate) fn rule(name: &str, width: usize, p: &Palette) -> ratatui::text::Line<'static> {
    use ratatui::text::{Line, Span};
    let dim = style(p.dim, p.status_bg);
    let name = if name.is_empty() { String::new() } else { format!("{} ", fit(name, width as u16)) };
    let rest = width.saturating_sub(name.width());
    Line::from(vec![Span::styled(name, dim), Span::styled("─".repeat(rest), dim.fg(frame::color(blend(p.dim, p.status_bg, 40))))])
}

/// `rows` of a popup's text in `inner` as its current ones: filled from edge to edge, the bar at their left.
pub(crate) fn current(buf: &mut Buffer, inner: Rect, rows: std::ops::Range<usize>, p: &Palette) {
    let pad = u16::from(inner.x > buf.area.x);
    for n in rows.start..rows.end.min(usize::from(inner.height)) {
        let y = inner.y + n as u16;
        let bg = frame::on(p).bg.unwrap_or(Color::Reset);
        buf.set_style(Rect { x: inner.x - pad, y, width: inner.width + 2 * pad, height: 1 }.intersection(buf.area), Style::default().bg(bg));
        frame::mark(buf, inner.x - pad, y, p);
    }
}
