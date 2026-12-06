//! The text keys of an editor pane, shared by Lenz Code's terminal view and a host's [`crate::Pane`]: typing and
//! deleting, undo, clipboard, indentation and the completion list. Each caller supplies the session, how it
//! dispatches and runs commands, and whether its pane takes text input now.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use code_core::session::{Command, CommandId, Motion, Rendering, Session};
use code_core::tabs::TabId;
use code_core::text::{EditKind, SnapshotKey};

use crate::app::CMD_BACKSPACE_IS_CTRL_U;

/// What the shared key handlers need from the view that owns the keys.
pub(crate) trait Keys {
    fn session(&self) -> &Session;
    fn dispatch(&mut self, command: Command);
    fn run(&mut self, id: CommandId);
    /// The pane holds the keys and its shown text takes input (no dialog, no preview).
    fn draft_context(&self) -> bool;
}

pub(crate) fn draft_target<K: Keys + ?Sized>(k: &K) -> Option<(TabId, SnapshotKey, std::ops::Range<usize>)> {
    if !k.draft_context() { return None; }
    let state = k.session().state();
    let view = state.view(state.active()?.id())?;
    if view.edit_disabled().is_some() || matches!(view.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)) { return None; }
    let range = if let Some(selection) = view.tab().selection() { selection.range() }
        else { let start = view.snapshot().line_range(view.tab().top_line())?.start; start..start };
    Some((view.tab().id(), view.snapshot().key(), range))
}

/// Typed text replaces every selection of the focused view; the core makes it one transaction.
pub(crate) fn replace_draft_input<K: Keys + ?Sized>(k: &mut K, text: &str, kind: EditKind) -> bool {
    if draft_target(k).is_none() {
        if k.draft_context() && k.session().disabled(CommandId::Paste).is_some() { return true; }
        return false;
    }
    k.dispatch(Command::InsertText { text: text.to_owned(), kind });
    true
}

pub(crate) fn draft_key<K: Keys + ?Sized>(k: &mut K, key: KeyEvent) -> bool {
    if !k.draft_context() { return false; }
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let other = key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::META);
    match key.code {
        KeyCode::Home | KeyCode::End if !other => {
            let motion=match (control,key.code) { (true,KeyCode::Home)=>Motion::DocumentStart,(true,_)=>Motion::DocumentEnd,(false,KeyCode::Home)=>Motion::LineStart,_=>Motion::LineEnd };
            k.dispatch(if key.modifiers.contains(KeyModifiers::SHIFT){Command::Extend(motion)}else{Command::MoveCaret(motion)});
            true
        }
        KeyCode::Char('z') if control && !other => {
            if draft_target(k).is_none() { return false; }
            k.run(if key.modifiers.contains(KeyModifiers::SHIFT) { CommandId::Redo } else { CommandId::Undo });
            true
        }
        // Ctrl+Shift+V is Markdown Source / Preview, as in the GUI, not Paste.
        KeyCode::Char('x' | 'v') if control && !other && !(key.code == KeyCode::Char('v') && key.modifiers.contains(KeyModifiers::SHIFT)) => {
            if !k.session().text_input_enabled() { return false; }
            k.run(if key.code == KeyCode::Char('x') { CommandId::Cut } else { CommandId::Paste }); true
        }
        // Cmd+Backspace, where the terminal reports Cmd (the kitty keyboard protocol), deletes the lines the
        // selections touch, as in the GUI and IntelliJ's macOS keymap. Most macOS terminals send it as Ctrl+U
        // instead (iTerm2's Natural Text Editing, Ghostty), so on macOS Ctrl+U in the text does the same.
        KeyCode::Backspace if key.modifiers.contains(KeyModifiers::SUPER) && !control && !key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::META | KeyModifiers::SHIFT) => {
            if draft_target(k).is_none() { return false; }
            k.run(CommandId::DeleteLine); true
        }
        KeyCode::Char('u') if control && !other && !key.modifiers.contains(KeyModifiers::SHIFT) && CMD_BACKSPACE_IS_CTRL_U => {
            if draft_target(k).is_none() { return false; }
            k.run(CommandId::DeleteLine); true
        }
        // Ctrl (where the terminal reports it with Backspace) or Alt deletes to the word stop, as IntelliJ's
        // Ctrl+Backspace / Ctrl+Delete; a Ctrl+Backspace sent as Ctrl+H or Ctrl+W stays that key's command.
        KeyCode::Backspace | KeyCode::Delete if !key.modifiers.intersects(KeyModifiers::SUPER | KeyModifiers::META) => {
            if draft_target(k).is_none() { return false; }
            let word = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            k.dispatch(Command::Delete { backward: key.code == KeyCode::Backspace, word }); true
        }
        KeyCode::Enter if !control && !other => {
            let newline = k.session().state().active().and_then(|t| k.session().state().view(t.id())).map_or("\n", |v| v.input_newline());
            replace_draft_input(k, newline, EditKind::Typing)
        }
        // Tab indents what is selected (or inserts the file's step); Shift+Tab, sent as BackTab or Tab+Shift,
        // takes a step back. A completion popup took the key before this.
        KeyCode::Tab | KeyCode::BackTab if !control && !key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::META) => {
            if draft_target(k).is_none() { return false; }
            let outdent = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
            k.run(if outdent { CommandId::OutdentSelection } else { CommandId::IndentSelection });
            true
        }
        KeyCode::Char(character) if !control && !other && !character.is_control() => replace_draft_input(k, &character.to_string(), EditKind::Typing),
        _ => false,
    }
}

