//! The canvases through the session, the same for both adapters: the tab each one shows in, which one a command means, the
//! commands themselves with why one is off, the code and the colours of the open stops, and one watch that keeps every canvas
//! with a tab true to the project. Such a tab has no document: every command that needs a text is off in it by itself, and
//! nothing about it is restored or sent to a server. Its file, where it has one, is the business of `canvas_files`.
use super::*;
use crate::agent::canvas::chart::is_code;
use crate::agent::canvas::{mark_of, one_row, visible, CanvasId, CanvasView, Drawn, LineSpans, Painted, Paints, Snippet, Step, Text, MAX_CANVASES};
use crate::text::SnapshotKey;
use lenz_agent::canvas::Kind;
use lenz_agent::anchor::Snapshot;
use lenz_content::highlight::{detect, parse_while};
use std::collections::HashMap;

pub(super) const NO_CANVAS: &str = "Open a canvas first";
/// A snippet shows at most so many lines of its stop, and around a stop of one line so many before and after it.
const MOST: u32 = 9;
const AROUND: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasCommand {
    Step(Step),
    /// Goes to the stop in that row.
    Select(usize),
    /// Opens or closes the stop the user is on.
    Toggle,
    Hide,
    OnlyLine,
    ShowAll,
    /// Opens every stop, or closes them all.
    ExpandAll,
    /// Shows the state with that number: the code as it is, or as it will be.
    State(usize),
    /// Shows the next state, after the last one the first.
    NextState,
}

/// The canvas in front in a pane.
#[derive(Clone, Copy)]
pub struct CanvasPane<'a> {
    pub tab: TabId,
    pub view: &'a CanvasView,
    /// Whether it comes from a file, whose text Show in Source opens.
    pub file: bool,
}

impl CanvasPane<'_> {
    /// Its title, on one row.
    pub fn title(&self) -> String { one_row(&self.view.canvas().title) }
}

/// A tab's document as a watch last saw it: what it says, whether its file is gone, whether it has its colours.
#[derive(Clone, PartialEq, Eq)]
struct Document { tab: TabId, key: SnapshotKey, gone: bool, coloured: bool, file: Option<String> }

/// What the watch over the canvases keeps between inputs.
#[derive(Default)]
pub(super) struct CanvasEnv {
    seen: Option<Vec<Document>>,
    /// Files and folders of the project that changed on disk since; `all`: any may have.
    touched: Vec<String>,
    all: bool,
}

/// The project as it is now, each file read once.
pub(super) struct Once { code: crate::agent::Workspace, read: std::cell::RefCell<HashMap<String, Option<Arc<str>>>>, gone: Vec<String> }
impl Snapshot for Once {
    fn text(&self, file: &str) -> Option<Arc<str>> {
        if self.gone.iter().any(|gone| gone == file) { return None; }
        if let Some(text) = self.read.borrow().get(file) { return text.clone(); }
        let text = self.code.text(file);
        self.read.borrow_mut().insert(file.to_owned(), text.clone());
        text
    }
}

/// A text a worker colours: which one, its mark, its language and the lines wanted of it, from 1.
struct Paint { text: Text, mark: u64, language: Language, source: Arc<str>, lines: std::collections::BTreeSet<u32> }

fn command_of(id: CommandId) -> Option<CanvasCommand> {
    Some(match id {
        CommandId::CanvasFirst => CanvasCommand::Step(Step::First),
        CommandId::CanvasBack => CanvasCommand::Step(Step::Back),
        CommandId::CanvasNext => CanvasCommand::Step(Step::Next),
        CommandId::CanvasLast => CanvasCommand::Step(Step::Last),
        CommandId::CanvasToggleStop => CanvasCommand::Toggle,
        CommandId::CanvasHideStop => CanvasCommand::Hide,
        CommandId::CanvasOnlyLine => CanvasCommand::OnlyLine,
        CommandId::CanvasShowAll => CanvasCommand::ShowAll,
        CommandId::CanvasExpandAll => CanvasCommand::ExpandAll,
        CommandId::CanvasSwitchState => CanvasCommand::NextState,
        _ => return None,
    })
}

/// The language a drawing names.
fn language_of(name: &str) -> Option<Language> {
    let extension = match name.trim().to_ascii_lowercase().as_str() { "rust" => "rs".to_owned(), "python" => "py".into(), "javascript" => "js".into(), "typescript" => "ts".into(), "ruby" => "rb".into(), "bash" | "shell" => "sh".into(), "kotlin" => "kt".into(), other => other.into() };
    detect(Path::new(&format!("code.{extension}")), "")
}

fn language_in(file: &str, text: &str) -> Option<Language> { detect(Path::new(file), text.lines().next().unwrap_or_default()) }

