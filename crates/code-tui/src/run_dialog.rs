//! The Run/Debug Configurations dialog in a terminal: the core's [`code_core::session::RunDialog`] as the desktop
//! draws it, a tree of configurations by kind beside the selected one's labelled fields, and the buttons below. Keys:
//! Tab moves between the tree and the fields, the arrows move within them (Right and Left show and fold the projects inside
//! another one), Alt+Down or F4 chooses a value (Enter and Space too, where nothing can be typed), Insert (or
//! Ctrl+N) adds, Space ticks a compound's configurations, Delete removes, Ctrl+D copies, Enter is OK and Esc Cancel; Alt+R runs, Alt+D debugs, Alt+A applies,
//! Alt+I imports from RubyMine and Alt+O opens the file.
use crate::app::{App, Modal, Prompt};
use code_core::run_config::NAME;
use code_core::session::{Choice, Command, DialogButton, DialogCommand, FieldId, FieldInput, FieldView};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lenz_content::field_edit::{Command as FieldCommand, Cursor};
use ratatui::layout::Rect;

/// What has the keys in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunFocus {
    Tree,
    Field(FieldId),
    /// A compound's list of configurations.
    Members,
}

impl RunFocus {
    pub(crate) fn of(field: &FieldView) -> Self {
        if field.input == FieldInput::Members { Self::Members } else { Self::Field(field.id) }
    }
}

