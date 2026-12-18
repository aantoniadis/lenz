//! The Sketch panel at the bottom and the Case picker: the core's Sketch ([`code_core::agent::sketch`]) drawn in
//! cells. The panel shows the unit's Cases as chips, the original beside the Sketch (its lines that cannot run marked
//! and dim, those the picked line came from lit), or a Compare's two Cases; narrow ones show the Sketch alone and a
//! Compare unified (`-` and `+`). `Other…` opens the picker, which lists the proposed Cases and a typed one. Which
//! rows and columns things take ([`code_core::agent::sketch::panel`]) and what the keys do come from the core; the
//! adapter keeps only scroll and focus.
use super::*;
use code_core::agent::chat::rows::{legible, lift, quiet};
use code_core::agent::sketch::panel;
use code_core::agent::sketch::{fade_mark, Cell, ChipState, Part, Pick, Picker, SketchView, Tint};
use code_core::session::{PickerCommand, SketchCommand};
use crate::app::{core_key, key_press};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};

/// Draws a row's parts in `area` on `bg`: the code or the step, its value (accent; one that differs or changes in the
/// modified color) on a ground of its own, dim places and marks. A stale row is dim throughout.
pub(super) fn parts_at(buf: &mut Buffer, area: Rect, parts: Vec<(String, Part)>, stale: bool, bg: u32, p: &Palette) {
    let mut x = area.x;
    for (text, part) in panel::fit(parts, usize::from(area.width)) {
        let on = if matches!(part, Part::Value | Part::Changed) && bg != p.selected_bg { lift(p) } else { bg };
        let fg = match part {
            _ if stale => quiet(p, on),
            Part::Text => p.fg,
            Part::Value => legible(p, p.accent, on),
            Part::Changed => legible(p, p.edge[2], on),
            Part::Dim | Part::Note | Part::Origins => quiet(p, on),
        };
        let width = (text.width() as u16).min(area.right().saturating_sub(x));
        line(buf, Rect::new(x, area.y, width, 1), &text, style(fg, on));
        x = x.saturating_add(width);
    }
}

impl App {
    /// Gives the Sketch panel the keys, taking them from every other panel and from the terminal.
    pub(crate) fn focus_sketch(&mut self) {
        if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
        (self.sketch_focus, self.lineage_focus, self.log_focus) = (true, false, false);
    }

    /// Gives the open Lineage or Sketch panel the keys, or opens the one closed last again. Only one that is on screen: a key must not reach (and Escape
    /// close) one that is not.
    pub(crate) fn focus_agent_panel(&mut self) {
        if !self.layout.sketch.is_empty() { self.focus_sketch(); }
        else if !self.layout.lineage.is_empty() {
            self.focus_sketch();
            (self.sketch_focus, self.lineage_focus) = (false, true);
        } else {
            let state = self.session.state();
            if state.lineage().is_none() && state.sketch().is_none() && let Some((kind, view)) = state.chat_closed() { self.open_card(kind, view); }
        }
    }

