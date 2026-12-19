//! The tabs a canvas or a Sketch shows in: where they are, their keys, and the Sketch's presses and wheel. What they show is
//! drawn in [`super::canvas`] and [`super::sketch`]; what the keys do comes from the core.
use super::*;
use crate::app::core_key;
use code_core::agent::chat::rows::{legible, quiet};
use code_core::session::SketchCommand;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// `text` at `at` on `ground`, with the light that says an Agent works over it, where it is after `elapsed`.
pub(super) fn light(buf: &mut Buffer, at: Rect, text: &str, ground: u32, elapsed: std::time::Duration, p: &Palette) {
    line(buf, at, text, style(quiet(p, ground), ground));
    let wide = text.width().min(usize::from(at.width));
    for col in 0..wide {
        buf.set_style(Rect::new(at.x + col as u16, at.y, 1, 1), style(code_core::agent::wait::color(p, ground, col, wide, elapsed), ground));
    }
}

impl App {
    /// The place of the open Sketch: the text of the pane that shows its tab. None behind another tab, or in a pane too small
    /// for its title and a row.
    pub(super) fn result_area(&self, geometry: &Geometry) -> Option<Rect> {
        let pane = self.session.state().result_pane()?;
        geometry.panes.iter().find(|g| g.pane == pane).map(|g| g.text).filter(|text| text.height >= 2 && text.width > 2)
    }

    /// Whether the keys are the result's: its tab is the active one, and no panel, field or terminal has them.
    pub(crate) fn result_keys(&self) -> bool {
        self.session.state().result_active() && self.focus == Focus::Text && self.modal.is_none() && !self.log_focus && !self.session.state().terminal().focused()
    }

    /// Takes the keys from every panel and the terminal, for the active tab.
    pub(crate) fn leave_panels(&mut self) {
        if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
        self.log_focus = false;
        self.focus = Focus::Text;
    }

    /// Brings the canvas or Sketch used last to the front with the keys, or opens the last closed one; from a canvas, the
    /// chat's next one.
    pub(crate) fn show_result(&mut self) {
        self.dispatch(Command::ShowResult { next: self.result_keys() });
        self.leave_panels();
    }

    /// The result's title row in `area`: its controls from the right, as many as fit, then its title. The columns left
    /// for the title.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn result_header(&self, buf: &mut Buffer, geometry: &mut Geometry, area: Rect, title: &str, controls: Vec<(CommandId, &'static str)>, focused: bool, p: &Palette) -> usize {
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

    /// A key while the result has them; `false` passes it on to the editor's.
    pub(crate) fn result_key(&mut self, key: KeyEvent) -> bool {
        if !self.result_keys() { return false; }
        // A canvas scrolls a page without a step.
        if key.modifiers == KeyModifiers::NONE && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) && self.canvas_page(key.code == KeyCode::PageUp) { return true; }
        let sketch = self.session.state().sketch().is_some() && self.session.state().result_pane() == Some(self.session.state().focused_pane());
        let command = core_key(key, |press| self.session.canvas_key(press).or_else(|| if sketch { self.session.sketch_key(press, usize::from(self.layout.sketch_list.height).max(1)) } else { None }));
        let Some(Some(command)) = command else { return false };
        self.dispatch(command);
        true
    }

    /// A pointer event over the Sketch: a control or a chip runs, a line is selected, a press on the selected one opens its
    /// code, and the wheel scrolls the column under it.
    pub(crate) fn result_mouse(&mut self, event: MouseEvent) {
        let at = ratatui::layout::Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(pane) = self.session.state().result_pane().filter(|pane| *pane != self.session.state().focused_pane()) { self.dispatch(Command::FocusPane(pane)); }
                self.leave_panels();
                if let Some((id, _)) = self.layout.controls.iter().find(|(_, rect)| rect.contains(at)) { return self.run(*id); }
                if let Some((_, pick)) = self.layout.sketch_chips.iter().find(|(rect, _)| rect.contains(at)) { return self.dispatch(Command::Sketch(SketchCommand::Pick(*pick))); }
                let selected = |a: &App| a.session.state().sketch().and_then(|v| v.selected);
                let before = selected(self);
                let Some(command) = self.sketch_row(event) else { return };
                self.dispatch(command);
                if before == selected(self) { self.dispatch(Command::OpenResultCode); }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let (list, original) = (self.layout.sketch_list, self.layout.sketch_original);
                let view = self.session.state().sketch();
                let (scroll, count) = if original.contains(at) { (&mut self.sketch_lines, view.map_or(0, |v| v.original_len())) } else { (&mut self.sketch_scroll, view.map_or(0, |v| v.list().len())) };
                let most = count.saturating_sub(usize::from(list.height));
                *scroll = if event.kind == MouseEventKind::ScrollUp { scroll.saturating_sub(3) } else { (*scroll + 3).min(most) };
            }
            _ => {}
        }
    }

    /// Selects the Sketch's line at a press (in a Compare, on the side pressed).
    fn sketch_row(&self, event: MouseEvent) -> Option<Command> {
        let (view, list) = (self.session.state().sketch()?, self.layout.sketch_list);
        if !list.contains(ratatui::layout::Position::new(event.column, event.row)) { return None; }
        let right = self.layout.sketch_original.is_empty() && self.layout.sketch_divider.is_some_and(|x| event.column > x);
        view.select_row(&view.list(), self.sketch_scroll + usize::from(event.row - list.y), right).map(Command::Sketch)
    }
}