/// `source` as a path inside the project folder `root`, with `/` separators.
pub(super) fn project_file(root: &Path, source: &Path) -> Option<String> {
    let relative = source.strip_prefix(root).ok()?;
    let file = relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    (!file.is_empty()).then_some(file)
}

impl State {
    /// Keeps a canvas, from Claude Code or a file: in the place of the one with its name, else of the one not used longest that
    /// neither a pane nor the Walkthrough shows.
    pub(super) fn keep_drawn(&mut self, mut drawn: Drawn) {
        if let Some(at) = self.drawn.iter().position(|c| c.id == drawn.id) {
            let mut old = self.drawn.remove(at);
            old.again(drawn);
            drawn = old;
        } else if self.drawn.len() >= MAX_CANVASES {
            let shown = |c: &Drawn| (0..2).filter_map(|pane| self.shown(pane)?.canvas_id()).chain(self.walk.as_ref().map(|w| &w.of)).any(|id| *id == c.id);
            self.drawn.remove(self.drawn.iter().position(|c| !shown(c)).unwrap_or(0));
        }
        self.drawn.push(drawn);
    }

    /// The tab that shows the canvas `id`.
    pub(super) fn canvas_tab(&self, id: &CanvasId) -> Option<&Tab> { self.tabs.iter().find(|t| t.canvas_id() == Some(id)) }

    /// The canvas a command means, which the editor's marks follow too: the one on screen, else the one used last.
    pub fn canvas(&self) -> Option<&CanvasView> { self.canvas_view(self.canvas_meant()?) }

    /// The canvas tab `tab` shows.
    pub fn canvas_of(&self, tab: TabId) -> Option<&CanvasView> { self.canvas_view(self.tabs.iter().find(|t| t.id == tab)?.canvas_id()?) }

    /// The canvas in front in pane `pane`.
    pub fn canvas_in(&self, pane: u8) -> Option<CanvasPane<'_>> {
        let tab = self.shown(pane)?;
        let of = tab.canvas_id()?;
        Some(CanvasPane { tab: tab.id(), view: self.canvas_view(of)?, file: of.file().is_some() })
    }

    /// Which canvas a command means: the active tab's, the Walkthrough's, the other pane's, else of those with a tab the one
    /// used last.
    pub(super) fn canvas_meant(&self) -> Option<&CanvasId> {
        let shown = |pane| self.shown(pane).and_then(Tab::canvas_id);
        shown(self.focused).or_else(|| self.walk.as_ref().map(|w| &w.of)).or_else(|| shown(1 - self.focused))
            .or_else(|| self.drawn.iter().rev().map(|c| &c.id).find(|id| self.canvas_tab(id).is_some()))
    }

    /// Whether the keys of the files panel are a canvas's.
    pub fn canvas_active(&self) -> bool { self.active().is_some_and(Tab::is_canvas) }

    /// The document tab `tab` shows, with every state.
    pub(super) fn canvas_whole(&self, tab: TabId) -> Option<&lenz_agent::canvas::Canvas> {
        let id = self.tabs.iter().find(|t| t.id == tab)?.canvas_id()?;
        self.drawn.iter().find(|c| c.id == *id).map(Drawn::whole)
    }

    pub(super) fn canvas_view(&self, id: &CanvasId) -> Option<&CanvasView> { self.drawn.iter().find(|c| c.id == *id).map(|c| &c.view) }

    pub(super) fn canvas_view_mut(&mut self, id: &CanvasId) -> Option<&mut CanvasView> { self.drawn.iter_mut().find(|c| c.id == *id).map(|c| &mut c.view) }
}

impl Session {
    /// The command a canvas's menu item runs.
    pub(crate) fn canvas_command_of(id: CommandId) -> Option<CanvasCommand> { command_of(id) }

