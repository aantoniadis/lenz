//! The tabs the Agent's results show in: one that a Lineage and a Sketch take turns in, which comes with the question and
//! goes with the last, and one for each open canvas of a chat. They have no document: every command that needs a text is off in it by itself, and nothing about
//! it is saved, watched, restored or sent to a server.
use super::*;
use crate::tabs::ResultOf;

const SOURCE: &str = "lenz://result";
const NO_STEP: &str = "Select a stop or a line first";

impl State {
    /// The tab of the open Lineage or Sketch.
    pub fn result_tab(&self) -> Option<&Tab> { self.tabs.iter().find(|t| t.result_of() == Some(&ResultOf::Shared)) }
    /// The pane that shows it; none behind another tab.
    pub fn result_pane(&self) -> Option<u8> { (0..2).find(|pane| self.shown(*pane).is_some_and(|t| t.result_of() == Some(&ResultOf::Shared))) }
    /// Whether the keys of the files panel are a result's: the Lineage's, the Sketch's or a canvas's.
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
        self.place_result(&ResultOf::Shared, title, true)
    }

    /// Titles the tab of `of`, or opens it beside the active one, and brings it to the front. Not `front`: it stays behind
    /// the tab the user reads, where there is one.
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
                let source = match of { ResultOf::Shared => SOURCE.to_owned(), ResultOf::Canvas(id) => format!("lenz://canvas/{}/{}", id.chat, id.name) };
                let mut tab = Tab::result(TabId(self.next_tab), source.into(), title.into(), of.clone());
                tab.pane = self.state.focused;
                let id = tab.id;
                let at = self.state.active.and_then(|a| self.state.tabs.iter().position(|t| t.id == a)).map_or(self.state.tabs.len(), |i| i + 1);
                self.state.tabs.insert(at, tab);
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
            Some(ResultOf::Shared) => { self.close_lineage(); self.close_sketch(); None }
        };
    }

    pub(super) fn result_code_disabled(&self) -> Option<&'static str> {
        let Some(meant) = self.state.result_meant() else { return Some(sketch_work::NO_PANEL) };
        if let Some(view) = self.state.canvas() { return view.code_off(view.at()); }
        debug_assert_eq!(*meant, ResultOf::Shared);
        self.result_code().is_none().then_some(NO_STEP)
    }

    /// The file and line of the stop the canvas is on, or of what the selected line of a Sketch came from.
    fn result_code(&self) -> Option<(String, u32)> {
        if let Some(view) = self.state.canvas() { return view.place(view.at()).map(|(file, line, _)| (file.to_owned(), line)); }
        self.state.sketch.as_ref().and_then(|v| Some((v.unit.file.clone(), v.origins().first()?.start)))
    }

    /// Opens that code: in the other pane of a split window, so the result stays beside it.
    pub(super) fn open_result_code(&mut self) -> Effect {
        if let Some(why) = self.result_code_disabled() {
            self.state.messages.push(why.into());
            return Effect { repaint: true, ..Effect::default() };
        }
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
