//! The Run/Debug Configurations dialog in a terminal: the core's [`code_core::session::RunDialog`] as the desktop
//! draws it, a tree of configurations by kind beside the selected one's labelled fields, and the buttons below. Keys:
//! Tab moves between the tree and the fields, the arrows move within them, Alt+Down chooses a value, Insert (or
//! Ctrl+N) adds, Delete removes, Ctrl+D copies, Enter is OK and Esc Cancel; Alt+R runs, Alt+D debugs, Alt+A applies,
//! Alt+I imports from RubyMine and Alt+O opens the file.
use crate::app::{App, Modal, Prompt};
use code_core::run_config::Kind;
use code_core::session::{Command, DialogButton, DialogCommand, FieldId, FieldInput};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lenz_content::field_edit::{Command as FieldCommand, Cursor};
use ratatui::layout::Rect;

/// What has the keys in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunFocus {
    Tree,
    Field(FieldId),
}

/// Where the dialog's parts were drawn, for clicks.
#[derive(Default)]
pub(crate) struct RunGeometry {
    pub tree: Vec<(Rect, Option<usize>)>,
    pub fields: Vec<(Rect, FieldId, Option<Rect>)>,
    pub buttons: Vec<(Rect, DialogButton)>,
    pub tools: Vec<(Rect, Tool)>,
    pub kinds: Vec<(Rect, Kind)>,
    /// A field's open list: its box and its rows (row, index among those shown).
    pub picker: Option<Rect>,
    pub picker_rows: Vec<(Rect, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Add,
    Remove,
    Copy,
    Import,
    File,
}

impl App {
    /// Open or close the dialog with the core's.
    pub(crate) fn sync_run_dialog(&mut self) {
        if self.opening_run_dialog { return }
        let open = self.session.state().run_dialog().is_some();
        let shown = matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { .. }));
        if open && !shown && self.modal.is_none() {
            let focus = if self.session.state().run_dialog().is_some_and(|d| d.selected().is_some()) { RunFocus::Field(FieldId::Name) } else { RunFocus::Tree };
            self.opening_run_dialog = true;
            self.prompt(Prompt::RunDialog { focus, adding: None });
            self.opening_run_dialog = false;
            self.run_focus(focus);
        } else if !open && shown {
            self.modal = None;
        }
    }

    fn run_value(&self, id: FieldId) -> String {
        self.session.state().run_dialog().map(|d| d.value(id).to_owned()).unwrap_or_default()
    }

    /// Move the keys to `focus`, its text selected.
    pub(crate) fn run_focus(&mut self, focus: RunFocus) {
        let text = match focus { RunFocus::Field(id) => self.run_value(id), RunFocus::Tree => String::new() };
        if let Some(m) = self.modal.as_mut() && let Prompt::RunDialog { focus: f, .. } = &mut m.kind {
            *f = focus;
            m.editors[0] = Some(Cursor::at(None, true, &text));
        }
    }

    fn dialog_command(&mut self, command: DialogCommand) {
        self.dispatch(Command::RunDialog(command));
    }

    fn run_order(&self) -> Vec<RunFocus> {
        let mut order = vec![RunFocus::Tree];
        if let Some(d) = self.session.state().run_dialog() { order.extend(d.fields().into_iter().map(|f| RunFocus::Field(f.id))) }
        order
    }

    /// Edit the focused field's text (keys and bracketed paste alike).
    pub(crate) fn run_dialog_edit(&mut self, command: FieldCommand) -> bool {
        // A field's open list takes what is typed or pasted, to narrow it.
        if matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { .. }))
            && let Some(mut filter) = self.session.state().run_dialog().and_then(|d| d.picker.as_ref()).map(|p| p.filter.clone()) {
            let mut cursor = Cursor::at(None, false, &filter);
            if cursor.execute(&mut filter, command.first_line()).changed { self.dialog_command(DialogCommand::PickerFilter(filter)) }
            return true;
        }
        let Some(Modal { kind: Prompt::RunDialog { focus: RunFocus::Field(id), adding: None }, editors, .. }) = self.modal.as_mut() else { return false };
        let id = *id;
        let mut text = self.session.state().run_dialog().map(|d| d.value(id).to_owned()).unwrap_or_default();
        let cursor = editors[0].get_or_insert_with(|| Cursor::at(None, false, &text));
        let outcome = cursor.execute(&mut text, command.first_line());
        if outcome.changed { self.dialog_command(DialogCommand::SetField(id, text)) }
        if let Some(copy) = outcome.copy { self.dispatch(Command::CopyText(copy)) }
        true
    }

    /// Keys for the dialog: true when it is open.
    pub(crate) fn run_dialog_key(&mut self, key: KeyEvent) -> bool {
        let Some(Modal { kind: Prompt::RunDialog { focus, adding }, .. }) = self.modal.as_ref() else { return false };
        let (focus, adding) = (*focus, *adding);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let set_adding = |app: &mut Self, at: Option<usize>| if let Some(Modal { kind: Prompt::RunDialog { adding, .. }, .. }) = app.modal.as_mut() { *adding = at };
        if let Some(at) = adding {
            match key.code {
                KeyCode::Up => set_adding(self, Some(at.saturating_sub(1))),
                KeyCode::Down => set_adding(self, Some((at + 1).min(Kind::ALL.len() - 1))),
                KeyCode::Enter => { set_adding(self, None); self.dialog_command(DialogCommand::Add(Kind::ALL[at])); self.run_focus(RunFocus::Field(FieldId::Name)); }
                KeyCode::Esc => set_adding(self, None),
                _ => {}
            }
            return true;
        }
        // A field's open list: the arrows move, Enter sets, Escape closes; typing narrows it.
        if let Some(p) = self.session.state().run_dialog().and_then(|d| d.picker.clone()) {
            let n = p.shown().len();
            match key.code {
                KeyCode::Up => self.dialog_command(DialogCommand::PickerSelect(p.at.saturating_sub(1))),
                KeyCode::Down => self.dialog_command(DialogCommand::PickerSelect((p.at + 1).min(n.saturating_sub(1)))),
                KeyCode::PageUp => self.dialog_command(DialogCommand::PickerSelect(p.at.saturating_sub(9))),
                KeyCode::PageDown => self.dialog_command(DialogCommand::PickerSelect((p.at + 9).min(n.saturating_sub(1)))),
                KeyCode::Enter => self.dialog_command(DialogCommand::PickerChoose(None)),
                KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab => self.dialog_command(DialogCommand::ClosePicker),
                _ => if let Some(command) = lenz_terminal_ui::command(key).filter(|c| *c != FieldCommand::Paste) { self.run_dialog_edit(command); },
            }
            return true;
        }
        match key.code {
            KeyCode::Esc => { self.dialog_command(DialogCommand::Press(DialogButton::Cancel)); return true }
            KeyCode::Enter => { self.dialog_command(DialogCommand::Press(DialogButton::Ok)); return true }
            KeyCode::Tab | KeyCode::BackTab => {
                let order = self.run_order();
                let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                let back = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
                self.run_focus(order[if back { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() }]);
                return true;
            }
            KeyCode::Insert => { set_adding(self, Some(0)); return true }
            KeyCode::Char('n') if ctrl => { set_adding(self, Some(0)); return true }
            KeyCode::Char('d') if ctrl => { self.dialog_command(DialogCommand::Copy); self.run_focus(RunFocus::Field(FieldId::Name)); return true }
            KeyCode::Char(c) if alt => {
                match c.to_ascii_lowercase() {
                    'r' => self.dialog_command(DialogCommand::Press(DialogButton::Run)),
                    'd' => self.dialog_command(DialogCommand::Press(DialogButton::Debug)),
                    'a' => self.dialog_command(DialogCommand::Press(DialogButton::Apply)),
                    'i' => self.dialog_command(DialogCommand::ImportRubyMine),
                    'o' => self.dialog_command(DialogCommand::OpenFile),
                    _ => {}
                }
                return true;
            }
            _ => {}
        }
        match focus {
            RunFocus::Tree => {
                let Some(d) = self.session.state().run_dialog() else { return true };
                let entries: Vec<usize> = d.tree().into_iter().filter_map(|r| r.entry).collect();
                let at = entries.iter().position(|e| Some(*e) == d.selected());
                match key.code {
                    KeyCode::Up | KeyCode::Down => {
                        let next = match (at, key.code) {
                            (Some(a), KeyCode::Up) => a.saturating_sub(1),
                            (Some(a), _) => (a + 1).min(entries.len().saturating_sub(1)),
                            (None, _) => 0,
                        };
                        if let Some(&e) = entries.get(next) { self.dialog_command(DialogCommand::Select(e)) }
                    }
                    KeyCode::Delete | KeyCode::Backspace => self.dialog_command(DialogCommand::Remove),
                    _ => {}
                }
            }
            RunFocus::Field(id) => {
                let listed = self.session.state().run_dialog().and_then(|d| d.fields().into_iter().find(|f| f.id == id)).is_some_and(|f| !matches!(f.input, FieldInput::Text));
                if listed && (alt && key.code == KeyCode::Down || key.code == KeyCode::F(4)) {
                    self.dialog_command(DialogCommand::OpenPicker(id));
                    return true;
                }
                if matches!(key.code, KeyCode::Up | KeyCode::Down) {
                    let order = self.run_order();
                    let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                    let next = if key.code == KeyCode::Up { i.saturating_sub(1).max(1) } else { (i + 1).min(order.len() - 1) };
                    self.run_focus(order[next]);
                    return true;
                }
                if let Some(command) = lenz_terminal_ui::command(key) {
                    if command == FieldCommand::Paste {
                        self.dispatch(Command::Notice("Use terminal Paste (usually Ctrl+Shift+V); bracketed paste edits the focused field".into()));
                    } else {
                        self.run_dialog_edit(command);
                    }
                }
            }
        }
        true
    }

    /// A click in the dialog.
    pub(crate) fn run_dialog_click(&mut self, x: u16, y: u16) -> bool {
        if !matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { .. })) { return false }
        let at = ratatui::layout::Position::new(x, y);
        let g = &self.layout.run_dialog;
        let adding = matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { adding: Some(_), .. }));
        if adding {
            let kind = g.kinds.iter().find(|(r, _)| r.contains(at)).map(|(_, k)| *k);
            if let Some(Modal { kind: Prompt::RunDialog { adding, .. }, .. }) = self.modal.as_mut() { *adding = None }
            if let Some(kind) = kind { self.dialog_command(DialogCommand::Add(kind)); self.run_focus(RunFocus::Field(FieldId::Name)); }
            return true;
        }
        if self.session.state().run_dialog().is_some_and(|d| d.picker.is_some()) {
            if let Some((_, i)) = g.picker_rows.iter().find(|(r, _)| r.contains(at)) { let i = *i; self.dialog_command(DialogCommand::PickerChoose(Some(i))); return true }
            if g.picker.is_some_and(|r| r.contains(at)) { return true }
            self.dialog_command(DialogCommand::ClosePicker);
        }
        let g = &self.layout.run_dialog;
        if let Some((_, b)) = g.buttons.iter().find(|(r, _)| r.contains(at)) { let b = *b; self.dialog_command(DialogCommand::Press(b)); return true }
        if let Some((_, t)) = g.tools.iter().find(|(r, _)| r.contains(at)) {
            match *t {
                Tool::Add => if let Some(Modal { kind: Prompt::RunDialog { adding, .. }, .. }) = self.modal.as_mut() { *adding = Some(0) },
                Tool::Remove => self.dialog_command(DialogCommand::Remove),
                Tool::Copy => { self.dialog_command(DialogCommand::Copy); self.run_focus(RunFocus::Field(FieldId::Name)) }
                Tool::Import => self.dialog_command(DialogCommand::ImportRubyMine),
                Tool::File => self.dialog_command(DialogCommand::OpenFile),
            }
            return true;
        }
        if let Some((_, entry)) = g.tree.iter().find(|(r, _)| r.contains(at)) {
            if let Some(e) = *entry { self.dialog_command(DialogCommand::Select(e)) }
            self.run_focus(RunFocus::Tree);
            return true;
        }
        if let Some((field, id, choice)) = g.fields.iter().find(|(r, _, c)| r.contains(at) || c.is_some_and(|c| c.contains(at))).cloned() {
            self.run_focus(RunFocus::Field(id));
            if choice.is_some_and(|c| c.contains(at)) { self.dialog_command(DialogCommand::OpenPicker(id)); return true }
            let text = self.run_value(id);
            let column = (x.saturating_sub(field.x)) as usize;
            let caret = lenz_content::line_edit::boundaries(&text).take_while(|b| unicode_width::UnicodeWidthStr::width(text.get(..*b).unwrap_or_default()) <= column).last().unwrap_or(0);
            if choice.is_none_or(|c| !c.contains(at)) && let Some(m) = self.modal.as_mut() { m.editors[0] = Some(Cursor { caret: Some(caret), anchor: None }) }
            return true;
        }
        true
    }
}
