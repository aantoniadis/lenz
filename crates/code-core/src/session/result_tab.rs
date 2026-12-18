//! The tab a Lineage or a Sketch shows in, one at a time. It comes with the question, takes the next one's result and
//! goes with the last. It has no document: every command that needs a text is off in it by itself, and nothing about
//! it is saved, watched, restored or sent to a server.
use super::*;

const SOURCE: &str = "lenz://result";
const NO_STEP: &str = "Select a step or a line first";

impl State {
    /// The tab of the open Lineage or Sketch.
    pub fn result_tab(&self) -> Option<&Tab> { self.tabs.iter().find(|t| t.is_result()) }
    /// The pane that shows it; none behind another tab.
    pub fn result_pane(&self) -> Option<u8> { (0..2).find(|pane| self.shown(*pane).is_some_and(Tab::is_result)) }
    /// Whether the keys of the files panel are the result's.
    pub fn result_active(&self) -> bool { self.active().is_some_and(Tab::is_result) }
}

impl Session {
    /// Brings the tab of the open Lineage or Sketch to the front, beside the tab it was asked in when there is none yet.
    pub(super) fn show_result(&mut self) -> Effect {
        let title = match (&self.state.lineage, &self.state.sketch) {
            (Some(v), _) => v.tab_title(),
            (None, Some(v)) => v.tab_title(),
            (None, None) => return Effect::default(),
        };
        let id = match self.state.tabs.iter_mut().find(|t| t.is_result()) {
            Some(tab) => {
                tab.display = title.into();
                let (id, pane) = (tab.id, tab.pane);
                self.focus_pane(pane);
                id
            }
            None => {
                self.next_tab += 1;
                let mut tab = Tab::result(TabId(self.next_tab), SOURCE.into(), title.into());
                tab.pane = self.state.focused;
                let id = tab.id;
                let at = self.state.active.and_then(|a| self.state.tabs.iter().position(|t| t.id == a)).map_or(self.state.tabs.len(), |i| i + 1);
                self.state.tabs.insert(at, tab);
                id
            }
        };
        self.open_seq += 1;
        self.activate(id);
        self.rewatch();
        Effect { repaint: true, ..Effect::default() }
    }

    /// After each input: the tab goes with its Lineage or Sketch.
    pub(super) fn result_watch(&mut self) -> bool {
        if self.state.lineage.is_some() || self.state.sketch.is_some() { return false; }
        let Some(id) = self.state.result_tab().map(|t| t.id) else { return false };
        self.close_tab(id);
        true
    }

    pub(super) fn result_code_disabled(&self) -> Option<&'static str> {
        if self.state.lineage.is_none() && self.state.sketch.is_none() { return Some(sketch_work::NO_PANEL); }
        self.result_code().is_none().then_some(NO_STEP)
    }

    /// The file and line of the selected step, or of what the selected line of a Sketch came from.
    fn result_code(&self) -> Option<(String, u32)> {
        match (&self.state.lineage, &self.state.sketch) {
            (Some(v), _) => v.lines(v.selected?).map(|(file, line, _)| (file.to_owned(), line)),
            (None, v) => v.as_ref().and_then(|v| Some((v.unit.file.clone(), v.origins().first()?.start))),
        }
    }

    /// Opens that code: in the other pane of a split window, so the result stays beside it.
    pub(super) fn open_result_code(&mut self) -> Effect {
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
        Some(text.lines().skip(start.saturating_sub(1) as usize).take(count).map(|l| l.replace('\t', "    ")).collect())
    }
}