/// Ctrl+Space (or the terminal's NUL for it) asks for completion; while its popup shows, it takes Up/Down/Page
/// keys, Tab/Enter (accept) and Esc. Every other key, punctuation included, types as usual.
pub(crate) fn completion_key<K: Keys + ?Sized>(k: &mut K, key: KeyEvent) -> bool {
    if !k.draft_context() { return false; }
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let other = key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::SUPER | KeyModifiers::META);
    if !other && (key.code == KeyCode::Null || (control && key.code == KeyCode::Char(' '))) { k.run(CommandId::Completion); return true; }
    // The quick-fix list takes the same keys while it shows.
    if !control && !other && k.session().state().code_actions().is_some() {
        let command = match key.code {
            KeyCode::Up => Command::MoveCodeAction(-1),
            KeyCode::Down => Command::MoveCodeAction(1),
            KeyCode::PageUp => Command::MoveCodeAction(-(crate::render::COMPLETION_ROWS as isize)),
            KeyCode::PageDown => Command::MoveCodeAction(crate::render::COMPLETION_ROWS as isize),
            KeyCode::Enter | KeyCode::Tab => Command::ApplyCodeAction,
            KeyCode::Esc => Command::CloseCodeActions,
            _ => return false,
        };
        k.dispatch(command);
        return true;
    }
    if !control && !other && key.code == KeyCode::Esc && k.session().state().completion().is_none() && k.session().state().signature_help().is_some() {
        k.dispatch(Command::CloseSignature);
        return true;
    }
    if control || other || k.session().state().completion().is_none() { return false; }
    let command = match key.code {
        KeyCode::Up => Command::MoveCompletion(-1),
        KeyCode::Down => Command::MoveCompletion(1),
        KeyCode::PageUp => Command::MoveCompletion(-(crate::render::COMPLETION_ROWS as isize)),
        KeyCode::PageDown => Command::MoveCompletion(crate::render::COMPLETION_ROWS as isize),
        KeyCode::Enter | KeyCode::Tab => Command::AcceptCompletion,
        KeyCode::Esc => Command::CloseCompletion,
        _ => return false,
    };
    k.dispatch(command);
    true
}


/// A host's pane: its keys reach the session through the same handlers, and only [`CommandId::hosted`] commands
/// run. The effects of everything dispatched are gathered for the host (the clipboard text above all).
struct Hosted<'a> {
    session: &'a mut Session,
    effect: code_core::session::Effect,
}

