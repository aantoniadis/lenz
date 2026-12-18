//! The Sketch panel at the bottom and the Case picker: the core's Sketch ([`code_core::agent::sketch`]) drawn in
//! cells. The panel shows the Case, how each run went, the fade legend, then the Sketch's lines with their values
//! and Origins; a Compare shows both Cases side by side, or unified (`-` and `+`) where the panel is narrow. The
//! picker lists the proposed Cases and a typed one. Keys, clicks and the wheel go through the core's Sketch commands;
//! the adapter keeps only scroll and focus.
use super::*;
use code_core::agent::sketch::{Cell, Part, Picker, SketchView, FADE_LEGEND};
use code_core::session::{PickerCommand, SketchCommand};
use crate::app::{core_key, key_press};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// The narrowest list that shows a Compare side by side; narrower ones show it unified.
const SIDE_BY_SIDE: u16 = 72;

/// The rows above the list: the header, one status line per Case and, once a Sketch is shown, the fade legend.
fn head(view: &SketchView) -> u16 {
    let legend = view.runs.first().is_some_and(|r| r.sketch.is_some());
    1 + view.runs.len() as u16 + u16::from(legend)
}

/// A part's foreground: the code, its value (accent; a value that differs from the other Case's in the modified
/// color), and dim Origins and marks. A stale line is dim throughout.
fn part_fg(part: Part, stale: bool, p: &Palette) -> u32 {
    match part {
        _ if stale => p.dim,
        Part::Text => p.fg,
        Part::Value => p.accent,
        Part::Changed => p.edge[2],
        Part::Dim => p.dim,
    }
}

/// Draws `parts` from `x` on row `y` within `right`.
fn parts_at(buf: &mut Buffer, (x, y, right): (u16, u16, u16), parts: &[(String, Part)], stale: bool, bg: u32, p: &Palette) {
    let mut x = x;
    for (text, part) in parts {
        if x >= right { break; }
        let width = (text.width() as u16).min(right - x);
        line(buf, Rect::new(x, y, width, 1), text, style(part_fg(*part, stale, p), bg));
        x = x.saturating_add(width);
    }
}

impl App {
    /// Rows the list shows at once, as last drawn.
    fn sketch_page(&self) -> usize { (self.layout.sketch_list.height as usize).max(1) }

    /// Selects the cell of list row `index` (clamped): its left cell, or the right one when `right` and it has one.
    fn sketch_select(&mut self, index: impl FnOnce(usize, usize) -> usize, right: Option<bool>) {
        let Some(view) = self.session.state().sketch() else { return };
        let rows = view.list();
        if rows.is_empty() { return; }
        let at = view.selected_row(&rows).unwrap_or(0);
        let to = index(at, rows.len()).min(rows.len() - 1);
        let Some(row) = rows.get(to) else { return };
        // Left/Right pick a side; Up/Down keep the side the selection is on where the row has it.
        let side = right.unwrap_or_else(|| view.selected.is_some_and(|(run, _)| run == 1));
        let cell = if side { row.right.as_ref().or(row.left.as_ref()) } else { row.left.as_ref().or(row.right.as_ref()) };
        if let Some(Cell { run, line, .. }) = cell { self.dispatch(Command::Sketch(SketchCommand::Select { run: *run, line: *line })); }
    }

    /// A key while the Sketch list has focus. `false` passes it on: it leaves the panel.
    pub(crate) fn sketch_key(&mut self, key: KeyEvent) -> bool {
        if key_press(key).and_then(|press| self.session.key_command(&press)) == Some(CommandId::FindAction) {
            self.sketch_focus = false;
            return false;
        }
        let page = self.sketch_page();
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        let comparing = self.session.state().sketch().is_some_and(|v| v.runs.len() > 1);
        let another = self.session.state().sketch().map_or(CommandId::SketchCase, |v| v.scope.command());
        match key.code {
            KeyCode::Esc => self.run(CommandId::CloseSketch),
            KeyCode::Up => self.sketch_select(|at, _| at.saturating_sub(1), None),
            KeyCode::Down => self.sketch_select(|at, _| at + 1, None),
            KeyCode::PageUp => self.sketch_select(|at, _| at.saturating_sub(page), None),
            KeyCode::PageDown => self.sketch_select(|at, _| at + page, None),
            KeyCode::Home => self.sketch_select(|_, _| 0, None),
            KeyCode::End => self.sketch_select(|_, len| len - 1, None),
            KeyCode::Enter => self.sketch_select(|at, _| at, None),
            KeyCode::Left => self.sketch_select(|at, _| at, Some(false)),
            KeyCode::Right => self.sketch_select(|at, _| at, Some(true)),
            KeyCode::Char('c') if plain => self.run(if comparing { CommandId::SketchEndCompare } else { CommandId::SketchCompare }),
            KeyCode::Char('n') if plain => self.run(another),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::F(10) => {
                self.sketch_focus = false;
                return false;
            }
            _ => {}
        }
        true
    }

