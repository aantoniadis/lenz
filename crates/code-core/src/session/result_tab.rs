//! The tabs the Agent's results show in: one for each Lineage and each Sketch, which comes with the question and goes with
//! its answer, and one for each open canvas of a chat. They have no document: every command that needs a text is off in them
//! by itself, and nothing about them is saved, watched, restored or sent to a server.
use super::*;
use crate::agent::canvas::{CanvasId, Owner};
use crate::agent::lineage::LineageView;
use crate::agent::sketch::{Run, SketchView};
use crate::tabs::ResultOf;

/// A line with its tabs as spaces.
pub(super) fn spaced(line: &str) -> String { line.replace('\t', "    ") }

const NO_STEP: &str = "Select a stop or a line first";

impl State {
    /// The results on hand, the one a command means first: the active tab's, the Walkthrough's, the other pane's, then those
    /// with a tab from the one used last.
    pub(super) fn results_used(&self) -> impl Iterator<Item = &ResultOf> {
        let shown = |pane| self.shown(pane).and_then(Tab::result_of);
        let shown = [shown(self.focused), self.walk.as_ref().map(|w| &w.of), shown(1 - self.focused)].into_iter().flatten();
        let open = |of: &&ResultOf| self.tabs.iter().any(|t| t.result_of() == Some(*of));
        shown.chain(self.used_results.iter().rev().filter(open)).chain(self.tabs.iter().filter_map(Tab::result_of))
    }

    /// Every open Lineage and Sketch.
    pub(super) fn agent_results(&self) -> Vec<ResultOf> { self.traces.iter().map(|v| ResultOf::Trace(v.request)).chain(self.sketches.iter().map(|v| ResultOf::Sketch(v.id))).collect() }

    /// The Lineage a command means: the one on screen, else the one used last. Its question, how its run goes and its canvas.
    pub fn lineage(&self) -> Option<&LineageView> {
        self.results_used().find_map(|of| match of { ResultOf::Trace(request) => self.trace(*request), _ => None }).or(self.traces.last())
    }

    pub fn trace(&self, request: u64) -> Option<&LineageView> { self.traces.iter().find(|v| v.request == request) }

    pub(super) fn trace_mut(&mut self, request: u64) -> Option<&mut LineageView> { self.traces.iter_mut().find(|v| v.request == request) }

    /// The Sketch a command means, in the same way: its method, each Case's run and Sketch, the selected line and the Compare.
    pub fn sketch(&self) -> Option<&SketchView> {
        self.results_used().find_map(|of| match of { ResultOf::Sketch(id) => self.sketch_of(*id), _ => None }).or(self.sketches.last())
    }

    pub fn sketch_of(&self, id: u64) -> Option<&SketchView> { self.sketches.iter().find(|v| v.id == id) }

    pub(super) fn sketch_mut(&mut self, id: u64) -> Option<&mut SketchView> {
        let view = self.sketches.iter_mut().find(|v| v.id == id)?;
        view.touch();
        Some(view)
    }

    pub(super) fn sketch_meant(&mut self) -> Option<&mut SketchView> { self.sketch_mut(self.sketch()?.id) }

    /// The active tab shows a Sketch.
    pub(super) fn sketch_active(&self) -> bool { matches!(self.active().and_then(Tab::result_of), Some(ResultOf::Sketch(_))) }

    /// The Sketch a Case was asked in as `request`.
    pub(super) fn sketch_asked(&self, request: u64) -> Option<&SketchView> { self.sketches.iter().find(|v| v.runs.iter().any(|r| r.request == request)) }

    pub(super) fn case_run(&mut self, request: u64) -> Option<&mut Run> { self.sketches.iter_mut().find(|v| v.runs.iter().any(|r| r.request == request)).and_then(|v| { v.touch(); v.run_of(request) }) }

    /// The pane that shows that Sketch; none behind another tab.
    pub fn sketch_pane(&self) -> Option<u8> {
        let of = ResultOf::Sketch(self.sketch()?.id);
        (0..2).find(|pane| self.shown(*pane).is_some_and(|t| t.result_of() == Some(&of)))
    }

    /// Gives the tab of `from` to `to`.
    pub(super) fn pass_tab(&mut self, from: &ResultOf, to: ResultOf) { if let Some(tab) = self.tabs.iter_mut().find(|t| t.result_of() == Some(from)) { tab.show_result(to); } }

    /// Whether the keys of the files panel are a result's: the Lineage's, the Sketch's or a canvas's.
    pub fn result_active(&self) -> bool { self.active().is_some_and(Tab::is_result) }
}

impl Session {
    /// Brings the tab of an open Lineage or Sketch to the front, beside the tab it was asked in when there is none yet.
    pub(super) fn show_result(&mut self, of: &ResultOf) -> Effect {
        let title = match of {
            ResultOf::Trace(request) => self.state.trace(*request).map(LineageView::tab_title),
            ResultOf::Sketch(id) => self.state.sketch_of(*id).map(SketchView::tab_title),
            ResultOf::Canvas(_) => None,
        };
        title.map_or_else(Effect::default, |title| self.place_result(of, title, true))
    }

