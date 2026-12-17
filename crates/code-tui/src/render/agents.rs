//! The AI Agents dialog in cells: the core's sheet ([`code_core::chrome::agents::sheet`]) drawn, and its keys, clicks
//! and wheel sent back as core commands. Pages, fields, validation and file writes are the core's.
use super::*;
use code_core::chrome::agents::{self as shared, Entry, Tone};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

impl App {
    /// Opens the dialog: the core reads `agents.toml`; `None` when it could not open.
    pub(crate) fn open_agents(&mut self) -> Option<Prompt> {
        self.dispatch(Command::OpenAgents);
        self.session.state().agents().map(|_| Prompt::Agents)
    }

    /// The core closed the dialog (Close, Escape from its list): so does the modal.
    fn sync_agents(&mut self) {
        if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::Agents) && self.session.state().agents().is_none() { self.modal = None; }
    }

    fn agents_command(&mut self, command: shared::Command) {
        self.dispatch(Command::Agents(command));
        self.sync_agents();
    }

    /// The dialog's keys, mapped by the core. A terminal's paste arrives as [`Self::agents_paste`].
    pub(crate) fn agents_key(&mut self, key: KeyEvent) {
        if self.session.state().agents().is_none() { self.modal = None; return; }
        let text = if let KeyCode::Char(c) = key.code { c.to_string() } else { String::new() };
        let function;
        let name = match key.code {
            KeyCode::Enter => "enter",
            KeyCode::Esc => "escape",
            KeyCode::Tab | KeyCode::BackTab => "tab",
            KeyCode::Up => "up",
            KeyCode::Down => "down",
            KeyCode::Left => "left",
            KeyCode::Right => "right",
            KeyCode::Home => "home",
            KeyCode::End => "end",
            KeyCode::PageUp => "pageup",
            KeyCode::PageDown => "pagedown",
            KeyCode::Backspace => "backspace",
            KeyCode::Delete => "delete",
            KeyCode::Char(' ') => "space",
            KeyCode::Char(_) => text.as_str(),
            KeyCode::F(n) => { function = format!("f{n}"); function.as_str() }
            _ => return,
        };
        let lowered = name.to_ascii_lowercase();
        let press = lenz_content::field_edit::Key {
            name: &lowered,
            text: (!text.is_empty()).then_some(text.as_str()),
            control: key.modifiers.contains(KeyModifiers::CONTROL),
            command: key.modifiers.contains(KeyModifiers::SUPER),
            alt: key.modifiers.contains(KeyModifiers::ALT),
            shift: key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab,
        };
        let Some(command) = self.session.agents_key(&press) else { return };
        // The terminal pastes as an event of its own; a paste key has nothing to read here.
        if command == Command::AgentsEdit(lenz_content::field_edit::Command::Paste) { return; }
        self.dispatch(command);
        self.sync_agents();
    }

    pub(crate) fn agents_paste(&mut self, text: &str) {
        self.dispatch(Command::AgentsEdit(lenz_content::field_edit::Command::Insert(text.to_owned())));
    }

    /// A click runs a button (a disabled one says why) or selects a line; a click on the selected Agent or option
    /// opens it, as a double click does in the GUI. The wheel scrolls. Clicks outside keep the dialog.
    pub(crate) fn agents_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let max = self.layout.agents_max_scroll;
                if let Some(m) = self.modal.as_mut() {
                    m.top = if event.kind == MouseEventKind::ScrollDown { m.top.saturating_add(3) } else { m.top.saturating_sub(3) }.min(max);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(sheet) = self.session.state().agents_sheet() else { return };
                if let Some(&(_, i)) = self.layout.agents_buttons.iter().find(|(r, _)| r.contains(point)) {
                    if let Some(button) = sheet.buttons.get(i) { self.agents_command(button.command.clone()); }
                    return;
                }
                let Some(&(_, i)) = self.layout.agents_lines.iter().find(|(r, _)| r.contains(point)) else { return };
                let Some(line) = sheet.lines.get(i) else { return };
                let again = line.selected;
                if let Some(command) = line.target.command() { self.agents_command(command); }
                if again && let Some(command) = line.target.open() { self.agents_command(command); }
            }
            _ => {}
        }
    }

    pub(super) fn draw_agents(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        geometry.agents_lines.clear();
        geometry.agents_buttons.clear();
        let state = self.session.state();
        let Some(sheet) = state.agents_sheet() else { return };
        let field = state.agents().and_then(|d| shared::field_view(d, state.agents_cursor()));
        let screen = frame.area();
        let width = screen.width.saturating_sub(2).min(96);
        let cols = width.saturating_sub(4).max(1) as usize;
        let notice: Vec<(String, bool)> = sheet.notice.iter().flat_map(|(text, error)| wrap_text(text, cols).into_iter().map(move |l| (l, *error))).collect();
        // Buttons flow into rows that fit the dialog's width.
        let mut rows: Vec<Vec<(usize, u16)>> = vec![Vec::new()];
        let mut used = 0u16;
        for (i, b) in sheet.buttons.iter().enumerate() {
            let bw = (b.label.width() as u16 + 2).min(cols as u16);
            if used > 0 && used + bw > cols as u16 && rows.last().is_some_and(|r| !r.is_empty()) { rows.push(Vec::new()); used = 0; }
            if let Some(row) = rows.last_mut() { row.push((i, bw)); }
            used = used.saturating_add(bw + 1);
        }
        let compact = screen.height < 14;
        let keys_h = u16::from(!compact);
        let wanted = 2 + notice.len() + sheet.lines.len().max(1) + usize::from(keys_h) + rows.len();
        let area = centered(screen, width, (wanted.min(u16::MAX as usize) as u16).min(screen.height.saturating_sub(2)));
        geometry.modal = area;
        if area.is_empty() { return; }
        frame.render_widget(Clear, area);
        frame.render_widget(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded)
            .border_style(Style::default().fg(color(p.border))).title(format!(" {} ", sheet.title))
            .title_style(Style::default().fg(color(p.fg)).add_modifier(Modifier::BOLD)).style(style(p.fg, p.status_bg)), area);
        let content = inner(area);
        if content.is_empty() { return; }
        let mut y = content.y;
        for (text, error) in &notice {
            if y >= content.bottom() { break; }
            line(frame.buffer_mut(), Rect::new(content.x, y, content.width, 1), text, style(if *error { p.error } else { p.dim }, p.status_bg));
            y += 1;
        }
        let footer = keys_h + rows.len() as u16;
        let body_h = content.bottom().saturating_sub(y).saturating_sub(footer);
        let visible = usize::from(body_h).min(sheet.lines.len());
        let max_scroll = sheet.lines.len().saturating_sub(visible);
        geometry.agents_max_scroll = max_scroll;
        let Some(modal) = self.modal.as_mut() else { return };
        // A newly selected or focused line scrolls into view; the wheel moves freely otherwise.
        let focus = sheet.focus.map_or(0, |f| f + 1);
        if focus != modal.at {
            modal.at = focus;
            if let Some(f) = sheet.focus {
                if f < modal.top { modal.top = f; } else if f >= modal.top + visible.max(1) { modal.top = f + 1 - visible.max(1); }
            }
        }
        modal.top = modal.top.min(max_scroll);
        let top = modal.top;
        let widest = sheet.lines.iter().map(|l| l.label.width()).max().unwrap_or(0);
        let label_cols = if cols >= 48 && widest > 0 { (widest + 2).min(cols / 3) as u16 } else { 0 };
        for (row, (i, l)) in sheet.lines.iter().enumerate().skip(top).take(visible).enumerate() {
            let rect = Rect::new(content.x, y + row as u16, content.width, 1);
            geometry.agents_lines.push((rect, i));
            let bg = if l.selected { p.selected_bg } else { p.status_bg };
            fill(frame.buffer_mut(), rect, style(p.fg, bg));
            let fg = match l.tone { Tone::Normal | Tone::Heading => p.fg, Tone::Dim => p.dim, Tone::Error => p.error };
            let mut value_style = style(fg, bg);
            if l.tone == Tone::Heading { value_style = value_style.add_modifier(Modifier::BOLD); }
            let editing = l.selected && matches!(l.entry, Entry::Text | Entry::Secret) && field.is_some();
            let value_rect = if label_cols == 0 || l.label.is_empty() {
                if !l.label.is_empty() {
                    let prefix = format!("{}: ", l.label);
                    let w = (prefix.width() as u16).min(rect.width / 2);
                    line(frame.buffer_mut(), Rect::new(rect.x, rect.y, w, 1), &code_core::chrome::ellipsize(&prefix, w as usize), style(p.dim, bg));
                    Rect::new(rect.x + w, rect.y, rect.width.saturating_sub(w), 1)
                } else { rect }
            } else {
                let w = label_cols.min(rect.width);
                line(frame.buffer_mut(), Rect::new(rect.x, rect.y, w, 1), &code_core::chrome::ellipsize(&l.label, w.saturating_sub(1) as usize),
                    style(if l.entry == Entry::None { p.fg } else { p.dim }, bg));
                Rect::new(rect.x + w, rect.y, rect.width.saturating_sub(w), 1)
            };
            if editing && let Some((text, cursor)) = &field {
                fill(frame.buffer_mut(), value_rect, style(p.fg, p.bg));
                lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text, cursor: *cursor, area: value_rect, active: true },
                    style(p.fg, p.bg).add_modifier(Modifier::UNDERLINED), style(p.fg, p.selected_bg));
            } else {
                line(frame.buffer_mut(), value_rect, &code_core::chrome::ellipsize(&l.value, value_rect.width as usize), value_style);
            }
        }
        let mut y = content.bottom().saturating_sub(footer);
        if keys_h > 0 && y < content.bottom() {
            line(frame.buffer_mut(), Rect::new(content.x, y, content.width, 1), &code_core::chrome::ellipsize(sheet.keys, content.width as usize), style(p.dim, p.status_bg));
            y += 1;
        }
        for row in &rows {
            if y >= content.bottom() { break; }
            let mut x = content.x;
            for &(i, bw) in row {
                let Some(button) = sheet.buttons.get(i) else { continue };
                let w = bw.min(content.right().saturating_sub(x));
                if w == 0 { break; }
                let rect = Rect::new(x, y, w, 1);
                let enabled = button.enabled.is_ok();
                let st = if enabled { style(p.fg, p.selected_bg) } else { style(p.dim, p.status_bg) };
                line(frame.buffer_mut(), rect, &code_core::chrome::ellipsize(&format!("[{}]", button.label), w as usize), st);
                geometry.agents_buttons.push((rect, i));
                x = x.saturating_add(w + 1);
            }
            y += 1;
        }
    }
}
