//! The Language Tools page in a terminal: the core's [`code_core::session::ToolsPage`] as the desktop draws it, a row for
//! each tool with its state and button, and under them what is said about the row in use. Keys: the arrows, Home and End
//! choose a row, Enter does what its button says, C cancels, A changes between the project's languages and all, R chooses
//! what it runs on, Tab goes to the text and back, Ctrl+C copies that, and Esc leaves the text, then the page.
use crate::app::{App, Modal, Prompt};
use code_core::session::{Command, ToolsCommand};
use code_core::tools::ToolButton;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};

pub(crate) struct ToolRow {
    pub area: Rect,
    pub index: usize,
    /// As drawn, for tests.
    #[cfg(test)]
    pub drawn: (bool, String, String),
    pub button: Option<(Rect, ToolButton)>,
}

/// Where the page's parts were drawn, for clicks.
#[derive(Default)]
pub(crate) struct ToolsGeometry {
    pub area: Rect,
    /// Each with whether it is for all languages.
    pub tabs: Vec<(Rect, bool)>,
    pub rows: Vec<ToolRow>,
    /// The first row in view, and how many there is room for.
    pub first: usize,
    pub fits: usize,
    /// The text about the row: its first line in view, how many show, and how many it has.
    pub detail: Rect,
    pub line: usize,
    pub visible: usize,
    pub lines: usize,
}

impl App {
    /// Open or close the page with the core's, and what it runs on over it.
    pub(crate) fn sync_tools_page(&mut self) {
        if self.opening_run_dialog { return }
        let open = self.session.state().tools().is_some();
        let shown = matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::Tools { .. }));
        let next = if open && (shown || self.modal.is_none()) && self.session.state().server_runtime().is_some() { Prompt::ServerRuntime }
            else if open && self.modal.is_none() { Prompt::Tools { top: None, line: 0 } }
            else { if !open && shown { self.modal = None } return };
        self.opening_run_dialog = true;
        self.prompt(next);
        self.opening_run_dialog = false;
    }

    fn tools(&mut self, command: ToolsCommand) {
        // Another row's text starts at its beginning, and the row comes into view.
        if matches!(command, ToolsCommand::Select(_) | ToolsCommand::All(_)) { self.tools_scroll(None, 0) }
        self.dispatch(Command::Tools(command));
    }

    /// Show the rows from `first` (`None`: the one in use comes into view), and the text from line `at`.
    pub(crate) fn tools_scroll(&mut self, first: Option<usize>, at: usize) {
        if let Some(Modal { kind: Prompt::Tools { top, line }, .. }) = self.modal.as_mut() { (*top, *line) = (first, at) }
    }

    /// Keys for the page: true when it is open.
    pub(crate) fn tools_key(&mut self, key: KeyEvent) -> bool {
        let Some(Modal { kind: Prompt::Tools { top, line }, .. }) = self.modal.as_ref() else { return false };
        let (top, line) = (*top, *line);
        let Some(page) = self.session.state().tools() else { return true };
        let (reading, all, g) = (page.reading, page.all, &self.layout.tools);
        let (at, last, step) = if reading { (line, g.lines.saturating_sub(g.visible), g.visible) } else { (page.at, page.rows.len().saturating_sub(1), g.fits) };
        let to = match key.code {
            KeyCode::Up => Some(at.saturating_sub(1)),
            KeyCode::Down => Some((at + 1).min(last)),
            KeyCode::PageUp => Some(at.saturating_sub(step.max(1))),
            KeyCode::PageDown => Some((at + step.max(1)).min(last)),
            KeyCode::Home => Some(0),
            KeyCode::End => Some(last),
            _ => None,
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (to, key.code) {
            (Some(to), _) if reading => self.tools_scroll(top, to),
            (Some(to), _) => self.tools(ToolsCommand::Select(to)),
            (_, KeyCode::Char('c')) if ctrl => { let text = page.detail.clone(); self.dispatch(Command::CopyText(text)) }
            _ if ctrl || key.modifiers.contains(KeyModifiers::ALT) => {}
            (_, KeyCode::Enter) => self.tools(ToolsCommand::Press),
            (_, KeyCode::Char('c' | 'C')) => self.tools(ToolsCommand::Cancel),
            (_, KeyCode::Char('a' | 'A')) => self.tools(ToolsCommand::All(!all)),
            (_, KeyCode::Char('r' | 'R')) => self.tools(ToolsCommand::Runtime),
            (_, KeyCode::Tab | KeyCode::BackTab) => self.tools(ToolsCommand::Read(!reading)),
            (_, KeyCode::Esc) if reading => self.tools(ToolsCommand::Read(false)),
            (_, KeyCode::Esc) => self.tools(ToolsCommand::Close),
            _ => {}
        }
        true
    }

    /// A click on the page: true when it is open. One outside closes it.
    pub(crate) fn tools_click(&mut self, x: u16, y: u16) -> bool {
        let Some(Modal { kind: Prompt::Tools { line, .. }, .. }) = self.modal.as_ref() else { return false };
        let (at, line, g, chosen) = (Position::new(x, y), *line, &self.layout.tools, self.session.state().tools().map(|page| page.at));
        if !g.area.contains(at) { self.tools(ToolsCommand::Close) }
        else if let Some((_, all)) = g.tabs.iter().find(|(r, _)| r.contains(at)) { let all = *all; self.tools(ToolsCommand::All(all)) }
        else if g.detail.contains(at) { self.tools(ToolsCommand::Read(true)) }
        else if let Some(row) = g.rows.iter().find(|row| row.area.contains(at)) {
            let (index, on, first, pressed) = (row.index, chosen == Some(row.index), g.first, row.button.is_some_and(|(r, _)| r.contains(at)));
            self.tools(ToolsCommand::Read(false));
            if !on { self.tools(ToolsCommand::Select(index)) }
            self.tools_scroll(Some(first), if on { line } else { 0 });
            if pressed { self.tools(ToolsCommand::Press) }
        }
        true
    }

    /// The wheel scrolls the text it is over, else the rows: true when the page is open.
    pub(crate) fn tools_wheel(&mut self, x: u16, y: u16, down: bool) -> bool {
        let Some(Modal { kind: Prompt::Tools { top, line }, .. }) = self.modal.as_ref() else { return false };
        let g = &self.layout.tools;
        let by = |at: usize, most: usize| if down { (at + 3).min(most) } else { at.saturating_sub(3) };
        let (top, line) = if g.detail.contains(Position::new(x, y)) { (*top, by(*line, g.lines.saturating_sub(g.visible))) } else {
            // Several turns can come before the next frame.
            let total = self.session.state().tools().map_or(0, |page| page.rows.len());
            (Some(by(top.unwrap_or(g.first), total.saturating_sub(g.fits))), *line)
        };
        self.tools_scroll(top, line);
        true
    }
}
