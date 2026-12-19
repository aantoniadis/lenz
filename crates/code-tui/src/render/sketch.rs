//! A Sketch in the terminal, and the Case picker. What stands where on a Sketch's page comes from the core
//! ([`code_core::agent::canvas::chart::code`]), as does what a press does; its header and its colours are those of every canvas
//! ([`super::canvas`]). Here are its painting in cells and the picker that `Other…` opens, which lists the proposed Cases and a
//! typed one.
use super::canvas::{symbol, write};
use super::result::light;
use super::*;
use crate::app::core_key;
use code_core::agent::canvas::chart::code::{Board, FOLDED, Layer, Part, board};
use code_core::agent::canvas::chart::{Area, Columns, Plate, Sheet};
use code_core::agent::canvas::hues::{Inks, legible};
use code_core::agent::sketch::page::Page;
use code_core::agent::sketch::{Picker, SketchView};
use code_core::session::{PickerCommand, SketchCommand};
use crossterm::event::{KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::mix;
use ratatui::layout::Position;
use std::rc::Rc;
use std::time::Duration;

/// The page of a Sketch as a pane shows it, and how far its parts are scrolled.
#[derive(Clone)]
pub struct Sketched { pub board: Rc<Board>, pub scrolls: [f32; 3] }

/// Where a part of the page is on screen: its cells, and how far what it holds is scrolled.
struct Spot { body: Rect, seen: Rect, down: f32 }

impl Spot {
    /// The cells of an area, as far as they show.
    fn cells(&self, a: &Area) -> Rect {
        let (left, top) = (f32::from(self.body.x) + a.x.floor(), f32::from(self.body.y) + a.y.floor() + self.down);
        let clip = |v: f32, from: u16, to: u16| v.clamp(f32::from(from), f32::from(to)) as u16;
        let (x, right) = (clip(left, self.seen.x, self.seen.right()), clip(left + a.w.max(1.), self.seen.x, self.seen.right()));
        let (y, bottom) = (clip(top, self.seen.y, self.seen.bottom()), clip(top + a.h.max(1.), self.seen.y, self.seen.bottom()));
        Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }

    fn cell(&self, x: f32, y: f32) -> Option<Position> { let at = self.cells(&Area { x, y, w: 1., h: 1. }); (!at.is_empty()).then(|| at.as_position()) }
}

impl Sketched {
    pub(super) fn new(view: &SketchView, body: Rect, page: &mut Page) -> Sketched {
        let size = [body.width, body.height].map(f32::from);
        let board = page.board(view, [size[0], size[1], 1., 1.], || board(view, size, &Sheet::cells(), &Columns));
        Sketched { board, scrolls: page.scrolls() }
    }

    fn point(body: Rect, at: Position) -> (f32, f32) { (f32::from(at.x.saturating_sub(body.x)) + 0.5, f32::from(at.y.saturating_sub(body.y)) + 0.5) }

    /// The part the wheel moves at `at`.
    pub(crate) fn part(&self, body: Rect, at: Position) -> Part { let (x, y) = Self::point(body, at); self.board.part(x, y) }

    /// What a press at `at` does.
    pub(super) fn command(&self, body: Rect, at: Position) -> Option<SketchCommand> { let (x, y) = Self::point(body, at); self.board.hit(x, y, self.scrolls).map(|(_, c)| c.clone()) }

    /// The cells of a part of the page, as far as they show.
    #[cfg(test)]
    pub fn place(&self, body: Rect, part: Option<Part>, a: &Area) -> Rect { self.spot(body, part).cells(a) }

    /// Where a part is, or the page itself.
    fn spot(&self, body: Rect, part: Option<Part>) -> Spot {
        let page = Spot { body, seen: body, down: 0. };
        let Some(((_, pane), scroll)) = self.board.panes().into_iter().zip(self.scrolls).find(|((p, _), _)| Some(*p) == part) else { return page };
        Spot { body, seen: if pane.area.h < 1. { Rect::default() } else { page.cells(&pane.area) }, down: pane.area.y - scroll }
    }

    pub(super) fn paint(&self, buf: &mut Buffer, body: Rect, inks: &Inks, focused: bool, since: Duration) {
        self.layer(buf, &self.board.still, None, self.spot(body, None), inks, focused, since);
        for ((part, pane), scroll) in self.board.panes().into_iter().zip(self.scrolls) {
            let spot = self.spot(body, Some(part));
            if spot.seen.is_empty() { continue; }
            let seen = spot.seen;
            self.layer(buf, &pane.layer, Some(part), spot, inks, focused, since);
            let visible = usize::from(seen.height);
            if pane.high > pane.area.h { lenz_terminal_ui::scroll_thumb(buf, seen.right() - 1, seen.y, seen.height, (pane.high as usize, scroll as usize, visible), Style::default().fg(color(inks.h.soft))); }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layer(&self, buf: &mut Buffer, layer: &Layer, part: Option<Part>, at: Spot, inks: &Inks, focused: bool, since: Duration) {
        let (h, p) = (&inks.h, &inks.p);
        let hue = |hue: u8| h.line.get(usize::from(hue)).copied().unwrap_or(h.soft);
        // The Case the keys are on has a ground of its own, as rings do not fit in cells.
        let keys = layer.plates.iter().find(|(_, plate)| focused && *plate == Plate::Keys).map(|(a, _)| *a);
        for (a, plate) in &layer.plates {
            let on = match plate {
                Plate::Card => h.raised,
                Plate::Code => p.bg,
                Plate::Lit | Plate::Picked => h.lit,
                Plate::Fold => mix(p.bg, h.ink, FOLDED),
                Plate::Case(_) | Plate::Other => if keys == Some(*a) { h.lit } else if *plate == Plate::Other { h.ground } else { h.raised },
                Plate::Recorded => mix(layer.ground(a, part, inks), h.edge, 0.6),
                Plate::Example | Plate::Wrong | Plate::Asked | Plate::Keys => continue,
                Plate::Way(thick) => {
                    let way = if *thick { "━" } else { "─" }.repeat(a.w as usize);
                    line(buf, at.cells(a), &way, Style::default().fg(color(hue(0))));
                    continue;
                }
            };
            buf.set_style(at.cells(a), Style::default().bg(color(on)));
            // What can be pressed stands in brackets, those of a Case on show in its line's colour.
            if let Plate::Case(shown) = plate {
                let (fg, end) = (legible(shown.map_or(h.soft, hue), on, h.ink, 4.5), (a.x + a.w - 1., a.y + a.h - 1.));
                symbol(buf, at.cell(a.x, a.y), "[", fg);
                symbol(buf, at.cell(end.0, end.1), "]", fg);
            }
            if *plate == Plate::Other { for (x, end) in [(a.x, "["), (a.x + a.w - 1., "]")] { symbol(buf, at.cell(x, a.y), end, legible(h.soft, on, h.ink, 4.5)); } }
        }
        for r in &layer.rails {
            let (mut y, end) = (r.top.floor().max(-at.down), r.end.floor());
            while y <= end {
                let Some(cell) = at.cell(r.x, y) else { if y > f32::from(at.seen.bottom()) - f32::from(at.body.y) - at.down { break; } y += 1.; continue };
                symbol(buf, Some(cell), if r.thick { "┃" } else { "│" }, hue(r.hue));
                y += 1.;
            }
        }
        for m in &layer.marks {
            let ring = m.ring.then(|| mix(h.raised, m.hue.map_or(h.soft, hue), if focused { 0.5 } else { 0.25 }));
            let (sign, wide) = (if m.filled { "●" } else { "○" }, m.area.w.round().max(1.));
            let mut x = m.area.x;
            while x < m.area.x + wide {
                let end = x == m.area.x || x + 1. >= m.area.x + wide;
                let cell = at.cell(x, m.area.y);
                symbol(buf, cell, if end { sign } else { "━" }, h.ink);
                if let Some((on, cell)) = ring.zip(cell.and_then(|c| buf.cell_mut(c))) { cell.set_bg(color(on)); }
                x += 1.;
            }
        }
        for (a, of) in &layer.dots { line(buf, at.cells(a), &if a.w > 1. { "━" } else { "•" }.repeat(a.w.max(1.) as usize), Style::default().fg(color(hue(*of)))); }
        for (a, open) in &layer.folds { symbol(buf, at.cell(a.x, a.y), if *open { "▾" } else { "▸" }, legible(h.soft, layer.ground(a, part, inks), h.ink, 4.5)); }
        for (n, piece) in layer.pieces.iter().enumerate() {
            let cells = at.cells(&piece.area);
            if cells.is_empty() { continue; }
            let on = if keys.is_some_and(|k| piece.area.x >= k.x && piece.area.x < k.x + k.w && piece.area.y >= k.y && piece.area.y < k.y + k.h) { h.lit } else { layer.ground(&piece.area, part, inks) };
            if part == Some(Part::Runs) && self.board.live == Some(n) { light(buf, cells, &piece.text, on, since, p); } else { write(buf, cells, piece, on, inks); }
        }
    }
}

impl App {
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

    /// The core closed the picker (a Case asked, Escape): so does the modal, and the Sketch's tab takes the keys.
    fn sync_picker(&mut self) {
        if self.modal.as_ref().is_some_and(|m| m.kind == Prompt::CasePicker) && self.session.state().case_picker().is_none() {
            self.modal = None;
            if self.session.state().sketch().is_some() { self.leave_panels(); }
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
                // Within its rows as drawn.
                if let Some(m) = self.modal.as_mut() { m.top = if event.kind == MouseEventKind::ScrollDown { m.top.saturating_add(3) } else { m.top.saturating_sub(3) }; }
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
        let lines = picker.lines(usize::from(width.saturating_sub(3)));
        let wanted = 2 + 1 + lines.len() + 1 + 1 + 1;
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
        let shown = usize::from(room.saturating_sub(1)).min(lines.len());
        let Some(modal) = self.modal.as_mut() else { return };
        let max = lines.len().saturating_sub(shown);
        if let Some(start) = lines.iter().position(|l| l.0 == picker.selected) {
            let end = lines.iter().rposition(|l| l.0 == picker.selected).map_or(start, |last| last + 1).min(start + shown.max(1));
            if end > modal.top + shown { modal.top = end - shown; }
            modal.top = modal.top.min(start);
        }
        modal.top = modal.top.min(max);
        let top = modal.top;
        for (i, label) in lines.into_iter().skip(top).take(shown) {
            let rect = Rect::new(content.x, y, content.width, 1);
            let bg = if picker.selected == i { p.selected_bg } else { p.status_bg };
            fill(buf, rect, style(p.fg, bg));
            line(buf, rect, &format!(" {label}"), style(p.fg, bg));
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