    pub(super) fn canvas_disabled(&self, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::OpenCanvasCode => self.state.canvas().map_or(Some(NO_CANVAS), |view| view.code_off(view.at())),
            CommandId::GoToCanvas => self.state.drawn.is_empty().then_some("No canvas yet: ask an agent for one, or open a .canvas.json file"),
            _ => self.canvas_off(command_of(id)?),
        }
    }

    fn canvas_off(&self, command: CanvasCommand) -> Option<&'static str> {
        if let CanvasCommand::Step(step) = command && self.state.walk_meant() { return self.walk_step_off(step); }
        let Some(view) = (if self.state.walk_meant() { self.state.walk_view() } else { self.state.canvas() }) else { return Some(NO_CANVAS) };
        match command {
            CanvasCommand::Step(step) => view.leads(step).is_none().then_some(match step { Step::First | Step::Back => "This is the first stop", Step::Next | Step::Last => "This is the last stop" }),
            CanvasCommand::Select(_) => None,
            CanvasCommand::Toggle | CanvasCommand::ExpandAll => (self.state.canvas_sheet() && !self.state.walk_meant()).then_some("Sheet shows every stop whole"),
            CanvasCommand::Hide => view.alone().then_some("The last stop stays"),
            CanvasCommand::OnlyLine => (!view.others()).then_some("There is only one line"),
            CanvasCommand::ShowAll => (view.hidden() == 0 && !view.stepping()).then_some("Nothing is hidden"),
            CanvasCommand::State(_) | CanvasCommand::NextState => view.states().is_empty().then_some("This canvas shows the code only as it is"),
        }
    }

    pub(super) fn canvas(&mut self, command: CanvasCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        if let Some(why) = self.canvas_off(command) {
            // A held arrow key says nothing at the end of the way.
            if matches!(command, CanvasCommand::Step(_)) && (self.state.walk_meant() || self.state.canvas().is_some()) { return Effect::default(); }
            self.state.messages.push(why.into());
            return repaint;
        }
        let walks = self.state.walk.as_ref().filter(|_| self.state.walk_meant()).map(|w| w.of.clone());
        if let (Some(_), CanvasCommand::Step(step)) = (&walks, command) { return self.walk(WalkCommand::Step(step)); }
        let walking = walks.is_some();
        let Some(of) = walks.or_else(|| self.state.canvas_meant().cloned()) else { return Effect::default() };
        if let CanvasCommand::State(_) | CanvasCommand::NextState = command {
            let Some(drawn) = self.state.drawn.iter_mut().find(|c| c.id == of) else { return Effect::default() };
            let next = (drawn.view.state() + 1) % drawn.view.states().len().max(1);
            if !drawn.show(if let CanvasCommand::State(state) = command { state } else { next }) { return Effect::default(); }
            self.drop_value();
            // What is planned is in no file.
            return if walking { self.walk(WalkCommand::ShowAsCanvas) } else { repaint };
        }
        let Some(view) = self.state.canvas_view_mut(&of) else { return Effect::default() };
        match command {
            CanvasCommand::Step(step) => if !view.step(step) { return Effect::default(); },
            CanvasCommand::Select(row) => if !view.select(row) { return Effect::default(); },
            CanvasCommand::Toggle => view.toggle(),
            CanvasCommand::Hide => { view.hide(); if walking { return self.open_step(); } }
            CanvasCommand::OnlyLine => view.only_line(),
            CanvasCommand::ShowAll => view.show_all(),
            CanvasCommand::ExpandAll => view.expand_all(),
            CanvasCommand::State(_) | CanvasCommand::NextState => {}
        }
        repaint
    }

    /// The command a key gives on the canvas in front; one with Ctrl, Cmd, Alt or Shift is the editor's.
    pub fn canvas_key(&self, key: &lenz_content::field_edit::Key) -> Option<Command> {
        self.state.canvas_of(self.state.active()?.id)?;
        if key.control || key.command || key.alt || key.shift { return None; }
        Some(Command::Canvas(match key.name {
            "home" => CanvasCommand::Step(Step::First),
            "up" | "left" => CanvasCommand::Step(Step::Back),
            "down" | "right" => CanvasCommand::Step(Step::Next),
            "end" => CanvasCommand::Step(Step::Last),
            "space" | " " => CanvasCommand::Toggle,
            "h" => CanvasCommand::Hide,
            "l" => CanvasCommand::OnlyLine,
            "a" => CanvasCommand::ShowAll,
            "e" => CanvasCommand::ExpandAll,
            "s" => CanvasCommand::NextState,
            "f" => return Some(Command::Walk(WalkCommand::ShowInFiles)),
            "enter" => return Some(Command::OpenCanvasCode),
            _ => return None,
        }))
    }

    /// Brings the tab of a canvas to the front, opening it when there is none.
    pub(super) fn show_canvas(&mut self, id: CanvasId) -> Effect {
        // Its file may have changed while it had no tab.
        if id.file().is_some() && self.state.canvas_tab(&id).is_none() { self.read_canvas(id.clone(), None); }
        self.open_canvas(id, true)
    }

    /// Gives a canvas its tab: in front, or behind the active one.
    pub(super) fn open_canvas(&mut self, id: CanvasId, front: bool) -> Effect {
        let Some(title) = self.state.canvas_view(&id).map(|v| visible(&v.canvas().title).trim().to_owned()) else { return Effect::default() };
        if front && self.state.arrived.as_ref() == Some(&id) { self.state.arrived = None; }
        let effect = self.place_canvas(&id, title, front);
        // What happened to the project while it had no tab, or while it was being drawn.
        self.canvas_check(&id, &|_| true, &mut None);
        self.used_canvas(&id);
        effect
    }

    /// Titles the tab of `of`, or opens it, and brings it to the front. A new one opens in the pane that shows a canvas, so
    /// that the code beside it stays, else beside the active tab. Not `front`: it stays behind the tab the user reads, where
    /// there is one.
    fn place_canvas(&mut self, of: &CanvasId, title: String, front: bool) -> Effect {
        let front = front || self.state.active.is_none();
        let id = match self.state.tabs.iter_mut().find(|t| t.canvas_id() == Some(of)) {
            Some(tab) => {
                tab.display = title.into();
                let (id, pane) = (tab.id, tab.pane);
                if front { self.focus_pane(pane); }
                id
            }
            None => {
                self.next_tab += 1;
                let mut tab = Tab::of_canvas(TabId(self.next_tab), format!("lenz://canvas/{}", of.0).into(), title.into(), of.clone());
                let here = self.state.focused;
                tab.pane = [here, 1 - here].into_iter().find(|pane| self.state.shown(*pane).is_some_and(Tab::is_canvas)).unwrap_or(here);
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

    /// The user closes tab `id`: the canvas it shows can be opened again.
    pub(super) fn canvas_closes(&mut self, id: TabId) {
        if let Some(of) = self.state.tabs.iter().find(|t| t.id == id).and_then(Tab::canvas_id) { self.state.closed_canvas = Some(of.clone()); }
    }

    /// Takes away every canvas.
    pub(super) fn forget_canvases(&mut self) {
        self.drop_value();
        self.state.drawn.clear();
        self.canvas_reading.clear();
        (self.state.walk, self.state.arrived) = (None, None);
    }

    /// The canvas used last is at the end.
    pub(super) fn used_canvas(&mut self, id: &CanvasId) {
        if let Some(at) = self.state.drawn.iter().position(|c| c.id == *id) { self.state.drawn[at..].rotate_left(1); }
    }

    /// The canvas whose tab was closed last, while Lenz keeps it.
    pub(super) fn closed_canvas(&self) -> Option<CanvasId> { self.state.closed_canvas.clone().filter(|id| self.state.canvas_view(id).is_some()) }

    /// Go to Canvas: what Claude Code just showed, the Walkthrough's, the one used last, the one closed last, else the newest.
    /// `next`: a canvas has the keys, and the next one takes its place, if Claude Code showed nothing new.
    pub(super) fn go_to_canvas(&mut self, next: bool) -> Effect {
        let state = &self.state;
        let id = if let Some(id) = state.arrived() { Some(id) }
            // The one that was used longest ago comes next.
            else if next && state.canvas_active() { state.drawn.first().map(|c| c.id.clone()) }
            else if state.walk_meant() { return self.walk(WalkCommand::ShowAsCanvas); }
            else { state.canvas_meant().cloned().or_else(|| self.closed_canvas()).or_else(|| state.drawn.last().map(|c| c.id.clone())) };
        id.map_or_else(Effect::default, |id| self.show_canvas(id))
    }

    /// Opens the code of the stop the canvas is on: in the other pane of a split window, so the canvas stays beside it.
    pub(super) fn open_canvas_code(&mut self) -> Effect {
        if let Some(why) = self.canvas_disabled(CommandId::OpenCanvasCode) {
            self.state.messages.push(why.into());
            return Effect { repaint: true, ..Effect::default() };
        }
        if self.state.walk.is_some() && !self.state.canvas_active() { return self.open_step(); }
        let Some((path, line)) = self.state.canvas().and_then(|view| view.place(view.at())).and_then(|(file, line, _)| Some((self.step_path(file)?, line))) else { return Effect::default() };
        if self.state.canvas_active() { self.focus_pane(1 - self.state.focused); }
        let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line, column: None } });
        Effect { repaint: true, ..effect }
    }

    /// Files or folders of the project changed on disk; `all`: any may have.
    pub(super) fn canvas_touched<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>, all: bool) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root()).filter(|_| self.state.walk.is_some() || self.state.tabs.iter().any(Tab::is_canvas)) else { return };
        let paths: Vec<&Path> = paths.into_iter().collect();
        self.canvas_env.touched.extend(paths.iter().filter_map(|path| project_file(root, path)));
        self.canvas_env.all |= all;
        for id in self.canvases_watched() { if id.file().is_some_and(|file| all || paths.contains(&file)) { self.read_canvas(id, None); } }
    }

    /// After each input: a tab goes with its canvas, the stops in files whose document or disk changed are checked again, and
    /// the canvases on screen get the code they wait for. Nothing to do without a canvas.
    pub(super) fn canvas_watch(&mut self) -> bool {
        let gone: Vec<TabId> = self.state.tabs.iter().filter(|t| t.canvas_id().is_some_and(|id| self.state.canvas_view(id).is_none())).map(|t| t.id).collect();
        for tab in &gone { self.close_tab(*tab); }
        let walked = self.walk_watch();
        if self.state.walk.is_none() && !self.state.tabs.iter().any(Tab::is_canvas) {
            self.canvas_env = CanvasEnv::default();
            return walked || !gone.is_empty();
        }
        if let Some(id) = self.state.active().and_then(Tab::canvas_id).cloned() { self.used_canvas(&id); }
        let (mut repaint, mut code) = (walked || !gone.is_empty(), None);
        if let Some((files, all)) = self.canvas_news() {
            let touched = |file: &str| all || files.iter().any(|f| file.strip_prefix(f.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')));
            for id in self.canvases_watched() { repaint |= self.canvas_check(&id, &touched, &mut code); }
        }
        repaint | self.canvas_fill(code)
    }

    /// The canvases that follow the project: those with a tab, and the Walkthrough's.
    fn canvases_watched(&self) -> Vec<CanvasId> {
        let mut all: Vec<CanvasId> = self.state.tabs.iter().filter_map(|t| t.canvas_id().cloned()).collect();
        if let Some(walk) = self.state.walk.as_ref().filter(|w| !all.contains(&w.of)) { all.push(walk.of.clone()); }
        all
    }

    /// The files that changed since the last input, in a document or on disk. None: nothing did.
    fn canvas_news(&mut self) -> Option<(Vec<String>, bool)> {
        let root = self.state.project.as_ref()?.root();
        let state = &self.state;
        let documents = || state.tabs.iter().filter_map(|t| { let view = state.view(t.id)?; Some((t, view.snapshot().key(), t.unavailable.is_some(), view.highlights().is_some())) });
        let env = &self.canvas_env;
        let same = env.seen.as_ref().is_some_and(|seen| documents().map(|(t, key, gone, coloured)| (t.id, key, gone, coloured)).eq(seen.iter().map(|d| (d.tab, d.key, d.gone, d.coloured))));
        if same && env.touched.is_empty() && !env.all { return None; }
        let now: Vec<Document> = if same { Vec::new() } else { documents().map(|(t, key, gone, coloured)| Document { tab: t.id, key, gone, coloured, file: project_file(root, &t.source) }).collect() };
        let (mut files, all) = (std::mem::take(&mut self.canvas_env.touched), std::mem::take(&mut self.canvas_env.all));
        if !same && let Some(before) = self.canvas_env.seen.replace(now.clone()) {
            let differ = |a: &[Document], b: &[Document]| a.iter().filter(|d| !b.contains(d)).filter_map(|d| d.file.clone()).collect::<Vec<_>>();
            files.extend(differ(&now, &before));
            files.extend(differ(&before, &now));
        }
        (all || !files.is_empty()).then_some((files, all))
    }

    /// The project's code as it is now. A file whose tab keeps what it said before it was deleted has none.
    fn code_now(&self) -> Option<Once> {
        let root = self.state.project.as_ref()?.root();
        let gone = self.state.tabs.iter().filter(|t| t.unavailable.is_some()).filter_map(|t| project_file(root, &t.source)).collect();
        Some(Once { code: self.agent_workspace()?, read: Default::default(), gone })
    }

    /// Checks the stops in the files `touched` names against the code as it is now, which `code` keeps for the next one.
    pub(super) fn canvas_check(&mut self, of: &CanvasId, touched: &dyn Fn(&str) -> bool, code: &mut Option<Once>) -> bool {
        let uses = self.state.drawn.iter().find(|c| c.id == *of).is_some_and(|c| c.whole().nodes.iter().filter_map(|n| n.at.as_ref()).any(|at| touched(&at.file)));
        if !uses { return false; }
        if code.is_none() { *code = self.code_now(); }
        let Some(code) = &*code else { return false };
        self.state.drawn.iter_mut().find(|c| c.id == *of).is_some_and(|drawn| drawn.check(touched, code))
    }

    /// Gives the canvases on screen the code of their open stops.
    fn canvas_fill(&mut self, code: Option<Once>) -> bool {
        let shown: Vec<CanvasId> = (0..2).filter_map(|pane| self.state.shown(pane)?.canvas_id().cloned()).filter(|id| self.state.canvas_view(id).is_some_and(CanvasView::wants_code)).collect();
        if shown.is_empty() { return false; }
        let Some(code) = code.or_else(|| self.code_now()) else { return false };
        // Not any(): each one is filled.
        shown.iter().fold(false, |repaint, id| self.canvas_fill_one(id, &code) | repaint)
    }

    fn canvas_fill_one(&mut self, of: &CanvasId, code: &Once) -> bool {
        let Some(view) = self.state.canvas_view(of) else { return false };
        let mut asks: Vec<Paint> = Vec::new();
        let wanted = |row: usize| view.place(row).map(|(file, start, end)| {
            let (first, last) = if start >= end { (start.saturating_sub(AROUND).max(1), start + AROUND) } else { (start, end.min(start + MOST - 1)) };
            (file, start..end + 1, first, last)
        });
        let its = |row: usize| { let (file, ..) = view.place(row)?; language_in(file, &code.text(file)?) };
        let near = |row: usize| its(row).or_else(|| language_of(&view.node(row)?.code.as_ref()?.language)).or_else(|| (0..view.rows()).find_map(its));
        // The lines of a text of the canvas itself.
        let own = |row: usize, text: &str, of: Text, language: &dyn Fn() -> Option<Language>, asks: &mut Vec<Paint>| {
            let lines: Vec<String> = text.lines().map(str::to_owned).collect();
            let all = 1..=lines.len() as u32;
            let spans = self.colours(view.paints(), of, text, || (language(), all.clone().collect()), asks);
            Snippet::new(row, 1, 0..0, &lines, &all.map(|n| spans.get(&n).cloned().unwrap_or_default()).collect::<Vec<_>>())
        };
        let (mut snippets, mut values, sheet) = (Vec::new(), Vec::new(), self.state.canvas_sheet());
        for row in (0..view.rows()).filter(|row| (sheet || view.is_open(*row)) && !view.is_hidden(*row)) {
            if let Some(text) = view.spread(row) { values.push(own(row, &text, Text::Value(row), &|| near(row), &mut asks)); }
            let drawn = view.node(row).and_then(|n| n.code.as_ref()).map(|c| (c.text.trim_end_matches('\n'), &c.language));
            // What the file says, and then what the agent would write.
            if let Some((file, own, first, last)) = wanted(row) && let Some(text) = code.text(file)
                && let lines = text.lines().skip(first as usize - 1).take((last + 1 - first) as usize).map(str::to_owned).collect::<Vec<String>>()
                // A file that ends before them now.
                && !lines.is_empty() {
                let spans: Vec<LineSpans> = match self.parsed(file) {
                    Some(Ok(parsed)) => parsed.spans(first as usize - 1..last as usize),
                    // The editor beside it is about to have them.
                    Some(Err(())) => Vec::new(),
                    None => {
                        // All its stops' lines at once, so that opening another one waits for nothing.
                        let all = || (language_in(file, &text), (0..view.rows()).filter_map(wanted).filter(|w| w.0 == file).flat_map(|w| w.2..=w.3).collect());
                        let spans = self.colours(view.paints(), Text::File(file.to_owned()), &text, all, &mut asks);
                        (first..=last).map(|n| spans.get(&n).cloned().unwrap_or_default()).collect()
                    }
                };
                snippets.push(Snippet::new(row, first, own, &lines, &spans));
            }
            if let Some((text, language)) = drawn { snippets.push(Snippet { drawn: true, ..own(row, text, Text::Code(row), &|| language_of(language), &mut asks) }); }
        }
        // A title is code where it reads as code, or where its own lines have it word for word; in the language of its own code,
        // else of the canvas's first.
        let written = |row: usize, title: &str| view.place(row).and_then(|(file, start, end)| {
            let text = code.text(file)?;
            Some(text.lines().skip((start as usize).saturating_sub(1)).take((end + 1).saturating_sub(start) as usize).any(|line| has_word(line, title)))
        }).unwrap_or(false);
        let titles: Vec<Option<LineSpans>> = (0..view.rows()).map(|row| {
            let (title, node) = (view.title(row), view.node(row));
            if node.is_none_or(|n| n.kind == Kind::Note) || !(is_code(&title) || written(row, &title)) { return None; }
            Some(self.colours(view.paints(), Text::Title(row), &title, || (near(row), [1].into()), &mut asks).get(&1).cloned().unwrap_or_default())
        }).collect();

        let Some(view) = self.state.canvas_view_mut(of) else { return false };
        for ask in &asks { view.ask(ask.text.clone(), ask.mark); }
        let changed = view.fill(snippets, values, titles);
        self.find_colours(of.clone(), asks);
        changed
    }

    fn find_colours(&self, of: CanvasId, asks: Vec<Paint>) {
        if asks.is_empty() { return; }
        let tx = self.tx.clone();
        // shortcut: the worker ends its parse when the canvas is closed meanwhile; stop it if files ever take long
        self.jobs.submit(Priority::Visible, move || {
            let painted = asks.into_iter().filter_map(|ask| {
                let parsed = parse_while(ask.language, ask.source, || true)?;
                Some((ask.text, ask.mark, ask.lines.into_iter().map(|n| (n, parsed.spans(n as usize - 1..n as usize).pop().unwrap_or_default())).collect()))
            }).collect();
            let _ = tx.send_blocking(Completion::Canvas { of, painted });
        });
    }

    /// The colours a worker found for `text`, by line. The first time, `asks` takes what it needs to find them.
    fn colours(&self, paints: &Paints, text: Text, source: &str, needs: impl FnOnce() -> (Option<Language>, std::collections::BTreeSet<u32>), asks: &mut Vec<Paint>) -> HashMap<u32, LineSpans> {
        let mark = mark_of(source);
        if let Some(found) = paints.of(&text, mark) { return found.clone(); }
        if asks.iter().any(|ask| ask.text == text) || source.len() > crate::document::LARGE_BYTES { return HashMap::new(); }
        if let (Some(language), lines) = needs() { asks.push(Paint { text, mark, language, source: source.into(), lines }); }
        HashMap::new()
    }

    /// The colours an editor has for `file`, from the parse of the text it shows; an error while that parse is on its way.
    /// None: no editor has any.
    fn parsed(&self, file: &str) -> Option<Result<&Parsed, ()>> {
        let root = self.state.project.as_ref()?.root();
        let tabs = || self.state.tabs.iter().filter(|t| project_file(root, &t.source).as_deref() == Some(file));
        if let Some(parsed) = tabs().find_map(|t| self.state.view(t.id)?.highlights()) { return Some(Ok(parsed)); }
        let shown = |t: &Tab| (0..2).any(|pane| self.state.shown(pane).is_some_and(|s| s.id == t.id));
        tabs().any(|t| shown(t) && self.state.view(t.id).is_some_and(|v| v.snapshot().language().is_some() && !v.snapshot().is_large())).then_some(Err(()))
    }

    /// A worker's colours for the canvas they were asked for, which may read differently by now.
    pub(super) fn canvas_painted(&mut self, of: &CanvasId, painted: Vec<Painted>) -> Effect {
        if let Some(view) = self.state.canvas_view_mut(of) { for text in painted { view.paint(text); } }
        Effect::default()
    }
}

/// A project of two files and canvases over it, for the tests and probes of both apps.
#[cfg(any(test, feature = "test-support"))]
pub mod canvas_demo {
    pub const CART: &str = "class Cart\n  def add(item, qty)\n    count = qty.to_i\n    @total = count * 2\n  end\nend\n";
    pub const ORDERS: &str = "class Orders\n  def create(params)\n    qty = params[:qty]\n    Cart.new.add(nil, qty)\n  end\nend\n";

    /// How `@total` comes to be, with its value at each stop: over both files, the question at the last.
    pub fn total() -> serde_json::Value {
        let stop = |id: &str, title: &str, value: &str, text: &str, file: &str, line: u32| serde_json::json!({"id": id, "kind": "data", "title": title, "value": value, "text": text, "at": {"file": file, "lines": [line, line]}});
        serde_json::json!({"id": "total", "canvas": {"shape": "steps", "title": "How the total comes to be", "asked": "total", "nodes": [
            stop("param", "params[:qty]", "\"3\"", "Arrives with the request.", "orders.rb", 3), stop("qty", "qty", "\"3\"", "add receives it.", "cart.rb", 2),
            stop("count", "count", "3", "A number from here on.", "cart.rb", 3), stop("total", "@total", "6", "Twice the count.", "cart.rb", 4)], "edges": [
            {"from": "param", "to": "qty", "kind": "passed", "at": {"file": "orders.rb", "lines": [4, 4]}}, {"from": "qty", "to": "count", "kind": "assigned"}, {"from": "count", "to": "total"}]}})
    }

    /// A way of `notes` steps from `Cart#add`, and from its last one back to the second.
    pub fn way(id: &str, title: &str, notes: usize) -> serde_json::Value {
        let mut nodes = vec![serde_json::json!({"id": "s0", "title": "Cart#add", "at": {"file": "cart.rb", "name": "Cart.add", "lines": [2, 5]}})];
        nodes.extend((1..=notes).map(|n| serde_json::json!({"id": format!("s{n}"), "kind": "step", "title": format!("Step {n}"), "text": format!("What step {n} does, in a few words.")})));
        let mut edges: Vec<_> = (1..=notes).map(|n| serde_json::json!({"from": format!("s{}", n - 1), "to": format!("s{n}")})).collect();
        if notes > 2 { edges.push(serde_json::json!({"from": format!("s{notes}"), "to": "s1", "label": "more items"})); }
        serde_json::json!({"id": id, "canvas": {"shape": "steps", "title": title, "nodes": nodes, "edges": edges}})
    }

    /// `Cart#add` split: `@total` goes, `Cart#price` is new, `Cart#add` changes.
    pub fn split() -> serde_json::Value {
        serde_json::json!({"id": "split", "canvas": {"title": "Split Cart#add", "states": [{"id": "now", "label": "Now"}, {"id": "after", "label": "After"}], "nodes": [
            {"id": "create", "title": "Orders#create", "at": {"file": "orders.rb", "name": "Orders.create", "lines": [2, 5]}},
            {"id": "add", "title": "Cart#add", "text": "Counts and prices.", "value": "6", "at": {"file": "cart.rb", "name": "Cart.add", "lines": [2, 5]},
                "in": {"after": {"text": "Only counts.", "code": {"language": "ruby", "text": "def add(item, qty)\n  price(qty.to_i)\nend"}}}},
            {"id": "total", "title": "@total", "value": "6", "at": {"file": "cart.rb", "lines": [4, 4]}, "states": ["now"]},
            {"id": "price", "title": "Cart#price", "states": ["after"], "code": {"language": "ruby", "text": "def price(count)\n  @total = count * 2\nend"}}],
            "edges": [{"from": "create", "to": "add"}, {"from": "add", "to": "total"}, {"from": "add", "to": "price"}]}})
    }

    /// `Orders#create` taken apart, as a map: the order, the money and the receipt go through it, each on a line of its own.
    pub fn checkout() -> serde_json::Value {
        let stop = |id: &str, title: &str, states: &[&str]| serde_json::json!({"id": id, "title": title, "states": states});
        let data = |id: &str, title: &str, states: &[&str]| serde_json::json!({"id": id, "kind": "data", "title": title, "states": states});
        let way = |from: &str, to: &str, line: &str, states: &[&str]| serde_json::json!({"from": from, "to": to, "line": line, "states": states});
        let (now, after) = (&["now"][..], &["after"][..]);
        serde_json::json!({"id": "checkout", "canvas": {"shape": "map", "title": "Splitting Orders#create", "states": [{"id": "now", "label": "Now"}, {"id": "after", "label": "After"}],
            "lines": [{"id": "order", "label": "Order"}, {"id": "money", "label": "Money"}, {"id": "receipt", "label": "Receipt"}], "nodes": [
                stop("route", "POST /checkout", &[]),
                {"id": "create", "title": "Orders#create", "text": "Does all of it, one thing after another.", "at": {"file": "orders.rb", "name": "Orders.create", "lines": [2, 5]},
                    "in": {"after": {"text": "Only says who does what.", "code": {"language": "ruby", "text": "def create(params)\n  quote = Pricing.quote(params)\n  Orders.save(params, quote)\nend"}}}},
                stop("check", "check the cart", now), {"id": "price", "title": "add up the price", "states": ["now"], "value": "6", "at": {"file": "cart.rb", "name": "Cart.add", "lines": [2, 5]}},
                stop("charge", "charge the card", now), stop("send", "send the receipt", now), stop("save", "save the order", now),
                {"id": "quote", "title": "Pricing.quote", "states": ["after"], "text": "Knows the prices and nothing else.", "code": {"language": "ruby", "text": "def self.quote(params)\n  Cart.new.add(nil, params[:qty])\nend"}},
                stop("best", "Discounts.applyBest", after), stop("pay", "Payments.charge", after), stop("keep", "Orders.save", after), data("event", "order.placed", after), stop("mailer", "ReceiptMailer.onPlaced", after),
                data("stripe", "Stripe", &[]), data("orders", "orders", &[]), data("mail", "Mail server", &[])], "edges": [
                way("route", "create", "order", &[]), way("create", "check", "order", now), way("check", "price", "order", now), way("price", "charge", "order", now), way("charge", "send", "order", now),
                way("send", "save", "order", now), way("save", "orders", "order", now), {"from": "charge", "to": "stripe", "line": "money", "label": "the total", "states": ["now"]}, way("send", "mail", "receipt", now),
                way("create", "quote", "money", after), way("quote", "best", "money", after), way("best", "pay", "money", after), way("pay", "stripe", "money", after), way("create", "keep", "order", after), way("keep", "orders", "order", after),
                way("keep", "event", "receipt", after), way("event", "mailer", "receipt", after), way("mailer", "mail", "receipt", after)]}})
    }

    /// `stops` stops and `ways` ways: from each stop to the next, then past one, then past two.
    /// Every third stop has its code in cart.rb, the others say what they do.
    pub fn canvas(id: &str, title: &str, stops: usize, ways: usize) -> serde_json::Value {
        let nodes: Vec<_> = (0..stops).map(|n| if n % 3 == 0 {
            serde_json::json!({"id": format!("s{n}"), "title": format!("Cart#add {n}"), "value": format!("{n}"), "text": "It doubles the count and keeps it.", "at": {"file": "cart.rb", "lines": [2, 5]}})
        } else {
            serde_json::json!({"id": format!("s{n}"), "kind": "step", "title": format!("Step {n}"), "text": format!("What step {n} does, in a few words of its own.")})
        }).collect();
        let edges: Vec<_> = (1..=3).flat_map(|by| (by..stops).map(move |to| (to - by, to))).take(ways).map(|(from, to)| serde_json::json!({"from": format!("s{from}"), "to": format!("s{to}")})).collect();
        serde_json::json!({"id": id, "canvas": {"shape": "steps", "title": title, "nodes": nodes, "edges": edges}})
    }
}

/// `line` has `words` whole: not as part of a longer name. A match starts and ends on character boundaries.
fn has_word(line: &str, words: &str) -> bool {
    let name = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    !words.trim().is_empty() && line.match_indices(words).any(|(at, _)| !name(line[..at].chars().next_back()) && !name(line[at + words.len()..].chars().next()))
}