    /// A pointer event over the Sketch panel: a control runs, a line is selected (in a Compare, on the side
    /// clicked), the wheel scrolls.
    pub(crate) fn sketch_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        let list = self.layout.sketch_list;
        let rows = self.session.state().sketch().map_or(0, |v| v.list().len());
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.sketch_focus = true;
                self.lineage_focus = false;
                self.log_focus = false;
                if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
                if let Some((id, _)) = self.layout.controls.iter().find(|(_, rect)| rect.contains(point)) { return self.run(*id); }
                if list.contains(point) {
                    let index = self.sketch_scroll + usize::from(event.row - list.y);
                    let right = self.layout.sketch_divider.map(|x| event.column > x);
                    if index < rows { self.sketch_select(|_, _| index, Some(right.unwrap_or(false))); }
                }
            }
            MouseEventKind::ScrollUp => self.sketch_scroll = self.sketch_scroll.saturating_sub(3),
            MouseEventKind::ScrollDown => self.sketch_scroll = (self.sketch_scroll + 3).min(rows.saturating_sub(list.height as usize)),
            _ => {}
        }
    }

    pub(super) fn draw_sketch(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, body: &mut Rect, p: &Palette) {
        geometry.sketch_divider = None;
        let Some(view) = self.session.state().sketch() else {
            self.sketch_focus = false;
            self.sketch_seen = None;
            return;
        };
        let height = (body.height * 2 / 5).min(16);
        let area = Rect::new(body.x, body.bottom().saturating_sub(height), body.width, height);
        body.height = body.height.saturating_sub(height);
        geometry.sketch = area;
        if area.is_empty() { return; }
        let buf = frame.buffer_mut();
        fill(buf, area, style(p.fg, p.sidebar_bg));
        // The header: the Case, then the controls from the right, as many as fit.
        let mut x = area.right();
        for (id, label) in view.controls() {
            let width = label.width() as u16 + 2;
            if x.saturating_sub(area.x) < width + 8 { break; }
            x -= width;
            let rect = Rect::new(x, area.y, width, 1);
            let fg = if self.session.disabled(id).is_some() { p.dim } else { p.accent };
            line(buf, rect, &format!(" {label} "), style(fg, p.header_bg));
            geometry.controls.push((id, rect));
        }
        let focus = if self.sketch_focus { p.accent } else { p.fg };
        line(buf, Rect::new(area.x, area.y, x - area.x, 1), &format!(" {}", view.title()), style(focus, p.header_bg));
        // One status line per Case, then the fade legend once a Sketch is shown.
        let mut y = area.y + 1;
        for (text, failed) in view.status_lines() {
            if y >= area.bottom() { break; }
            line(buf, Rect::new(area.x + 1, y, area.width.saturating_sub(2), 1), &text, style(if failed { p.error } else { p.dim }, p.sidebar_bg));
            y += 1;
        }
        if view.runs.first().is_some_and(|r| r.sketch.is_some()) && y < area.bottom() {
            line(buf, Rect::new(area.x + 1, y, area.width.saturating_sub(2), 1), FADE_LEGEND, style(p.dim, p.sidebar_bg));
        }
        let top = area.y.saturating_add(head(view)).min(area.bottom());
        let list = Rect::new(area.x, top, area.width, area.bottom() - top);
        geometry.sketch_list = list;
        let visible = list.height as usize;
        let log = view.log();
        if !log.is_empty() {
            // No Sketch yet: the run's latest progress lines and how it ended.
            for (i, text) in log.iter().skip(log.len().saturating_sub(visible)).enumerate() {
                line(buf, Rect::new(list.x + 1, list.y + i as u16, list.width.saturating_sub(2), 1), text, style(p.dim, p.sidebar_bg));
            }
            self.sketch_scroll = 0;
            return;
        }
        let rows = view.list();
        // Follow the selection when it changed (a click, a key, a new Case), else keep the user's scroll.
        let selected = view.selected_row(&rows);
        let seen = (view.selected, view.runs.len());
        if self.sketch_seen != Some(seen) {
            self.sketch_seen = Some(seen);
            if let Some(at) = selected {
                if at < self.sketch_scroll { self.sketch_scroll = at; }
                if visible > 0 && at >= self.sketch_scroll + visible { self.sketch_scroll = at + 1 - visible; }
            }
        }
        self.sketch_scroll = self.sketch_scroll.min(rows.len().saturating_sub(visible));
        let side_by_side = rows.iter().any(|r| r.compare) && list.width >= SIDE_BY_SIDE;
        let half = list.width / 2;
        if side_by_side { geometry.sketch_divider = Some(list.x + half); }
        for (i, row) in rows.iter().enumerate().skip(self.sketch_scroll).take(visible) {
            let y = list.y + (i - self.sketch_scroll) as u16;
            let chosen = selected == Some(i);
            let selected_bg = if self.sketch_focus { p.selected_bg } else { p.fold_bg };
            // A line only the first Case has reads as deleted, one only the second has as inserted, as in a diff.
            let bg = |cell: Option<&Cell>| match (row.compare, row.left.is_some(), row.right.is_some()) {
                _ if chosen && cell.is_some_and(|c| Some((c.run, c.line)) == view.selected) => selected_bg,
                (true, true, false) => p.block[1],
                (true, false, true) => p.block[0],
                _ if chosen && !side_by_side => selected_bg,
                _ => p.sidebar_bg,
            };
            if side_by_side {
                draw_side(buf, Rect::new(list.x, y, half, 1), row.left.as_ref(), row.differs, bg(row.left.as_ref()), p);
                let divider = Rect::new(list.x + half, y, 1, 1);
                line(buf, divider, "│", style(p.border, p.sidebar_bg));
                draw_side(buf, Rect::new(list.x + half + 1, y, list.width.saturating_sub(half + 1), 1), row.right.as_ref(), row.differs, bg(row.right.as_ref()), p);
            } else {
                let rect = Rect::new(list.x, y, list.width, 1);
                let bg = bg(row.first());
                fill(buf, rect, style(p.fg, bg));
                let stale = row.first().is_some_and(|c| c.stale);
                parts_at(buf, (list.x, y, list.right()), &row.unified(), stale, bg, p);
            }
        }
    }

    /// Opens what the Case picker's row `index` holds (`None`: the typed Case's row); a click on the selected row
    /// asks it, as a double click does in the GUI.
    fn picker_click(&mut self, index: Option<usize>) {
        let Some(picker) = self.session.state().case_picker() else { return };
        let row = index.unwrap_or_else(|| picker.typed_row());
        let again = picker.selected == row;
        self.picker_command(PickerCommand::Row(row));
        if again && index.is_some() { self.picker_command(PickerCommand::Choose); }
    }

    fn picker_command(&mut self, command: PickerCommand) {
        self.dispatch(Command::Sketch(SketchCommand::Picker(command)));
        self.sync_picker();
    }

    /// The core closed the picker (a Case asked, Escape): so does the modal, and the Sketch panel takes the keys.
    fn sync_picker(&mut self) {
        if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::CasePicker) && self.session.state().case_picker().is_none() {
            self.modal = None;
            if self.session.state().sketch().is_some() {
                self.sketch_focus = true;
                self.lineage_focus = false;
                self.log_focus = false;
            }
        }
    }

    /// The picker's keys, mapped by the core. A terminal's paste arrives as [`Self::picker_paste`].
    pub(crate) fn picker_key(&mut self, key: KeyEvent) {
        if self.session.state().case_picker().is_none() { self.modal = None; return; }
        let Some(Some(command)) = core_key(key, |press| self.session.case_picker_key(press)) else { return };
        if command == Command::Sketch(SketchCommand::Picker(PickerCommand::Edit(lenz_content::field_edit::Command::Paste))) { return; }
        self.dispatch(command);
        self.sync_picker();
    }

    pub(crate) fn picker_paste(&mut self, text: &str) {
        self.picker_command(PickerCommand::Edit(lenz_content::field_edit::Command::Insert(text.to_owned())));
    }

    /// A click runs a button or picks a row; the wheel scrolls the proposals. Clicks outside keep the picker.
    pub(crate) fn picker_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let count = self.session.state().case_picker().map_or(0, |p| p.proposals.len());
                let shown = self.layout.picker_rows.iter().filter(|(_, i)| i.is_some()).count();
                if let Some(m) = self.modal.as_mut() {
                    m.top = if event.kind == MouseEventKind::ScrollDown { m.top.saturating_add(3) } else { m.top.saturating_sub(3) }.min(count.saturating_sub(shown));
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((_, command)) = self.layout.picker_buttons.iter().find(|(r, _)| r.contains(point)).cloned() { return self.picker_command(command); }
                if let Some(&(_, index)) = self.layout.picker_rows.iter().find(|(r, _)| r.contains(point)) { self.picker_click(index); }
            }
            _ => {}
        }
    }

    pub(super) fn draw_picker(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        geometry.picker_rows.clear();
        geometry.picker_buttons.clear();
        let Some(picker) = self.session.state().case_picker() else { return };
        let screen = frame.area();
        let width = screen.width.saturating_sub(2).min(72);
        // Title border, heading, proposals, the typed Case, the keys, the buttons, bottom border.
        let wanted = 2 + 1 + picker.proposals.len() + 1 + 1 + 1;
        let area = centered(screen, width, (wanted.min(u16::MAX as usize) as u16).min(screen.height.saturating_sub(2)));
        geometry.modal = area;
        if area.is_empty() { return; }
        frame.render_widget(Clear, area);
        frame.render_widget(Block::default().borders(Borders::ALL).border_type(BorderType::Rounded)
            .border_style(Style::default().fg(color(p.border))).title(format!(" {} ", picker.title()))
            .title_style(Style::default().fg(color(p.fg)).add_modifier(Modifier::BOLD)).style(style(p.fg, p.status_bg)), area);
        let content = inner(area);
        if content.is_empty() { return; }
        let buf = frame.buffer_mut();
        let mut y = content.y;
        line(buf, Rect::new(content.x, y, content.width, 1), &code_core::chrome::ellipsize(&picker.heading(), content.width as usize), style(p.dim, p.status_bg));
        y += 1;
        // The footer: keys (when there is room for a proposal besides), then the buttons.
        let keys = content.height >= 6;
        let footer = 1 + u16::from(keys);
        let room = content.bottom().saturating_sub(y).saturating_sub(footer);
        // The typed Case's row takes one line; the proposals scroll in the rest.
        let shown = usize::from(room.saturating_sub(1)).min(picker.proposals.len());
        let Some(modal) = self.modal.as_mut() else { return };
        let max = picker.proposals.len().saturating_sub(shown);
        if picker.selected < picker.typed_row() {
            if picker.selected < modal.top { modal.top = picker.selected; }
            if shown > 0 && picker.selected >= modal.top + shown { modal.top = picker.selected + 1 - shown; }
        }
        modal.top = modal.top.min(max);
        let top = modal.top;
        for (i, label) in picker.rows().iter().enumerate().skip(top).take(shown) {
            let rect = Rect::new(content.x, y, content.width, 1);
            let bg = if picker.selected == i { p.selected_bg } else { p.status_bg };
            fill(buf, rect, style(p.fg, bg));
            line(buf, rect, &code_core::chrome::ellipsize(&format!(" {label}"), rect.width as usize), style(p.fg, bg));
            geometry.picker_rows.push((rect, Some(i)));
            y += 1;
        }
        if room > 0 && y < content.bottom() {
            let rect = Rect::new(content.x, y, content.width, 1);
            let typed = picker.selected == picker.typed_row();
            let bg = if typed { p.selected_bg } else { p.status_bg };
            fill(buf, rect, style(p.fg, bg));
            let label = format!(" {}", picker.typed_label());
            let lw = (label.width() as u16).min(rect.width / 2);
            line(buf, Rect::new(rect.x, y, lw, 1), &label, style(p.dim, bg));
            let field = Rect::new(rect.x + lw, y, rect.width.saturating_sub(lw + 1), 1);
            if typed {
                fill(buf, field, style(p.fg, p.bg));
                lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: &picker.typed, cursor: picker.cursor, area: field, active: true },
                    style(p.fg, p.bg).add_modifier(Modifier::UNDERLINED), style(p.fg, p.selected_bg));
            } else {
                let (text, fg) = if picker.typed.is_empty() { ("subject = value", p.dim) } else { (picker.typed.as_str(), p.fg) };
                line(buf, field, text, style(fg, bg));
            }
            geometry.picker_rows.push((rect, None));
        }
        let buf = frame.buffer_mut();
        let mut y = content.bottom().saturating_sub(footer);
        if keys && y < content.bottom() {
            line(buf, Rect::new(content.x, y, content.width, 1), &code_core::chrome::ellipsize(Picker::KEYS, content.width as usize), style(p.dim, p.status_bg));
            y += 1;
        }
        if y < content.bottom() {
            let (label, enabled) = picker.choose();
            let mut x = content.x;
            for (label, command, enabled) in [(label, PickerCommand::Choose, enabled.is_ok()), ("Cancel", PickerCommand::Dismiss, true)] {
                let text = format!("[{label}]");
                let w = (text.width() as u16).min(content.right().saturating_sub(x));
                if w == 0 { break; }
                let rect = Rect::new(x, y, w, 1);
                line(buf, rect, &text, if enabled { style(p.fg, p.selected_bg) } else { style(p.dim, p.status_bg) });
                geometry.picker_buttons.push((rect, command));
                x = x.saturating_add(w + 1);
            }
        }
    }
}

/// One side of a Compare row: its parts in its column, or nothing on the side that lacks the line.
fn draw_side(buf: &mut Buffer, rect: Rect, cell: Option<&Cell>, differs: bool, bg: u32, p: &Palette) {
    fill(buf, rect, style(p.fg, bg));
    let Some(cell) = cell else { return };
    parts_at(buf, (rect.x, rect.y, rect.right()), &cell.parts(differs), cell.stale, bg, p);
}
