//! The tabs a canvas or a Sketch shows in: their keys, and the light over what an Agent does. What they show is drawn in
//! [`super::canvas`] and [`super::sketch`]; what the keys do comes from the core.
use super::*;
use crate::app::core_key;
use code_core::agent::chat::rows::quiet;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// `text` at `at` on `ground`, with the light that says an Agent works over it, where it is after `elapsed`.
pub(super) fn light(buf: &mut Buffer, at: Rect, text: &str, ground: u32, elapsed: std::time::Duration, p: &Palette) {
    line(buf, at, text, style(quiet(p, ground), ground));
    let wide = text.width().min(usize::from(at.width));
    for col in 0..wide {
        buf.set_style(Rect::new(at.x + col as u16, at.y, 1, 1), style(code_core::agent::wait::color(p, ground, col, wide, elapsed), ground));
    }
}

impl App {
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

    /// A key while the result has them; `false` passes it on to the editor's.
    pub(crate) fn result_key(&mut self, key: KeyEvent) -> bool {
        if !self.result_keys() { return false; }
        // A canvas scrolls a page without a step.
        if key.modifiers == KeyModifiers::NONE && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) && self.canvas_page(key.code == KeyCode::PageUp) { return true; }
        let page = self.layout.canvases.iter().find(|c| c.pane == self.session.state().focused_pane()).and_then(|c| Some(c.sketch.as_ref()?.board.page()));
        let command = core_key(key, |press| self.session.canvas_key(press).or_else(|| self.session.sketch_key(press, page?)));
        let Some(Some(command)) = command else { return false };
        self.dispatch(command);
        true
    }
}
