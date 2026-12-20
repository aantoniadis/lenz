//! The Walkthrough: a canvas's steps in the files themselves, the same for both adapters. One is open at a time and has a
//! pane of its own, whose code carries the marks ([`crate::agent::walk`]); its canvas needs no tab. Previous and Next open a
//! step's file in that pane and leave the keys where they are, so that a Claude Code in the terminal can go on.
use super::*;
use crate::agent::canvas::{one_row, CanvasView, Step};
use crate::agent::chat::rows::visible;
use crate::agent::walk;
use crate::tabs::ResultOf;

const NO_WALK: &str = "No Walkthrough is open";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkCommand {
    /// Goes to the next step with code, or the one before, the first or the last.
    Step(Step),
    /// Goes to the step in that row.
    Select(usize),
    /// Opens or closes the note of the step the user is on.
    Toggle,
    /// Points Claude Code at the step the user is on.
    Ask,
    ShowInFiles,
    ShowAsCanvas,
    Close,
}

/// The open Walkthrough.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    pub of: ResultOf,
    /// The pane whose files carry its marks.
    pub pane: u8,
    /// The step's file has yet to be read, in a pane without the keys.
    late: bool,
}

/// What stands over the code while a Walkthrough is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkHead {
    pub title: String,
    /// `Step 5 of 6`, or `Note 2 of 3` where there is no way between them.
    pub counted: String,
    pub back: bool,
    pub next: bool,
}

impl WalkHead {
    /// Its buttons in order: what each does, its words, and whether it can run now.
    pub fn buttons(&self) -> [(WalkCommand, &'static str, bool); 4] {
        [(WalkCommand::Step(Step::Back), "Previous", self.back), (WalkCommand::Step(Step::Next), "Next", self.next), (WalkCommand::ShowAsCanvas, CommandId::ShowAsCanvas.label(), true), (WalkCommand::Close, "Close", true)]
    }
}

impl State {
    /// The head of the Walkthrough in pane `pane`, over a file.
    pub fn walk_head(&self, pane: u8) -> Option<WalkHead> {
        let walk = self.walk.as_ref().filter(|w| w.pane == pane && !self.shown(pane).is_some_and(Tab::is_result))?;
        let view = self.canvas_view(&walk.of)?;
        let what = if view.canvas().edges.is_empty() { "Note" } else { "Step" };
        let leads = |step| walk::leads(view, step).is_some();
        Some(WalkHead { title: one_row(&visible(&view.canvas().title)), counted: format!("{what} {} of {}", view.at() + 1, view.rows()), back: leads(Step::Back), next: leads(Step::Next) })
    }

    /// How many steps of the Walkthrough are in a file of the project.
    pub fn walk_steps(&self, path: &str) -> usize { self.walk_view().map_or(0, |view| walk::count(view, path)) }

    pub(super) fn walk_view(&self) -> Option<&CanvasView> { self.canvas_view(&self.walk.as_ref()?.of) }

    /// Whether the canvas's commands mean the Walkthrough: no canvas is in front.
    pub(super) fn walk_meant(&self) -> bool { self.walk.is_some() && self.active().and_then(Tab::result_of).is_none_or(|of| self.canvas_view(of).is_none()) }

    /// The canvas Claude Code showed last, while the user has yet to see it.
    pub(super) fn arrived(&self) -> Option<ResultOf> { self.arrived.clone().map(ResultOf::Canvas).filter(|of| self.canvas_view(of).is_some()) }
}

impl Session {
    /// Whether a command's keys are Lenz's while the terminal has them; every other key goes to its program.
    pub fn passes_terminal(&self, id: CommandId) -> bool {
        id.passes_terminal_focus() || self.state.walk.is_some() && matches!(id, CommandId::CanvasBack | CommandId::CanvasNext | CommandId::AskClaudeAboutThis)
    }

    /// Whether Escape in the text may close a note that takes room from the code: a popup, a running request and Vim come first.
    pub fn walk_escapes(&self) -> bool {
        let state = &self.state;
        (!state.vim_enabled() || state.vim.rests()) && state.completion().is_none() && state.code_actions().is_none() && state.signature_help().is_none()
            && state.documentation().is_none() && state.asking().is_none()
    }

    /// Whether an open note's Ask Claude About This can run now. None: this project or this system has no Claude Code in Lenz.
    pub fn walk_ask(&self) -> Option<bool> { self.claude_status().map(|status| status != ClaudeStatus::NotConnected) }

    pub(super) fn walk_disabled(&self, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::ShowInFiles => self.to_files().err(),
            _ => self.state.walk.is_none().then_some(NO_WALK),
        }
    }

