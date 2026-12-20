//! The tabs a canvas shows in: their keys. What they show is drawn in [`super::canvas`]; what the keys do comes from the core.
use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A terminal key as the core's adapter-neutral key, given to `f`; `None` for keys the core never names.
fn core_key<R>(key: KeyEvent, f: impl FnOnce(&lenz_content::field_edit::Key) -> R) -> Option<R> {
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
        _ => return None,
    };
    let lowered = name.to_ascii_lowercase();
    Some(f(&lenz_content::field_edit::Key {
        name: &lowered,
        text: (!text.is_empty()).then_some(text.as_str()),
        control: key.modifiers.contains(KeyModifiers::CONTROL),
        command: key.modifiers.contains(KeyModifiers::SUPER),
        alt: key.modifiers.contains(KeyModifiers::ALT),
        shift: key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab,
    }))
}

impl App {
    /// Whether the keys are the result's: its tab is the active one, and no panel, field or terminal has them.
    pub(crate) fn result_keys(&self) -> bool {
        self.session.state().canvas_active() && self.focus == Focus::Text && self.modal.is_none() && !self.log_focus && !self.session.state().terminal().focused()
    }

    /// Takes the keys from every panel and the terminal, for the active tab.
    pub(crate) fn leave_panels(&mut self) {
        if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
        self.log_focus = false;
        self.focus = Focus::Text;
    }

    /// Brings the canvas used last to the front with the keys, or opens the last closed one; from a canvas, the next one.
    pub(crate) fn show_result(&mut self) {
        self.dispatch(Command::GoToCanvas { next: self.result_keys() });
        self.leave_panels();
    }

    /// A key while the result has them; `false` passes it on to the editor's.
    pub(crate) fn result_key(&mut self, key: KeyEvent) -> bool {
        if !self.result_keys() { return false; }
        // A canvas scrolls a page without a step.
        if key.modifiers == KeyModifiers::NONE && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) && self.canvas_page(key.code == KeyCode::PageUp) { return true; }
        let command = core_key(key, |press| self.session.canvas_key(press));
        let Some(Some(command)) = command else { return false };
        self.dispatch(command);
        true
    }
}