/// Where the dialog's parts were drawn, for clicks.
#[derive(Default)]
pub(crate) struct RunGeometry {
    /// The tree's rows, and what a click on each does.
    pub tree: Vec<(Rect, Option<DialogCommand>)>,
    /// The chevrons of rows with others inside them: the tool's index, and whether those show.
    pub chevrons: Vec<(Rect, usize, bool)>,
    pub fields: Vec<(Rect, FieldId, Option<Rect>)>,
    pub buttons: Vec<(Rect, DialogButton)>,
    pub tools: Vec<(Rect, Tool)>,
    /// The menu of +: its box, and its choices in view with their indices.
    pub menu: Rect,
    pub kinds: Vec<(Rect, usize, Choice)>,
    /// A field's open list: its box and its rows (row, index among those shown).
    pub picker: Option<Rect>,
    pub picker_rows: Vec<(Rect, usize)>,
    /// A compound's list: its rows in view with their indices.
    pub members: Vec<(Rect, usize)>,
    /// Of the list in front (the menu of +, a field's open list, a compound's): its first row in view, how many it has, and
    /// how many there is room for.
    pub first: usize,
    pub total: usize,
    pub fits: usize,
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
            let focus = match self.session.state().run_dialog() {
                Some(d) if d.kind().is_some() => RunFocus::Field(NAME.key),
                Some(d) if d.tool().is_some() => d.fields().first().map_or(RunFocus::Tree, RunFocus::of),
                _ => RunFocus::Tree,
            };
            self.opening_run_dialog = true;
            self.prompt(Prompt::RunDialog { focus, adding: None, member: 0, top: None });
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
        let text = match focus { RunFocus::Field(id) => self.run_value(id), RunFocus::Tree | RunFocus::Members => String::new() };
        if let Some(m) = self.modal.as_mut() && let Prompt::RunDialog { focus: f, .. } = &mut m.kind {
            *f = focus;
            m.editors[0] = Some(Cursor::at(None, true, &text));
        }
    }

    fn dialog_command(&mut self, command: DialogCommand) {
        // Another configuration's list starts at its top.
        if matches!(command, DialogCommand::Select(_) | DialogCommand::Step(_) | DialogCommand::Add { .. } | DialogCommand::Copy | DialogCommand::Remove) { self.run_member(0, None) }
        // An open list shows its highlighted row again.
        if let Some(Modal { kind: Prompt::RunDialog { top, .. }, .. }) = self.modal.as_mut() && matches!(command, DialogCommand::OpenPicker(_) | DialogCommand::PickerSelect(_) | DialogCommand::PickerFilter(_)) { *top = None }
        self.dispatch(Command::RunDialog(command));
    }

    /// Highlight row `at` of the compound's list, the list's first row being `first` (`None`: `at` comes into view).
    fn run_member(&mut self, at: usize, first: Option<usize>) {
        if let Some(Modal { kind: Prompt::RunDialog { member, top, .. }, .. }) = self.modal.as_mut() { *member = at; *top = first }
    }

    /// Open the menu of + with choice `at` highlighted, or close it.
    fn run_menu(&mut self, at: Option<usize>) {
        if let Some(Modal { kind: Prompt::RunDialog { adding, top, .. }, .. }) = self.modal.as_mut() { *adding = at; *top = None }
    }

    /// The wheel over the dialog scrolls the list in front: true when the dialog is open.
    pub(crate) fn run_dialog_wheel(&mut self, down: bool) -> bool {
        let Some(Modal { kind: Prompt::RunDialog { top, .. }, .. }) = self.modal.as_mut() else { return false };
        let g = &self.layout.run_dialog;
        // Several turns can come before the next frame.
        let first = top.unwrap_or(g.first);
        *top = Some(if down { (first + 3).min(g.total.saturating_sub(g.fits)) } else { first.saturating_sub(3) });
        true
    }

    /// How many rows the compound's list has.
    fn run_members(&self) -> usize {
        self.session.state().run_dialog().map_or(0, |d| d.members().len())
    }

    /// The rows of the menu of +.
    fn run_choices(&self) -> Vec<Choice> {
        self.session.state().run_dialog().map(|d| d.choices()).unwrap_or_default()
    }

    /// Add a configuration of the menu's `choice`, its name ready to type.
    fn run_add(&mut self, choice: Choice) {
        self.dialog_command(DialogCommand::Add { kind: choice.kind, folder: choice.folder });
        self.run_focus(RunFocus::Field(NAME.key));
    }

    /// The field that `focus` is on, where its value comes from its list alone.
    fn run_listed(&self, focus: RunFocus) -> Option<FieldId> {
        self.session.state().run_dialog()?.fields().iter().find(|f| f.input == FieldInput::Listed && RunFocus::of(f) == focus).map(|f| f.id)
    }

    fn run_order(&self) -> Vec<RunFocus> {
        let mut order = vec![RunFocus::Tree];
        if let Some(d) = self.session.state().run_dialog() { order.extend(d.fields().iter().map(RunFocus::of)) }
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
        if matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::RunDialog { focus, .. }) if self.run_listed(*focus).is_some()) { return true }
        let Some(Modal { kind: Prompt::RunDialog { focus: RunFocus::Field(id), adding: None, .. }, editors, .. }) = self.modal.as_mut() else { return false };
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
        let Some(Modal { kind: Prompt::RunDialog { focus, adding, member, .. }, .. }) = self.modal.as_ref() else { return false };
        let (focus, adding, member) = (*focus, *adding, *member);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(at) = adding {
            match key.code {
                KeyCode::Up => self.run_menu(Some(at.saturating_sub(1))),
                KeyCode::Down => self.run_menu(Some((at + 1).min(self.run_choices().len().saturating_sub(1)))),
                KeyCode::Home => self.run_menu(Some(0)),
                KeyCode::End => self.run_menu(Some(self.run_choices().len().saturating_sub(1))),
                KeyCode::Enter => { self.run_menu(None); if let Some(choice) = self.run_choices().into_iter().nth(at) { self.run_add(choice) } }
                KeyCode::Esc => self.run_menu(None),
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
            KeyCode::Enter | KeyCode::Char(' ') if let Some(id) = self.run_listed(focus) => { self.dialog_command(DialogCommand::OpenPicker(id)); return true }
            KeyCode::Enter => { self.dialog_command(DialogCommand::Press(DialogButton::Ok)); return true }
            KeyCode::Tab | KeyCode::BackTab => {
                let order = self.run_order();
                let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                let back = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
                self.run_focus(order[if back { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() }]);
                return true;
            }
            KeyCode::Insert => { self.run_menu(Some(0)); return true }
            KeyCode::Char('n') if ctrl => { self.run_menu(Some(0)); return true }
            KeyCode::Char('d') if ctrl => { self.dialog_command(DialogCommand::Copy); self.run_focus(RunFocus::Field(NAME.key)); return true }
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
                let tool = self.session.state().run_dialog().and_then(|d| d.tool());
                match key.code {
                    KeyCode::Up | KeyCode::Down => self.dialog_command(DialogCommand::Step(key.code == KeyCode::Down)),
                    KeyCode::Left | KeyCode::Right => if let Some(i) = tool { self.dialog_command(DialogCommand::Fold(i, key.code == KeyCode::Right)) },
                    KeyCode::Delete | KeyCode::Backspace => self.dialog_command(DialogCommand::Remove),
                    _ => {}
                }
            }
            RunFocus::Members => {
                let last = self.run_members().saturating_sub(1);
                let (at, page) = (member.min(last), self.layout.run_dialog.fits.max(1));
                match key.code {
                    KeyCode::Up => self.run_member(at.saturating_sub(1), None),
                    KeyCode::Down => self.run_member((at + 1).min(last), None),
                    KeyCode::PageUp => self.run_member(at.saturating_sub(page), None),
                    KeyCode::PageDown => self.run_member((at + page).min(last), None),
                    KeyCode::Home => self.run_member(0, None),
                    KeyCode::End => self.run_member(last, None),
                    KeyCode::Char(' ') => self.dialog_command(DialogCommand::ToggleMember(at)),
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
            let hit = g.kinds.iter().find(|(r, ..)| r.contains(at)).map(|(.., choice)| choice.clone());
            // A heading does nothing; outside, the menu closes.
            if hit.is_none() && g.menu.contains(at) { return true }
            self.run_menu(None);
            if let Some(choice) = hit { self.run_add(choice) }
            return true;
        }
        if let Some(open) = self.session.state().run_dialog().and_then(|d| d.picker.as_ref()).map(|p| p.field) {
            if let Some((_, i)) = g.picker_rows.iter().find(|(r, _)| r.contains(at)) { let i = *i; self.dialog_command(DialogCommand::PickerChoose(Some(i))); return true }
            if g.picker.is_some_and(|r| r.contains(at)) { return true }
            self.dialog_command(DialogCommand::ClosePicker);
            // The field that opened it closes it.
            let listed = self.run_listed(RunFocus::Field(open)).is_some();
            if self.layout.run_dialog.fields.iter().any(|(r, id, c)| *id == open && (c.is_some_and(|c| c.contains(at)) || listed && r.contains(at))) { return true }
        }
        let g = &self.layout.run_dialog;
        if let Some((_, b)) = g.buttons.iter().find(|(r, _)| r.contains(at)) { let b = *b; self.dialog_command(DialogCommand::Press(b)); return true }
        if let Some((_, t)) = g.tools.iter().find(|(r, _)| r.contains(at)) {
            match *t {
                Tool::Add => self.run_menu(Some(0)),
                Tool::Remove => self.dialog_command(DialogCommand::Remove),
                Tool::Copy => { self.dialog_command(DialogCommand::Copy); self.run_focus(RunFocus::Field(NAME.key)) }
                Tool::Import => self.dialog_command(DialogCommand::ImportRubyMine),
                Tool::File => self.dialog_command(DialogCommand::OpenFile),
            }
            return true;
        }
        if let Some(&(_, tool, open)) = g.chevrons.iter().find(|(r, ..)| r.contains(at)) {
            self.dialog_command(DialogCommand::Fold(tool, !open));
            self.run_focus(RunFocus::Tree);
            return true;
        }
        if let Some((_, command)) = g.tree.iter().find(|(r, _)| r.contains(at)).cloned() {
            if let Some(command) = command { self.dialog_command(command) }
            self.run_focus(RunFocus::Tree);
            return true;
        }
        if let Some(&(_, i)) = g.members.iter().find(|(r, _)| r.contains(at)) {
            let first = g.first;
            self.dialog_command(DialogCommand::ToggleMember(i));
            self.run_member(i, Some(first));
            self.run_focus(RunFocus::Members);
            return true;
        }
        if let Some((field, id, choice)) = g.fields.iter().find(|(r, _, c)| r.contains(at) || c.is_some_and(|c| c.contains(at))).cloned() {
            self.run_focus(RunFocus::Field(id));
            if choice.is_some_and(|c| c.contains(at)) || self.run_listed(RunFocus::Field(id)).is_some() { self.dialog_command(DialogCommand::OpenPicker(id)); return true }
            let text = self.run_value(id);
            let column = (x.saturating_sub(field.x)) as usize;
            let caret = lenz_content::line_edit::boundaries(&text).take_while(|b| unicode_width::UnicodeWidthStr::width(text.get(..*b).unwrap_or_default()) <= column).last().unwrap_or(0);
            if choice.is_none_or(|c| !c.contains(at)) && let Some(m) = self.modal.as_mut() { m.editors[0] = Some(Cursor { caret: Some(caret), anchor: None }) }
            return true;
        }
        true
    }
}
