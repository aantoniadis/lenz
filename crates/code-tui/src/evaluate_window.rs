//! The Evaluate window in a terminal, as the desktop's: the code (one line or many) above its answer, a tree to open.
//! Enter evaluates, Alt+Enter starts a new line (terminals seldom tell Shift+Enter apart), Tab moves between the code
//! and the answer, Esc closes; a bracketed paste keeps its lines.
use crate::app::{App, Modal, Prompt};
use code_core::chrome::multiline;
use code_core::session::{Command, DebugCommand, PaneRow};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lenz_content::field_edit::{Command as FieldCommand, Cursor};
use ratatui::layout::Rect;

/// Where the window's parts were drawn, for clicks.
#[derive(Default)]
pub(crate) struct EvaluateGeometry {
    pub code: Rect,
    pub first_line: usize,
    pub rows: Vec<(Rect, usize, u16)>,
    pub buttons: Vec<(Rect, bool)>,
}

impl App {
    /// Open or close the window with the core's.
    pub(crate) fn sync_evaluate_window(&mut self) {
        if self.opening_run_dialog { return }
        let open = self.session.state().evaluate_window().is_some();
        if !open { self.evaluate_under = None; }
        let shown = matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { .. }));
        if open && !shown && self.modal.is_none() {
            // Back from a row's right-click menu as it was, its answer with the keys; else opened afresh.
            let under = self.evaluate_under.take();
            self.opening_run_dialog = true;
            self.prompt(Prompt::Evaluate { result_focus: under.is_some() });
            self.opening_run_dialog = false;
            let text = self.window_text();
            let cursor = under.flatten().unwrap_or_else(|| Cursor::at(None, true, &text));
            if let Some(m) = self.modal.as_mut() { m.editors[0] = Some(cursor) }
        } else if !open && shown {
            self.modal = None;
        }
    }

    fn window_text(&self) -> String {
        self.session.state().evaluate_window().map(|w| w.text.clone()).unwrap_or_default()
    }

    /// Edit the code (keys and bracketed paste alike): true when it has the keys.
    pub(crate) fn evaluate_edit(&mut self, command: FieldCommand) -> bool {
        let mut text = self.window_text();
        let Some(Modal { kind: Prompt::Evaluate { result_focus: false }, editors, .. }) = self.modal.as_mut() else { return false };
        let cursor = editors[0].get_or_insert_with(|| Cursor::at(None, false, &text));
        let outcome = multiline::execute(cursor, &mut text, command);
        if outcome.changed { self.dispatch(Command::Debug(DebugCommand::SetWindowText(text))) }
        if let Some(copy) = outcome.copy { self.dispatch(Command::CopyText(copy)) }
        true
    }

    fn debug_command(&mut self, command: DebugCommand) {
        self.dispatch(Command::Debug(command));
    }

    /// Keys for the window: true when it is open.
    pub(crate) fn evaluate_key(&mut self, key: KeyEvent) -> bool {
        let Some(Modal { kind: Prompt::Evaluate { result_focus }, editors, .. }) = self.modal.as_ref() else { return false };
        let (result_focus, cursor) = (*result_focus, editors[0]);
        let set_focus = |app: &mut Self, r: bool| if let Some(Modal { kind: Prompt::Evaluate { result_focus }, .. }) = app.modal.as_mut() { *result_focus = r };
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => { self.debug_command(DebugCommand::CloseEvaluate); return true }
            KeyCode::Tab | KeyCode::BackTab => {
                set_focus(self, !result_focus);
                if !result_focus && self.session.state().evaluate_window().is_some_and(|w| w.at.is_none()) { self.debug_command(DebugCommand::WindowSelect(0)) }
                return true;
            }
            _ => {}
        }
        if result_focus {
            let n = self.session.state().evaluate_rows().len();
            let at = self.session.state().evaluate_window().and_then(|w| w.at);
            let fold = at.and_then(|a| match self.session.state().evaluate_rows().get(a) { Some(PaneRow::Variable { fold, .. }) => Some(*fold), _ => None });
            match key.code {
                // Copy Value: the selected row's whole value (Ctrl+C, as the terminal's other lists; Ctrl+Insert).
                KeyCode::Char('c') | KeyCode::Insert if key.modifiers.contains(KeyModifiers::CONTROL) => self.run(code_core::session::CommandId::CopyDebugValue),
                KeyCode::Up => self.debug_command(DebugCommand::WindowSelect(at.map_or(0, |a| a.saturating_sub(1)))),
                KeyCode::Down => self.debug_command(DebugCommand::WindowSelect(at.map_or(0, |a| (a + 1).min(n.saturating_sub(1))))),
                KeyCode::Enter => if let Some(a) = at { self.debug_command(DebugCommand::WindowActivate(a)) },
                KeyCode::Right if fold == Some(code_core::debug::Fold::Closed) => if let Some(a) = at { self.debug_command(DebugCommand::WindowActivate(a)) },
                KeyCode::Left if fold == Some(code_core::debug::Fold::Open) => if let Some(a) = at { self.debug_command(DebugCommand::WindowActivate(a)) },
                _ => {}
            }
            return true;
        }
        let text = self.window_text();
        let cursor = cursor.unwrap_or_else(|| Cursor::at(None, false, &text));
        let caret = cursor.caret(&text);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let moved = |at: usize| Cursor { caret: Some(at), anchor: if shift { Some(cursor.anchor.unwrap_or(caret)) } else { None } };
        let place = |app: &mut Self, c: Cursor| if let Some(m) = app.modal.as_mut() { m.editors[0] = Some(c) };
        match key.code {
            // A new line: Alt+Enter, or Ctrl+O where the terminal keeps Alt+Enter (xterm's full screen).
            KeyCode::Enter if alt || shift => { self.evaluate_edit(FieldCommand::Insert("\n".into())); }
            KeyCode::Char('o') if key.modifiers.contains(KeyModifiers::CONTROL) => { self.evaluate_edit(FieldCommand::Insert("\n".into())); }
            KeyCode::Enter => self.debug_command(DebugCommand::EvaluateWindow),
            KeyCode::Up | KeyCode::Down => match multiline::vertical(&text, caret, key.code == KeyCode::Down) {
                Some(at) => place(self, moved(at)),
                None if key.code == KeyCode::Down => { set_focus(self, true); self.debug_command(DebugCommand::WindowSelect(0)) }
                None => {}
            },
            KeyCode::Home | KeyCode::End if !key.modifiers.contains(KeyModifiers::CONTROL) => place(self, moved(multiline::line_edge(&text, caret, key.code == KeyCode::End))),
            _ => if let Some(command) = lenz_terminal_ui::command(key) {
                if command == FieldCommand::Paste {
                    self.dispatch(Command::Notice("Use terminal Paste (usually Ctrl+Shift+V); bracketed paste keeps the lines".into()));
                } else {
                    self.evaluate_edit(command);
                }
            },
        }
        true
    }

    /// A right-click on one of the answer's rows: it is selected and its menu opens (the window comes back as it was
    /// when the menu closes). True when the window is open.
    pub(crate) fn evaluate_right_click(&mut self, x: u16, y: u16) -> bool {
        let Some(Modal { kind: Prompt::Evaluate { .. }, editors, .. }) = self.modal.as_ref() else { return false };
        let cursor = editors[0];
        let at = ratatui::layout::Position::new(x, y);
        let Some(i) = self.layout.evaluate.rows.iter().find(|(r, ..)| r.contains(at)).map(|(_, i, _)| *i) else { return true };
        if !matches!(self.session.state().evaluate_rows().get(i), Some(PaneRow::Variable { .. })) { return true }
        self.debug_command(DebugCommand::WindowSelect(i));
        self.evaluate_under = Some(cursor);
        // The window is not reopened in the moment between it and its menu.
        self.opening_run_dialog = true;
        self.modal = None;
        let entries = self.session.state().debug_value_menu();
        self.prompt(Prompt::Context { x, y, entries });
        self.opening_run_dialog = false;
        true
    }

    /// A click in the window.
    pub(crate) fn evaluate_click(&mut self, x: u16, y: u16, double: bool) -> bool {
        if !matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { .. })) { return false }
        let at = ratatui::layout::Position::new(x, y);
        let g = &self.layout.evaluate;
        if let Some((_, close)) = g.buttons.iter().find(|(r, _)| r.contains(at)) {
            let close = *close;
            self.debug_command(if close { DebugCommand::CloseEvaluate } else { DebugCommand::EvaluateWindow });
            return true;
        }
        if g.code.contains(at) {
            let text = self.window_text();
            let line = g.first_line + (y - g.code.y) as usize;
            let column = (x - g.code.x) as usize;
            let caret = match multiline::line_at(&text, line) {
                Some((start, l)) => start + l.char_indices().nth(column).map_or(l.len(), |(i, _)| i),
                None => text.len(),
            };
            if let Some(m) = self.modal.as_mut() {
                m.editors[0] = Some(Cursor { caret: Some(caret), anchor: None });
                if let Prompt::Evaluate { result_focus } = &mut m.kind { *result_focus = false }
            }
            return true;
        }
        if let Some((r, i, depth)) = g.rows.iter().find(|(r, ..)| r.contains(at)).copied() {
            if let Some(Modal { kind: Prompt::Evaluate { result_focus }, .. }) = self.modal.as_mut() { *result_focus = true }
            let on_chevron = x.saturating_sub(r.x) == 1 + 2 * depth;
            self.debug_command(if on_chevron || double { DebugCommand::WindowActivate(i) } else { DebugCommand::WindowSelect(i) });
        }
        true
    }
}