    /// Why the Walkthrough cannot go there.
    pub(super) fn walk_step_off(&self, step: Step) -> Option<&'static str> {
        let Some(view) = self.state.walk_view() else { return Some(NO_WALK) };
        walk::leads(view, step).is_none().then_some(match step { Step::First | Step::Back => "This is the first step", Step::Next | Step::Last => "This is the last step" })
    }

    /// The canvas Show in Files means: the one in front, the one Claude Code showed last, else the one used, closed or drawn
    /// last.
    pub(super) fn to_files(&self) -> Result<ResultOf, &'static str> {
        let state = &self.state;
        let drawn = |of: &ResultOf| state.canvas_view(of).is_some();
        let of = state.active().and_then(Tab::result_of).cloned().filter(drawn).or_else(|| state.arrived())
            .or_else(|| state.results_used().find(|of| drawn(of)).cloned())
            .or_else(|| self.closed_canvas().map(ResultOf::Canvas))
            .or_else(|| state.result_cards().into_iter().rev().find(drawn)).ok_or(canvas_work::NO_CANVAS)?;
        state.canvas_view(&of).and_then(walk::near).map(|_| of).ok_or("No step of this canvas is in a file")
    }

    /// The pane a canvas's steps show in: not over the canvas in front when the window is split.
    pub(super) fn walk_pane(&self) -> u8 {
        let (state, here) = (&self.state, self.state.focused);
        if state.settings.split.is_some() && state.result_active() { return 1 - here; }
        state.walk.as_ref().map_or(here, |w| w.pane)
    }

    /// Shows the steps of a canvas in the files, from the one the user is on.
    pub(super) fn start_walk(&mut self, of: ResultOf, pane: u8) -> Effect {
        // What happened to the project while it had no tab.
        self.canvas_check(&of, &|_| true, &mut None);
        if self.state.canvas_view(&of).and_then(walk::near).is_none() { return Effect::default(); }
        if self.state.arrived().as_ref() == Some(&of) { self.state.arrived = None; }
        self.used_result(of.clone());
        self.state.walk = Some(Walk { of, pane, late: false });
        self.open_step()
    }

    pub(super) fn walk(&mut self, command: WalkCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let of = self.state.walk.as_ref().map(|w| w.of.clone());
        let (of, view) = match (command, of) {
            (WalkCommand::ShowInFiles, _) => match self.to_files() {
                Ok(of) => { let pane = self.walk_pane(); return self.start_walk(of, pane); }
                Err(why) => { self.state.messages.push(why.into()); return repaint; }
            },
            (_, Some(of)) => match self.state.canvas_view_mut(&of) { Some(view) => (of, view), None => return Effect::default() },
            (_, None) => { self.state.messages.push(NO_WALK.into()); return repaint; }
        };
        match command {
            WalkCommand::Step(step) => {
                let Some(to) = walk::leads(view, step) else { return Effect::default() };
                view.step_to(to);
                self.open_step()
            }
            WalkCommand::Select(row) => {
                if !view.select(row) && row == view.at() && !view.is_open(row) { view.toggle(); }
                self.open_step()
            }
            WalkCommand::Toggle => { view.toggle(); repaint }
            WalkCommand::Ask => self.ask_claude_step(),
            WalkCommand::ShowAsCanvas => {
                if let Some(walk) = self.state.walk.take() { self.focus_pane(walk.pane); }
                self.show_card(of)
            }
            WalkCommand::Close => {
                self.state.walk = None;
                if let ResultOf::Canvas(id) = &of && !self.state.tabs.iter().any(|t| t.result_of() == Some(&of)) { self.state.closed_canvas = Some(id.clone()); }
                repaint
            }
            WalkCommand::ShowInFiles => repaint,
        }
    }

    /// Opens the file of the step the user is on at its line, in the Walkthrough's pane; the pane they are in keeps the keys.
    pub(super) fn open_step(&mut self) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(Walk { of, pane, .. }) = self.state.walk.clone() else { return Effect::default() };
        let Some(view) = self.state.canvas_view_mut(&of) else { return Effect::default() };
        let Some(row) = walk::near(view) else { return repaint };
        view.select(row);
        let Some((path, line)) = view.place(row).map(|(file, line, _)| (file.to_owned(), line)).and_then(|(file, line)| Some((self.step_path(&file)?, line))) else { return repaint };
        let here = self.state.focused;
        let said = std::mem::take(&mut self.state.messages.current);
        self.focus_pane(pane);
        let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line, column: None } });
        let late = self.pending_goto.is_some() && here != self.state.focused;
        if let Some(walk) = &mut self.state.walk { walk.late = late; }
        self.focus_pane(here);
        self.state.messages.current.splice(0..0, said);
        Effect { repaint: true, ..effect }
    }

    fn step_path(&self, file: &str) -> Option<PathBuf> { lenz_agent::tools::project_path(self.state.project.as_ref()?.root(), file).ok() }

    /// After each input: the Walkthrough ends with its canvas, stays in a pane there is, and comes to its line in a file that
    /// was read late.
    pub(super) fn walk_watch(&mut self) -> bool {
        let Some(walk) = &self.state.walk else { return false };
        if self.state.canvas_view(&walk.of).is_none() { self.state.walk = None; return true; }
        let pane = if self.state.settings.split.is_some() { walk.pane } else { self.state.focused };
        let (moved, late) = (pane != walk.pane, walk.late);
        let path = late.then(|| self.state.walk_view().and_then(|v| v.place(v.at())).and_then(|(file, ..)| self.step_path(file))).flatten();
        let shown = self.state.shown(pane).filter(|t| path.as_deref().is_some_and(|path| t.source == path || t.canonical.as_deref() == Some(path))).map(|t| t.loaded);
        if let Some(walk) = &mut self.state.walk { (walk.pane, walk.late) = (pane, shown == Some(false)); }
        if shown == Some(true) { self.open_step(); }
        moved || shown == Some(true)
    }
}
