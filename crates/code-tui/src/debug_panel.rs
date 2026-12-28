//! The debug view's second column in a terminal, as the desktop draws it: tabs, the evaluate line (Enter evaluates
//! into the first row, Alt+Enter watches) and the variables tree. Tab moves the keys between the frames, the line and
//! the variables; Alt+1…Alt+4 choose a tab. The core holds the tab, the line's text and the selected row.
use crate::app::{App, Focus};
use code_core::session::{Command, DebugCommand, DebugTab, PaneRow};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lenz_content::field_edit::{Command as FieldCommand, Cursor};
use ratatui::layout::Rect;

/// What has the keys in the debug view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DebugFocus {
    #[default]
    List,
    Evaluate,
    Pane,
}

/// Where the second column's parts were drawn, for clicks.
#[derive(Default)]
pub(crate) struct DebugPaneGeometry {
    pub tabs: Vec<(Rect, DebugTab)>,
    pub evaluate: Option<Rect>,
    pub rows: Vec<(Rect, usize, u16)>,
    pub area: Rect,
    /// The tabs' row across the Debug window.
    pub tab_row: Rect,
    /// The tabs include Frames: one column.
    pub narrow: bool,
}

impl App {
    /// Whether a variables list (the debug view's, the Evaluate window's answer) has the keys.
    pub(crate) fn debug_value_has_keys(&self) -> bool {
        match self.modal.as_ref().map(|m| &m.kind) {
            Some(crate::app::Prompt::Evaluate { result_focus }) => *result_focus,
            None => self.focus == Focus::Results && self.debug_focus == DebugFocus::Pane && self.debug_shown(),
            _ => false,
        }
    }

    pub(crate) fn debug_shown(&self) -> bool {
        self.session.state().results().is_some_and(|r| r.is_debug())
    }

    fn debug(&mut self, command: DebugCommand) {
        self.dispatch(Command::Debug(command));
    }

    /// Give the evaluate line the keys (Show Debugger), its text selected.
    pub(crate) fn focus_debug_evaluate(&mut self) {
        self.focus = Focus::Results;
        if !self.session.state().debug().is_some_and(|d| d.tab == DebugTab::Variables) { self.debug(DebugCommand::Tab(DebugTab::Variables)) }
        self.debug_focus = DebugFocus::Evaluate;
        self.debug_eval = Some(Cursor::at(None, true, self.session.state().debug().map_or("", |d| d.evaluate.as_str())));
    }

    fn debug_variables(&self) -> bool {
        self.session.state().debug().is_some_and(|d| matches!(d.tab, DebugTab::Variables | DebugTab::Frames) && !self.layout.debug_pane.narrow || d.tab == DebugTab::Variables)
    }

    /// Edit the evaluate line (keys and bracketed paste alike): true when it has the keys.
    pub(crate) fn debug_evaluate_edit(&mut self, command: FieldCommand) -> bool {
        if self.focus != Focus::Results || self.debug_focus != DebugFocus::Evaluate || !self.debug_shown() { return false }
        let Some(mut text) = self.session.state().debug().map(|d| d.evaluate.clone()) else { return false };
        let cursor = self.debug_eval.get_or_insert_with(|| Cursor::at(None, false, &text));
        let outcome = cursor.execute(&mut text, command.first_line());
        if outcome.changed { self.debug(DebugCommand::SetEvaluate(text)) }
        if let Some(copy) = outcome.copy { self.dispatch(Command::CopyText(copy)) }
        true
    }