impl Keys for Hosted<'_> {
    fn session(&self) -> &Session { self.session }
    fn dispatch(&mut self, command: Command) {
        let effect = self.session.dispatch(command);
        self.effect.repaint |= effect.repaint;
        if effect.copy.is_some() { (self.effect.copy, self.effect.copy_ticket) = (effect.copy, effect.copy_ticket); }
    }
    fn run(&mut self, id: CommandId) {
        use code_core::actions::CatalogAction;
        if !id.hosted() { return; }
        match self.session.action(id) {
            CatalogAction::Disabled(why) => self.dispatch(Command::Notice(why.into())),
            CatalogAction::Command(command) => self.dispatch(command),
            _ => {}
        }
    }
    fn draft_context(&self) -> bool {
        let state = self.session.state();
        self.session.text_input_enabled() && self.session.vim_insert_allowed()
            && state.active().and_then(|t| state.view(t.id())).is_some_and(|v| !matches!(v.rendering(), Some(Rendering::Preview(_) | Rendering::Pending)))
    }
}

/// A key for the host's focused pane, as Lenz Code's text takes it: Vim keys, the completion list, typing and
/// editing keys, the keymap's editing commands, caret motions and scrolling. `None`: the pane does not use the key,
/// so the host may. Keys that would open Lenz Code's tabs, panels or prompts are not used.
pub(crate) fn pane_key(session: &mut Session, key: KeyEvent) -> Option<code_core::session::Effect> {
    if key.kind == crossterm::event::KeyEventKind::Release { return None; }
    let mut k = Hosted { session, effect: Default::default() };
    let press = crate::app::key_press(key).map(|mut press| {
        if let KeyCode::Char(c) = key.code { press.key = c.to_string(); press.shift = false; }
        press
    });
    if let Some(press) = press.filter(|press| k.session.vim_handles(press)) {
        k.dispatch(Command::VimKey(press));
        return Some(k.effect);
    }
    if completion_key(&mut k, key) || draft_key(&mut k, key) { return Some(k.effect); }
    if let Some(id) = crate::app::key_press(key).and_then(|press| k.session.host_key_command(&press)) {
        k.run(id);
        return Some(k.effect);
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    if key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::META) { return None; }
    let page = k.session.state().text_size(k.session.state().focused_pane()).map_or(20, |(_, rows)| rows.max(1)) as isize;
    let motion = match key.code {
        KeyCode::Left if ctrl => Some(Motion::WordLeft),
        KeyCode::Right if ctrl => Some(Motion::WordRight),
        KeyCode::Left => Some(Motion::Left),
        KeyCode::Right => Some(Motion::Right),
        KeyCode::Up if !ctrl => Some(Motion::Up),
        KeyCode::Down if !ctrl => Some(Motion::Down),
        _ => None,
    };
    let command = match (key.code, ctrl) {
        _ if motion.is_some() => motion.map(|m| if shift { Command::Extend(m) } else { Command::MoveCaret(m) }),
        (KeyCode::Up, true) => Some(Command::ScrollRows(-1)),
        (KeyCode::Down, true) => Some(Command::ScrollRows(1)),
        (KeyCode::PageUp, _) => Some(Command::ScrollRows(-page)),
        (KeyCode::PageDown, _) => Some(Command::ScrollRows(page)),
        (KeyCode::Char('a'), true) => { k.run(CommandId::SelectAll); return Some(k.effect); }
        (KeyCode::Char('c'), true) => { k.run(CommandId::Copy); return Some(k.effect); }
        (KeyCode::Esc, false) if k.session.state().documentation().is_some() => Some(Command::CloseDocumentation),
        (KeyCode::Esc, false) if k.session.disabled(CommandId::CollapseSelections).is_none() => { k.run(CommandId::CollapseSelections); return Some(k.effect); }
        _ => None,
    };
    k.dispatch(command?);
    Some(k.effect)
}

/// Pasted text (a bracketed paste) for the host's focused pane; `None` when the pane takes no text now.
pub(crate) fn pane_paste(session: &mut Session, text: &str) -> Option<code_core::session::Effect> {
    let mut k = Hosted { session, effect: Default::default() };
    replace_draft_input(&mut k, text, EditKind::Paste).then_some(k.effect)
}
