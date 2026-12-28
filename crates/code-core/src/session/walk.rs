//! The Walkthrough: a canvas's steps in the files themselves, the same for both adapters. One is open at a time and has a
//! pane of its own, whose code carries the marks ([`crate::agent::walk`]); its canvas needs no tab. Previous and Next open a
//! step's file in that pane and leave the keys where they are, so that a Claude Code in the terminal can go on.
use super::*;
use crate::agent::canvas::{one_row, visible, CanvasId, CanvasView, Step};
use crate::agent::walk;

const NO_WALK: &str = "No Walkthrough is open";
const NO_VALUE: &str = "No value on this line";
/// The title of the popup that shows one.
const VALUE: &str = "Value";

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
    pub of: CanvasId,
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
        let walk = self.walk.as_ref().filter(|w| w.pane == pane && !self.shown(pane).is_some_and(Tab::is_canvas))?;
        let view = self.canvas_view(&walk.of)?;
        let what = if view.canvas().edges.is_empty() { "Note" } else { "Step" };
        let leads = |step| walk::leads(view, step).is_some();
        Some(WalkHead { title: one_row(&visible(&view.canvas().title)), counted: format!("{what} {} of {}", view.at() + 1, view.rows()), back: leads(Step::Back), next: leads(Step::Next) })
    }

    /// How many steps of the Walkthrough are in a file of the project.
    pub fn walk_steps(&self, path: &str) -> usize { self.walk_view().map_or(0, |view| walk::count(view, path)) }

    pub(super) fn walk_view(&self) -> Option<&CanvasView> { self.canvas_view(&self.walk.as_ref()?.of) }

    /// The canvas the lines of tab `tab` tell of, and whether as a Walkthrough: the files in its pane show that, whatever else a
    /// command means.
    pub(super) fn told_in(&self, tab: TabId) -> Option<(&CanvasView, bool)> {
        let walk = self.walk.as_ref().filter(|w| self.tabs.iter().any(|t| t.id == tab && t.pane == w.pane));
        Some((self.canvas_view(walk.map(|w| &w.of).or_else(|| self.canvas_meant())?)?, walk.is_some()))
    }

    /// The value of a line of tab `tab`, counted from 0, as its popup shows it.
    fn value_told(&self, tab: TabId, line: usize) -> Option<String> { self.told_in(tab)?.0.told(&self.project_file_of(tab)?, line as u32 + 1) }

    /// Whether the canvas's commands mean the Walkthrough: no canvas is in front.
    pub(super) fn walk_meant(&self) -> bool { self.walk.is_some() && self.active().and_then(Tab::canvas_id).is_none_or(|of| self.canvas_view(of).is_none()) }

    /// The canvas Claude Code showed last, while the user has yet to see it.
    pub(super) fn arrived(&self) -> Option<CanvasId> { self.arrived.clone().filter(|of| self.canvas_view(of).is_some()) }
}

impl Session {
    /// Whether a command's keys are Lenz's while the terminal has them; every other key goes to its program.
    pub fn passes_terminal(&self, id: CommandId) -> bool {
        id.passes_terminal_focus() || self.reruns_from_terminal(id) || self.state.walk.is_some() && matches!(id, CommandId::CanvasBack | CommandId::CanvasNext | CommandId::AskClaudeAboutThis)
    }

    /// Whether Escape in the text may close a note that takes room from the code: a popup, a running request and Vim come first.
    pub fn walk_escapes(&self) -> bool {
        let state = &self.state;
        (!state.vim_enabled() || state.vim.rests()) && state.completion().is_none() && state.code_actions().is_none() && state.signature_help().is_none()
            && state.documentation().is_none() && state.asking().is_none()
    }

    /// Whether an open note's button to ask about it can run now, and its label, which names the agent used last. None: this
    /// project or this system has no agent in Lenz.
    pub fn walk_ask(&self) -> Option<(bool, &'static str)> {
        let status = self.claude_status()?;
        Some((status != ClaudeStatus::NotConnected, self.ask_label()))
    }