    /// Closes every Lineage and Sketch, with what runs for them, and takes away what Claude Code showed.
    pub(super) fn close_results(&mut self) {
        self.state.drawn.clear();
        (self.state.walk, self.state.arrived) = (None, None);
        for of in self.state.agent_results() { self.close_result(of); }
    }

    /// Titles the tab of `of`, or opens it, and brings it to the front. A new one opens in the pane that shows a result, so
    /// that the code beside it stays, else beside the active tab. Not `front`: it stays behind the tab the user reads, where
    /// there is one.
    pub(super) fn place_result(&mut self, of: &ResultOf, title: String, front: bool) -> Effect {
        let front = front || self.state.active.is_none();
        let id = match self.state.tabs.iter_mut().find(|t| t.result_of() == Some(of)) {
            Some(tab) => {
                tab.display = title.into();
                let (id, pane) = (tab.id, tab.pane);
                if front { self.focus_pane(pane); }
                id
            }
            None => {
                self.next_tab += 1;
                let source = match of { ResultOf::Trace(request) => format!("lenz://trace/{request}"), ResultOf::Sketch(id) => format!("lenz://sketch/{id}"), ResultOf::Canvas(CanvasId { owner: Owner::Chat(chat), name }) => format!("lenz://canvas/{chat}/{name}"), ResultOf::Canvas(CanvasId { owner: Owner::Window, name }) => format!("lenz://canvas/{name}") };
                let mut tab = Tab::result(TabId(self.next_tab), source.into(), title.into(), of.clone());
                let here = self.state.focused;
                tab.pane = [here, 1 - here].into_iter().find(|pane| self.state.shown(*pane).is_some_and(Tab::is_result)).unwrap_or(here);
                let (id, pane) = (tab.id, tab.pane);
                let beside = self.state.shown(pane).map(Tab::id);
                let at = beside.and_then(|a| self.state.tabs.iter().position(|t| t.id == a)).map_or(self.state.tabs.len(), |i| i + 1);
                self.state.tabs.insert(at, tab);
                if front { self.focus_pane(pane); }
                id
            }
        };
        if front {
            self.open_seq += 1;
            self.activate(id);
        }
        self.rewatch();
        Effect { repaint: true, ..Effect::default() }
    }

    /// The user or the watch closes tab `id`: the Lineage or Sketch it shows goes with it. A canvas stays in its chat.
    pub(super) fn result_closes(&mut self, id: TabId) {
        self.state.closed_canvas = match self.state.tabs.iter().find(|t| t.id == id).and_then(Tab::result_of).cloned() {
            None => return,
            Some(ResultOf::Canvas(id)) => Some(id),
            Some(of) => { self.close_result(of); None }
        };
    }

    fn close_result(&mut self, of: ResultOf) {
        match of {
            ResultOf::Trace(request) => self.close_trace(request),
            ResultOf::Sketch(id) => self.close_sketch(id),
            ResultOf::Canvas(_) => Effect::default(),
        };
    }

    pub(super) fn result_code_disabled(&self) -> Option<&'static str> {
        if self.state.result_meant().is_none() { return Some(sketch_work::NO_PANEL); }
        if let Some(view) = self.state.canvas() { return view.code_off(view.at()); }
        self.result_code().is_none().then_some(NO_STEP)
    }

    /// The file and line of the stop the canvas is on, or of what the selected line of a Sketch came from.
    fn result_code(&self) -> Option<(String, u32)> {
        if let Some(view) = self.state.canvas() { return view.place(view.at()).map(|(file, line, _)| (file.to_owned(), line)); }
        let Some(ResultOf::Sketch(id)) = self.state.result_meant() else { return None };
        self.state.sketch_of(*id).and_then(|v| Some((v.unit.file.clone(), v.origins().first()?.start)))
    }

    /// Opens that code: in the other pane of a split window, so the result stays beside it.
    pub(super) fn open_result_code(&mut self) -> Effect {
        if let Some(why) = self.result_code_disabled() {
            self.state.messages.push(why.into());
            return Effect { repaint: true, ..Effect::default() };
        }
        if self.state.walk.is_some() && !self.state.result_active() { return self.open_step(); }
        let Some((file, line)) = self.result_code() else { return Effect::default() };
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Effect::default() };
        let Ok(path) = lenz_agent::tools::project_path(&root, &file) else { return Effect::default() };
        if self.state.result_active() { self.focus_pane(1 - self.state.focused); }
        let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line, column: None } });
        Effect { repaint: true, ..effect }
    }

    /// Lines `start..=end` (from 1) of a project file as its open document or the disk has them now, tabs as spaces.
    pub(super) fn code_lines(&self, file: &str, start: u32, end: u32) -> Option<Vec<String>> {
        use lenz_agent::result::Snapshot;
        let text = self.agent_workspace()?.text(file)?;
        let count = end.checked_sub(start)? as usize + 1;
        Some(text.lines().skip(start.saturating_sub(1) as usize).take(count).map(spaced).collect())
    }
}