    /// Keys while the debug view has the keys: true when they were its. The frames list keeps its own.
    pub(crate) fn debug_panel_key(&mut self, key: KeyEvent) -> bool {
        if !self.debug_shown() { return false }
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if alt && let KeyCode::Char(c @ '1'..='4') = key.code {
            let tabs: Vec<DebugTab> = self.session.state().debug_tabs(!self.layout.debug_pane.narrow);
            if let Some(t) = tabs.get(c as usize - '1' as usize) { self.debug(DebugCommand::Tab(*t)) }
            return true;
        }
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let order: Vec<DebugFocus> = [DebugFocus::List, DebugFocus::Evaluate, DebugFocus::Pane].into_iter().filter(|f| *f != DebugFocus::Evaluate || self.debug_variables()).collect();
            let i = order.iter().position(|f| *f == self.debug_focus).unwrap_or(0);
            let back = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
            // Past the last part (or before the first), Tab leaves the panel as elsewhere.
            if !back && i + 1 == order.len() || back && i == 0 { self.debug_focus = DebugFocus::List; return false }
            self.debug_focus = order[if back { i - 1 } else { i + 1 }];
            if self.debug_focus == DebugFocus::Evaluate { self.debug_eval = Some(Cursor::at(None, true, self.session.state().debug().map_or("", |d| d.evaluate.as_str()))) }
            if self.debug_focus == DebugFocus::Pane && self.session.state().debug().is_some_and(|d| d.pane_at.is_none()) { self.debug(DebugCommand::PaneSelect(0)) }
            return true;
        }
        match self.debug_focus {
            DebugFocus::List => false,
            DebugFocus::Evaluate => {
                match key.code {
                    KeyCode::Enter => {
                        self.debug(if alt || key.modifiers.contains(KeyModifiers::SHIFT) { DebugCommand::WatchLine } else { DebugCommand::EvaluateLine });
                        self.debug_eval = Some(Cursor::at(None, true, self.session.state().debug().map_or("", |d| d.evaluate.as_str())));
                    }
                    KeyCode::Esc => self.debug_focus = DebugFocus::List,
                    KeyCode::Down => { self.debug_focus = DebugFocus::Pane; self.debug(DebugCommand::PaneSelect(0)) }
                    // F-keys (the menu, stepping, resuming) and other unedited keys stay the keymap's.
                    KeyCode::F(_) => return false,
                    _ => match lenz_terminal_ui::command(key) {
                        Some(FieldCommand::Paste) => self.dispatch(Command::Notice("Use terminal Paste (usually Ctrl+Shift+V); bracketed paste edits the focused field".into())),
                        Some(command) => { self.debug_evaluate_edit(command); }
                        None => return false,
                    },
                }
                true
            }
            DebugFocus::Pane => {
                let n = self.session.state().debug_pane().len();
                let at = self.session.state().debug().and_then(|d| d.pane_at);
                let fold = at.and_then(|a| match self.session.state().debug_pane().get(a) { Some(PaneRow::Variable { fold, .. }) => Some(*fold), _ => None });
                match key.code {
                    KeyCode::Up if at == Some(0) && self.debug_variables() => self.debug_focus = DebugFocus::Evaluate,
                    KeyCode::Up => self.debug(DebugCommand::PaneSelect(at.map_or(0, |a| a.saturating_sub(1)))),
                    KeyCode::Down => self.debug(DebugCommand::PaneSelect(at.map_or(0, |a| (a + 1).min(n.saturating_sub(1))))),
                    KeyCode::Enter => if let Some(a) = at { self.debug(DebugCommand::PaneActivate(a)) },
                    KeyCode::Right if fold == Some(code_core::debug::Fold::Closed) => if let Some(a) = at { self.debug(DebugCommand::PaneActivate(a)) },
                    KeyCode::Left if fold == Some(code_core::debug::Fold::Open) => if let Some(a) = at { self.debug(DebugCommand::PaneActivate(a)) },
                    KeyCode::Char('c') | KeyCode::Insert if key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) => self.run(code_core::session::CommandId::CopyDebugValue),
                    KeyCode::Delete | KeyCode::Backspace => if self.session.disabled(code_core::session::CommandId::RemoveWatch).is_none()
                        && let code_core::actions::CatalogAction::Command(c) = self.session.action(code_core::session::CommandId::RemoveWatch) { self.dispatch(c) },
                    KeyCode::Esc => self.debug_focus = DebugFocus::List,
                    _ => return false,
                }
                true
            }
        }
    }

    /// A click in the second column: true when it was there.
    pub(crate) fn debug_pane_click(&mut self, x: u16, y: u16, double: bool) -> bool {
        let at = ratatui::layout::Position::new(x, y);
        let g = &self.layout.debug_pane;
        if !self.debug_shown() || !(g.area.contains(at) || g.tab_row.contains(at)) { return false }
        self.focus = Focus::Results;
        if let Some((_, t)) = g.tabs.iter().find(|(r, _)| r.contains(at)) { let t = *t; self.debug(DebugCommand::Tab(t)); return true }
        if g.tab_row.contains(at) { return true }
        if let Some(r) = g.evaluate.filter(|r| r.contains(at)) {
            self.debug_focus = DebugFocus::Evaluate;
            let text = self.session.state().debug().map(|d| d.evaluate.clone()).unwrap_or_default();
            let column = x.saturating_sub(r.x) as usize;
            let caret = lenz_content::line_edit::boundaries(&text).take_while(|b| unicode_width::UnicodeWidthStr::width(text.get(..*b).unwrap_or_default()) <= column).last().unwrap_or(0);
            self.debug_eval = Some(Cursor { caret: Some(caret), anchor: None });
            return true;
        }
        if let Some((r, i, depth)) = g.rows.iter().find(|(r, ..)| r.contains(at)).copied() {
            self.debug_focus = DebugFocus::Pane;
            // The chevron (or a double click) opens and closes.
            let on_chevron = x.saturating_sub(r.x) == 1 + 2 * depth;
            if on_chevron || double { self.debug(DebugCommand::PaneActivate(i)) } else { self.debug(DebugCommand::PaneSelect(i)) }
        }
        true
    }
}