    pub(super) fn walk_disabled(&self, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::ShowInFiles => self.to_files().err(),
            CommandId::ShowAsCanvas if self.state.canvas_source().is_some() => None,
            CommandId::ShowValue => self.caret_value().is_none().then_some(NO_VALUE),
            _ => self.state.walk.is_none().then_some(NO_WALK),
        }
    }

    /// The tab and the line of the caret, where that line has a value.
    fn caret_value(&self) -> Option<(TabId, usize)> {
        let tab = self.state.active()?;
        let (line, file) = (self.caret_line(tab)?, self.state.project_file_of(tab.id)?);
        self.state.told_in(tab.id)?.0.chips(&file).iter().any(|c| c.line as usize == line + 1).then_some((tab.id, line))
    }

    /// Opens a line's value in full where the documentation of a name shows; a press on the one that is open closes it.
    pub(super) fn show_value(&mut self, at: Option<(TabId, usize)>) -> Effect {
        let open = self.state.documentation().filter(|d| d.session.is_none())
            .and_then(|d| Some((d.tab, self.state.view(d.tab)?.snapshot().line_of(d.at.start))));
        if at.is_some() && at == open { return self.dispatch(Command::CloseDocumentation); }
        let found = at.or_else(|| self.caret_value()).and_then(|(tab, line)| {
            let snapshot = self.state.view(tab)?.snapshot().clone();
            let end = snapshot.line_range(line)?.end;
            Some((self.state.value_told(tab, line)?, tab, snapshot, end..end))
        });
        let Some((text, tab, snapshot, at)) = found else {
            self.state.messages.push(NO_VALUE.into());
            return Effect { repaint: true, ..Effect::default() };
        };
        self.cancel_documentation();
        self.semantic_seq += 1;
        let request = self.semantic_seq;
        self.doc_latest.store(request, Ordering::Release);
        self.pending_doc = Some(DocumentationRequest { request, tab, source: SemanticSource::new(&snapshot), at, trigger: DocTrigger::Caret, title: VALUE });
        self.render_documentation(snapshot, None, request, text)
    }

    /// Closes a value that is open or about to be: the canvas it is of, or the step, is another one now.
    pub(super) fn drop_value(&mut self) {
        if self.pending_doc.as_ref().is_some_and(|p| p.title == VALUE) { self.cancel_documentation(); }
        self.state.documentation.take_if(|d| d.session.is_none());
    }

    /// Why the Walkthrough cannot go there.
    pub(super) fn walk_step_off(&self, step: Step) -> Option<&'static str> {
        let Some(view) = self.state.walk_view() else { return Some(NO_WALK) };
        walk::leads(view, step).is_none().then_some(match step { Step::First | Step::Back => "This is the first step", Step::Next | Step::Last => "This is the last step" })
    }

    /// The canvas Show in Files means: the one in front, the one Claude Code showed last, else the one used, closed or drawn
    /// last.
    pub(super) fn to_files(&self) -> Result<CanvasId, &'static str> {
        let state = &self.state;
        let of = state.active().and_then(Tab::canvas_id).cloned().or_else(|| state.arrived())
            .or_else(|| state.canvas_meant().cloned())
            .or_else(|| self.closed_canvas())
            .or_else(|| state.drawn.last().map(|c| c.id.clone())).ok_or(canvas_work::NO_CANVAS)?;
        let view = state.canvas_view(&of);
        if view.is_some_and(CanvasView::planned) { return Err("The planned code is in no file yet"); }
        view.and_then(walk::near).map(|_| of).ok_or("No step of this canvas is in a file")
    }

    /// The pane a canvas's steps show in: not over the canvas in front when the window is split.
    pub(super) fn walk_pane(&self) -> u8 {
        let (state, here) = (&self.state, self.state.focused);
        if state.settings.split.is_some() && state.canvas_active() { return 1 - here; }
        state.walk.as_ref().map_or(here, |w| w.pane)
    }

    /// Shows the steps of a canvas in the files, from the one the user is on.
    pub(super) fn start_walk(&mut self, of: CanvasId, pane: u8) -> Effect {
        // What happened to the project while it had no tab.
        self.canvas_check(&of, &|_| true, &mut None);
        if self.state.canvas_view(&of).and_then(walk::near).is_none() { return Effect::default(); }
        if self.state.arrived().as_ref() == Some(&of) { self.state.arrived = None; }
        self.used_canvas(&of);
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
                self.show_canvas(of)
            }
            WalkCommand::Close => {
                self.state.walk = None;
                self.drop_value();
                if self.state.canvas_tab(&of).is_none() { self.state.closed_canvas = Some(of); }
                repaint
            }
            WalkCommand::ShowInFiles => repaint,
        }
    }

    /// Opens the file of the step the user is on at its line, in the Walkthrough's pane; the pane they are in keeps the keys.
    pub(super) fn open_step(&mut self) -> Effect {
        self.drop_value();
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

    pub(super) fn step_path(&self, file: &str) -> Option<PathBuf> { lenz_agent::anchor::project_path(self.state.project.as_ref()?.root(), file).ok() }

    /// After each input: the Walkthrough ends with its canvas and where that shows what is planned, stays in a pane there is, and comes to its line in a file that
    /// was read late.
    pub(super) fn walk_watch(&mut self) -> bool {
        let Some(walk) = &self.state.walk else { return false };
        if self.state.canvas_view(&walk.of).is_none_or(CanvasView::planned) { self.state.walk = None; return true; }
        let pane = if self.state.settings.split.is_some() { walk.pane } else { self.state.focused };
        let (moved, late) = (pane != walk.pane, walk.late);
        let path = late.then(|| self.state.walk_view().and_then(|v| v.place(v.at())).and_then(|(file, ..)| self.step_path(file))).flatten();
        let shown = self.state.shown(pane).filter(|t| path.as_deref().is_some_and(|path| t.source == path || t.canonical.as_deref() == Some(path))).map(|t| t.loaded);
        if let Some(walk) = &mut self.state.walk { (walk.pane, walk.late) = (pane, shown == Some(false)); }
        if shown == Some(true) { self.open_step(); }
        moved || shown == Some(true)
    }
}