    /// An Agent panel's title row in `area`: its controls from the right, as many as fit, then its title. The columns
    /// left for the title.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn panel_header(&self, buf: &mut Buffer, geometry: &mut Geometry, area: Rect, title: &str, controls: Vec<(CommandId, &'static str)>, focused: bool, p: &Palette) -> usize {
        fill(buf, Rect::new(area.x, area.y, area.width, 1), style(p.fg, p.header_bg));
        let mut x = area.right();
        for (id, label) in controls {
            let width = label.width() as u16 + 2;
            if x.saturating_sub(area.x) < width + 8 { break; }
            x -= width;
            let rect = Rect::new(x, area.y, width, 1);
            let fg = if self.session.disabled(id).is_some() { quiet(p, p.header_bg) } else { legible(p, p.accent, p.header_bg) };
            line(buf, rect, &format!(" {label} "), style(fg, p.header_bg));
            geometry.controls.push((id, rect));
        }
        let room = x.saturating_sub(area.x + 1);
        let fg = if focused { legible(p, p.accent, p.header_bg) } else { p.fg };
        line(buf, Rect::new(area.x + 1, area.y, room, 1), &code_core::chrome::ellipsize(title, usize::from(room)), style(fg, p.header_bg));
        usize::from(room)
    }

    /// A key while the Sketch panel has focus. `false` passes it on: it leaves the panel.
    pub(crate) fn sketch_key(&mut self, key: KeyEvent) -> bool {
        if key_press(key).and_then(|press| self.session.key_command(&press)) == Some(CommandId::FindAction)
            || matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::F(10))
        {
            self.sketch_focus = false;
            return false;
        }
        let page = usize::from(self.layout.sketch_list.height).max(1);
        if let Some(Some(command)) = core_key(key, |press| self.session.sketch_key(press, page)) { self.dispatch(command); }
        true
    }

    /// A pointer event over the Sketch panel: a control or a chip runs, a line is selected (in a Compare, on the side
    /// clicked), the wheel scrolls the column under it.
    pub(crate) fn sketch_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        let (list, original) = (self.layout.sketch_list, self.layout.sketch_original);
        let Some(view) = self.session.state().sketch() else { return };
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.sketch_scroll + usize::from(event.row.saturating_sub(list.y));
                let right = original.is_empty() && self.layout.sketch_divider.is_some_and(|x| event.column > x);
                let line = if list.contains(point) { view.select_row(&view.list(), index, right) } else { None };
                self.focus_sketch();
                if let Some((id, _)) = self.layout.controls.iter().find(|(_, rect)| rect.contains(point)) { return self.run(*id); }
                let chip = self.layout.sketch_chips.iter().find(|(rect, _)| rect.contains(point)).map(|(_, pick)| SketchCommand::Pick(*pick));
                if let Some(command) = chip.or(line) { self.dispatch(Command::Sketch(command)); }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let (scroll, count) = if original.contains(point) { (&mut self.sketch_lines, view.original_len()) } else { (&mut self.sketch_scroll, view.list().len()) };
                let most = count.saturating_sub(usize::from(list.height));
                *scroll = if event.kind == MouseEventKind::ScrollUp { scroll.saturating_sub(3) } else { (*scroll + 3).min(most) };
            }
            _ => {}
        }
    }

    pub(super) fn draw_sketch(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, body: &mut Rect, p: &Palette) {
        let state = self.session.state();
        let height = panel::height(usize::from(body.height)) as u16;
        // Not on screen: the keys go back to the text, never to a panel nobody sees.
        let Some(view) = state.sketch().filter(|_| height > 0 && body.width > 2) else {
            self.sketch_focus = false;
            if state.sketch().is_none() { self.sketch_seen = None; }
            return;
        };
        let area = Rect::new(body.x, body.bottom().saturating_sub(height), body.width, height);
        body.height = body.height.saturating_sub(height);
        geometry.sketch = area;
        let buf = frame.buffer_mut();
        let (ground, dim, failed) = (lift(p), quiet(p, p.sidebar_bg), legible(p, p.error, p.sidebar_bg));
        fill(buf, area, style(p.fg, p.sidebar_bg));
        let inner = Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 1);
        let cols = usize::from(inner.width);
        // The header, then what the panel is beside its title.
        let title = view.title();
        let room = self.panel_header(buf, geometry, area, &title, view.controls(), self.sketch_focus, p);
        let wide = title.width() + 2;
        if wide + SketchView::BADGE.width() < room { line(buf, Rect::new(inner.x + wide as u16, area.y, (room - wide) as u16, 1), SketchView::BADGE, style(quiet(p, p.header_bg), p.header_bg)); }

        let strip = view.strip();
        let readable = state.sketch_original(0, 1).is_some();
        let plan = view.plan(&strip, cols, usize::from(height), readable);
        if let Some(wide) = plan.lead { line(buf, Rect::new(inner.x, inner.y, wide as u16, 1), &code_core::chrome::ellipsize(&strip.lead, wide), style(dim, p.sidebar_bg)); }
        // A Case is on a ground of its own, the shown one in brackets, the one the keys are on selected.
        for placed in &plan.chips {
            let Some(chip) = strip.chips.get(placed.chip) else { continue };
            let rect = Rect::new(inner.x + placed.columns.start as u16, inner.y + placed.row as u16, placed.columns.len() as u16, 1);
            let keys = self.sketch_focus && view.chip == Some(placed.chip);
            let (shown, case) = (chip.state == ChipState::Shown, matches!(chip.pick, Pick::Case(_)));
            let bg = if keys { p.selected_bg } else if shown || case { ground } else { p.sidebar_bg };
            let fg = if chip.state == ChipState::Off { quiet(p, bg) } else if shown || !case { legible(p, p.accent, bg) } else { p.fg };
            let text = code_core::chrome::ellipsize(&chip.text(), placed.columns.len().saturating_sub(2));
            let text = if shown { format!("[{text}]") } else { format!(" {text} ") };
            line(buf, rect, &text, if keys { style(fg, bg).add_modifier(Modifier::BOLD) } else { style(fg, bg) });
            geometry.sketch_chips.push((rect, chip.pick));
        }
        // The columns: `split` cells for the left one, the last of them the divider.
        let divider = plan.split.map(|wide| inner.x + wide as u16 - 1);
        let left = divider.map_or(inner, |d| Rect { width: d.saturating_sub(inner.x + 1), ..inner });
        let right = divider.map_or(inner, |d| Rect { x: d + 2, width: inner.right().saturating_sub(d + 2), ..inner });
        geometry.sketch_divider = divider;
        let heads = inner.y + plan.strip as u16;
        for (n, pair) in plan.heads.iter().enumerate() {
            for (column, head) in [left, right].into_iter().zip(pair) {
                let Some((text, bad)) = head else { continue };
                line(buf, Rect::new(column.x, heads + n as u16, column.width, 1), &code_core::chrome::ellipsize(text, usize::from(column.width)), style(if *bad { failed } else { dim }, p.sidebar_bg));
            }
        }
        let bottom = area.bottom() - u16::from(plan.footer.is_some());
        let top = (heads + plan.heads.len() as u16).min(bottom);
        for y in heads..bottom { if let Some(x) = divider { line(buf, Rect::new(x, y, 1, 1), "│", style(p.border, p.sidebar_bg)); } }
        let compare = view.comparison.is_some();
        let beside = divider.filter(|_| !compare);
        let list = beside.map_or(Rect::new(area.x, top, area.width, bottom - top), |d| Rect::new(d + 1, top, area.right() - d - 1, bottom - top));
        geometry.sketch_list = list;
        let visible = usize::from(list.height);

        let rows = view.list();
        // Follow the selection when it changed (a click, a key, a new Case), else keep the user's scrolls.
        let selected = view.selected_row(&rows);
        let seen = (view.id, view.selected, view.runs.len());
        if self.sketch_seen != Some(seen) {
            if self.sketch_seen.is_none_or(|(id, ..)| id != view.id) { (self.sketch_scroll, self.sketch_lines) = (0, 0); }
            self.sketch_seen = Some(seen);
            if let Some(at) = selected { self.sketch_scroll = panel::reveal(self.sketch_scroll, at..at + 1, visible); }
            if let Some(lit) = view.lit_rows() { self.sketch_lines = panel::reveal(self.sketch_lines, lit, visible); }
        }
        self.sketch_scroll = self.sketch_scroll.min(rows.len().saturating_sub(visible));
        self.sketch_lines = self.sketch_lines.min(view.original_len().saturating_sub(visible));
        if let Some(d) = beside {
            let column = Rect::new(area.x, top, d - area.x, bottom - top);
            geometry.sketch_original = column;
            let lines = state.sketch_original(self.sketch_lines, visible).unwrap_or_default();
            let digits = lines.last().map_or(1, |l| l.number.to_string().len());
            for (n, original) in lines.iter().enumerate() {
                let row = Rect::new(column.x, column.y + n as u16, column.width, 1);
                let on = if original.lit { ground } else { p.sidebar_bg };
                fill(buf, row, style(p.fg, on));
                let number = format!("{:>digits$} {} ", original.number, original.fade.map_or(" ", fade_mark));
                let gutter = (number.width() as u16).min(left.width);
                line(buf, Rect::new(left.x, row.y, gutter, 1), &number, style(if original.lit { legible(p, p.accent, on) } else { quiet(p, on) }, on));
                line(buf, Rect::new(left.x + gutter, row.y, left.width - gutter, 1), &original.text, style(if original.fade.is_some() { quiet(p, on) } else { p.fg }, on));
            }
        }
        if rows.is_empty() {
            for (n, (text, bad)) in plan.notes.iter().skip(plan.notes.len().saturating_sub(visible)).enumerate() {
                line(buf, Rect::new(right.x, list.y + n as u16, right.width, 1), text, style(if *bad { failed } else { dim }, p.sidebar_bg));
            }
        }
        let keys_on_list = self.sketch_focus && view.chip.is_none();
        for (n, row) in rows.iter().skip(self.sketch_scroll).take(visible).enumerate() {
            let y = list.y + n as u16;
            let holds = |cell: Option<&Cell>| cell.is_some_and(|c| Some((c.run, c.line)) == view.selected);
            // A line only the first Case has reads as deleted, one only the second has as inserted, as in a diff.
            let bg = |cell: Option<&Cell>| match (row.compare, row.left.is_some(), row.right.is_some()) {
                _ if cell.is_none() => p.sidebar_bg,
                _ if holds(cell) => if keys_on_list { p.selected_bg } else { p.fold_bg },
                (true, true, false) => Tint::First.colors(p).0,
                (true, false, true) => Tint::Second.colors(p).0,
                _ => p.sidebar_bg,
            };
            let mut side = |cell: Option<&Cell>, parts: Vec<(String, Part)>, ground: Rect, column: Rect| {
                let bg = bg(cell);
                fill(buf, Rect { y, height: 1, ..ground }, style(p.fg, bg));
                parts_at(buf, Rect { y, height: 1, ..column }, parts, cell.is_some_and(|c| c.stale), bg, p);
            };
            match divider.filter(|_| compare) {
                Some(d) => {
                    for (on_right, cell, ground, column) in [(false, row.left.as_ref(), Rect { width: d - list.x, ..list }, left), (true, row.right.as_ref(), Rect { x: d + 1, width: list.right() - d - 1, ..list }, right)] {
                        side(cell, row.side(on_right), ground, column);
                    }
                }
                None => side(if holds(row.right.as_ref()) { row.right.as_ref() } else { row.first() }, row.unified(), list, right),
            }
        }
        if let Some(footer) = &plan.footer {
            let text = code_core::chrome::ellipsize(&footer.text, cols);
            line(buf, Rect::new(inner.x, bottom, inner.width, 1), &text, style(dim, p.sidebar_bg));
            let mut x = inner.x + text.width() as u16 + 2;
            for (which, text) in &footer.tints {
                let width = text.width() as u16 + 2;
                if x + width > inner.right() { break; }
                let (bg, fg) = which.colors(p);
                line(buf, Rect::new(x, bottom, width, 1), &format!(" {text} "), style(fg, bg));
                x += width + 1;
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
            if self.session.state().sketch().is_some() { self.focus_sketch(); }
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
