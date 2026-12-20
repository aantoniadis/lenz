//! The canvases through the session, the same for both adapters: the tab each one shows in, which one a command means, the
//! commands themselves with why one is off, the code and the colours of the open stops, and one watch that keeps every canvas
//! with a tab true to the project. The trace's canvas is one of them, in the tab it shares with the Sketch.
use super::result_tab::spaced;
use super::*;
use crate::agent::canvas::chart::is_code;
use crate::agent::canvas::{mark_of, marks, one_row, Asks, Canvas, CanvasId, CanvasView, Drawn, Here, LineSpans, Owner, Painted, Paints, Snippet, Step, Text};
use crate::agent::chat::rows::visible;
use crate::agent::chat::{CardKind, Reference};
use crate::agent::lineage::{project_file, LineageView};
use crate::agent::sketch::{retold_text, SketchView};
use crate::tabs::ResultOf;
use crate::text::SnapshotKey;
use lenz_agent::result::canvas::{Checked, Kind};
use lenz_agent::result::Snapshot;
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
    /// Attaches the stop's lines to the chat.
    Attach,
}

/// What a pane shows of canvases: the tab of one, of a trace that is to become one, or of a Sketch.
#[derive(Clone, Copy)]
pub struct CanvasPane<'a> { pub tab: TabId, pub view: Option<&'a CanvasView>, pub trace: Option<&'a LineageView>, pub sketch: Option<&'a SketchView> }

impl CanvasPane<'_> {
    /// Its title, on one row.
    pub fn title(&self) -> String { if let Some(sketch) = self.sketch { return one_row(&sketch.heading()); } one_row(&self.trace.map_or_else(|| self.view.map_or_else(String::new, |v| v.canvas().title.clone()), LineageView::title)) }

    /// Tells one trace from the next in the tab they share.
    pub fn request(&self) -> u64 { self.trace.map_or(0, |t| t.request) }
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
        CommandId::CanvasAttachStop => CanvasCommand::Attach,
        _ => return None,
    })
}

/// The language a drawing names.
fn language_of(name: &str) -> Option<Language> {
    let extension = match name.trim().to_ascii_lowercase().as_str() { "rust" => "rs".to_owned(), "python" => "py".into(), "javascript" => "js".into(), "typescript" => "ts".into(), "ruby" => "rb".into(), "bash" | "shell" => "sh".into(), "kotlin" => "kt".into(), other => other.into() };
    detect(Path::new(&format!("code.{extension}")), "")
}

fn language_in(file: &str, text: &str) -> Option<Language> { detect(Path::new(file), text.lines().next().unwrap_or_default()) }

impl State {
    /// The canvas a command means, which the editor's marks follow too: the one on screen, else the one used last.
    pub fn canvas(&self) -> Option<&CanvasView> { self.canvas_view(self.result_meant()?) }

    /// The canvas tab `tab` shows.
    pub fn canvas_of(&self, tab: TabId) -> Option<&CanvasView> { self.canvas_view(self.tabs.iter().find(|t| t.id == tab)?.result_of()?) }

    /// The canvas in front in pane `pane`, the trace there that has no answer yet, or the Sketch.
    pub fn canvas_in(&self, pane: u8) -> Option<CanvasPane<'_>> {
        let tab = self.shown(pane)?;
        let trace = match tab.result_of() { Some(ResultOf::Trace(request)) => self.trace(*request), _ => None };
        let sketch = match tab.result_of() { Some(ResultOf::Sketch(id)) => self.sketch_of(*id), _ => None };
        let shown = CanvasPane { tab: tab.id(), view: self.canvas_of(tab.id()), trace, sketch };
        (shown.view.is_some() || trace.is_some() || sketch.is_some()).then_some(shown)
    }

    /// Which result a command means.
    pub(super) fn result_meant(&self) -> Option<&ResultOf> { self.results_used().next() }

    pub(super) fn canvas_view(&self, of: &ResultOf) -> Option<&CanvasView> {
        match of {
            ResultOf::Trace(request) => self.trace(*request)?.canvas.as_ref(),
            ResultOf::Sketch(_) => None,
            ResultOf::Canvas(id) => self.drawn(id).map(|c| &c.view),
        }
    }

    pub(super) fn canvas_view_mut(&mut self, of: &ResultOf) -> Option<&mut CanvasView> {
        match of {
            ResultOf::Trace(request) => self.trace_mut(*request)?.canvas.as_mut(),
            ResultOf::Sketch(_) => None,
            ResultOf::Canvas(id) => self.drawn_mut(id).map(|c| &mut c.view),
        }
    }

    fn drawn(&self, id: &CanvasId) -> Option<&Drawn> {
        let all = match id.owner { Owner::Chat(chat) => &self.chat_conversations().find(|v| v.id == chat)?.canvases, Owner::Window => &self.drawn };
        all.iter().find(|c| c.name == id.name)
    }

    fn drawn_mut(&mut self, id: &CanvasId) -> Option<&mut Drawn> {
        let all = match id.owner { Owner::Chat(chat) => &mut self.chats_mut().find(|v| v.id == chat)?.canvases, Owner::Window => &mut self.drawn };
        all.iter_mut().find(|c| c.name == id.name)
    }

    /// The shown chat's traces, Sketches and canvases that can be gone to, in the order of their cards, then Claude Code's.
    pub(super) fn result_cards(&self) -> Vec<ResultOf> {
        let mut cards = Vec::new();
        for (chat, turn) in self.chat.iter().flat_map(|chat| chat.turns.iter().map(move |turn| (chat, turn))) {
            if let Some(card) = turn.card.as_ref().filter(|c| self.chat_card_open(c.kind, c.view) || chat.kept.iter().any(|k| k.key() == (c.kind, c.view))) { cards.push(card.kind.result(card.view)); }
            for name in turn.drawn.iter().filter(|name| chat.canvas(name).is_some()) {
                let of = ResultOf::Canvas(CanvasId { owner: Owner::Chat(chat.id), name: name.clone() });
                if !cards.contains(&of) { cards.push(of); }
            }
        }
        cards.extend(self.drawn.iter().map(|c| ResultOf::Canvas(CanvasId { owner: Owner::Window, name: c.name.clone() })));
        cards
    }
}

impl Session {
    /// The command a canvas's menu item runs.
    pub(crate) fn canvas_command_of(id: CommandId) -> Option<CanvasCommand> { command_of(id) }

    pub(super) fn canvas_disabled(&self, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::OpenResultCode => self.result_code_disabled(),
            CommandId::FocusAgentPanel => (self.state.result_meant().is_none() && self.state.result_cards().is_empty() && self.state.chat_closed().is_none() && self.closed_canvas().is_none()).then_some(sketch_work::NO_PANEL),
            _ => self.canvas_off(command_of(id)?),
        }
    }

    fn canvas_off(&self, command: CanvasCommand) -> Option<&'static str> {
        if let CanvasCommand::Step(step) = command && self.state.walk_meant() { return self.walk_step_off(step); }
        let Some(view) = (if self.state.walk_meant() { self.state.walk_view() } else { self.state.canvas() }) else { return Some(NO_CANVAS) };
        match command {
            CanvasCommand::Step(step) => view.leads(step).is_none().then_some(match step { Step::First | Step::Back => "This is the first stop", Step::Next | Step::Last => "This is the last stop" }),
            CanvasCommand::Select(_) | CanvasCommand::Toggle => None,
            CanvasCommand::Hide => view.alone().then_some("The last stop stays"),
            CanvasCommand::OnlyLine => (!view.others()).then_some("There is only one line"),
            CanvasCommand::ShowAll => (view.hidden() == 0 && !view.stepping()).then_some("Nothing is hidden"),
            CanvasCommand::Attach => view.code_off(view.at()).or_else(|| {
                let claudes = matches!(self.state.result_meant(), Some(ResultOf::Canvas(CanvasId { owner: Owner::Window, .. })));
                (claudes && self.state.chat.is_none()).then_some("Open AI Chat first")
            }),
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
        let Some(of) = walks.or_else(|| self.state.result_meant().cloned()) else { return Effect::default() };
        let Some(view) = self.state.canvas_view_mut(&of) else { return Effect::default() };
        match command {
            CanvasCommand::Step(step) => if !view.step(step) { return Effect::default(); },
            CanvasCommand::Select(row) => if !view.select(row) { return Effect::default(); },
            CanvasCommand::Toggle => view.toggle(),
            CanvasCommand::Hide => { view.hide(); if walking { return self.open_step(); } }
            CanvasCommand::OnlyLine => view.only_line(),
            CanvasCommand::ShowAll => view.show_all(),
            CanvasCommand::Attach => {
                let Some((file, start, end)) = view.place(view.at()) else { return Effect::default() };
                let lines = Reference::Lines { file: file.to_owned(), start, end };
                return self.chat_add(lines);
            }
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
            "c" => CanvasCommand::Attach,
            "enter" => return Some(Command::OpenResultCode),
            _ => return None,
        }))
    }

    /// Brings the tab of a canvas to the front, opening it when there is none.
    pub(super) fn show_canvas(&mut self, id: CanvasId) -> Effect { self.open_canvas(id, true) }

    /// Gives a canvas its tab: in front, or behind the active one.
    pub(super) fn open_canvas(&mut self, id: CanvasId, front: bool) -> Effect {
        let of = ResultOf::Canvas(id);
        let Some(title) = self.state.canvas_view(&of).map(|v| crate::agent::chat::rows::visible(&v.canvas().title).trim().to_owned()) else { return Effect::default() };
        if front && self.state.arrived().as_ref() == Some(&of) { self.state.arrived = None; }
        let effect = self.place_result(&of, title, front);
        // What happened to the project while it had no tab, or while it was being drawn.
        self.canvas_check(&of, &|_| true, &mut None);
        self.used_result(of);
        effect
    }

    pub(super) fn used_result(&mut self, of: ResultOf) {
        if self.state.used_results.last() == Some(&of) { return; }
        if let ResultOf::Canvas(CanvasId { owner: Owner::Window, name }) = &of && let Some(at) = self.state.drawn.iter().position(|c| c.name == *name) { self.state.drawn[at..].rotate_left(1); }
        // One whose tab was closed is not meant any more.
        self.state.used_results.retain(|used| *used != of && self.state.tabs.iter().any(|t| t.result_of() == Some(used)));
        self.state.used_results.push(of);
    }

    /// The canvas whose tab was closed last, while its chat has it.
    pub(super) fn closed_canvas(&self) -> Option<CanvasId> { self.state.closed_canvas.clone().filter(|id| self.state.canvas_view(&ResultOf::Canvas(id.clone())).is_some()) }

    /// Go to Canvas or Sketch: what Claude Code just showed, the Walkthrough's, the one used last, the one closed last, else the
    /// chat's newest. `next`: a result has the
    /// keys, and the chat's next one takes its place, if Claude Code showed nothing new.
    pub(super) fn show_used(&mut self, next: bool) -> Effect {
        if let Some(of) = self.state.arrived() { return self.show_card(of); }
        let cards = self.state.result_cards();
        let active = self.state.active().and_then(Tab::result_of).cloned();
        if next && let Some(active) = active {
            let from = cards.iter().position(|of| *of == active).map_or(0, |at| at + 1);
            return cards.get(from).or(cards.first()).cloned().map_or_else(Effect::default, |of| self.show_card(of));
        }
        if self.state.walk_meant() { return self.walk(WalkCommand::ShowAsCanvas); }
        if let Some(of) = self.state.result_meant().cloned() { return self.show_card(of); }
        if let Some(id) = self.closed_canvas() { return self.show_canvas(id); }
        if let Some((kind, view)) = self.state.chat_closed() { return self.chat_reopen(kind, view); }
        cards.last().cloned().map_or_else(Effect::default, |card| self.show_card(card))
    }

    pub(super) fn show_card(&mut self, of: ResultOf) -> Effect {
        match of {
            ResultOf::Trace(request) => self.chat_reopen(CardKind::Lineage, request),
            ResultOf::Sketch(id) => self.chat_reopen(CardKind::Sketch, id),
            ResultOf::Canvas(id) => self.show_canvas(id),
        }
    }

    /// Files or folders of the project changed on disk; `all`: any may have.
    pub(super) fn canvas_touched<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>, all: bool) {
        let Some(root) = self.state.project.as_ref().map(|p| p.root()).filter(|_| self.state.walk.is_some() || self.state.tabs.iter().any(Tab::is_result)) else { return };
        self.canvas_env.touched.extend(paths.into_iter().filter_map(|path| project_file(root, path)));
        self.canvas_env.all |= all;
    }

    /// After each input: a tab goes with its result, the stops in files whose document or disk changed are checked again, and
    /// the canvases on screen get the code they wait for. Nothing to do without a result.
    pub(super) fn canvas_watch(&mut self) -> bool {
        let gone: Vec<TabId> = self.state.tabs.iter().filter(|t| match t.result_of() {
            None => false,
            Some(ResultOf::Trace(request)) => self.state.trace(*request).is_none(),
            Some(ResultOf::Sketch(id)) => self.state.sketch_of(*id).is_none(),
            Some(of @ ResultOf::Canvas(_)) => self.state.canvas_view(of).is_none(),
        }).map(|t| t.id).collect();
        for tab in &gone { self.close_tab(*tab); }
        let walked = self.walk_watch();
        if self.state.walk.is_none() && !self.state.tabs.iter().any(Tab::is_result) {
            self.canvas_env = CanvasEnv::default();
            self.state.used_results.clear();
            return walked || !gone.is_empty();
        }
        if let Some(of) = self.state.active().and_then(Tab::result_of).cloned() { self.used_result(of); }
        self.canvas_asks();
        let (mut repaint, mut code) = (walked || !gone.is_empty(), None);
        if let Some((files, all)) = self.canvas_news() {
            let touched = |file: &str| all || files.iter().any(|f| file.strip_prefix(f.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')));
            let results = self.results_watched();
            for of in &results {
                repaint |= match of {
                    ResultOf::Sketch(id) => self.state.sketch_of(*id).is_some_and(|v| touched(&v.unit.file)) && self.sketch_touched(*id),
                    _ => self.canvas_check(of, &touched, &mut code),
                };
            }
        }
        repaint | self.canvas_fill(code)
    }

    /// The results that follow the project: those with a tab, and the Walkthrough's.
    fn results_watched(&self) -> Vec<ResultOf> {
        let mut all: Vec<ResultOf> = self.state.tabs.iter().filter_map(|t| t.result_of().cloned()).collect();
        if let Some(walk) = self.state.walk.as_ref().filter(|w| !all.contains(&w.of)) { all.push(walk.of.clone()); }
        all
    }

    /// Asks the project, on a worker, what it confirms of the canvases that were kept with their chat: at once, and
    /// again when all its functions are known, if they were not.
    fn canvas_asks(&mut self) {
        let due: Vec<(CanvasId, Arc<Canvas>, Asks)> = self.results_watched().into_iter().filter_map(|of| {
            let ResultOf::Canvas(id) = of else { return None };
            let drawn = self.state.drawn(&id)?;
            (drawn.asks != Asks::Done).then(|| (id, drawn.view.canvas().clone(), drawn.asks))
        }).collect();
        if due.is_empty() { return; }
        let index = self.state.index.coverage();
        let known = (index.pending == 0 || index.limited) && self.state.project.as_ref().is_some_and(|p| !matches!(p.coverage(), crate::project::Coverage::Scanning(_)));
        for (id, canvas, asks) in due {
            if asks == Asks::Again && !known { continue; }
            let Some(workspace) = self.agent_workspace() else { return };
            if let Some(drawn) = self.state.drawn_mut(&id) { drawn.asks = if known { Asks::Done } else { Asks::Again }; }
            let tx = self.tx.clone();
            self.jobs.submit(Priority::Visible, move || {
                let checked = canvas.checked(&workspace, &workspace);
                let _ = tx.send_blocking(Completion::CanvasChecked { id, canvas, checked, known });
            });
        }
    }

    /// What the project confirms of a canvas, unless it was drawn anew or asked about again since.
    pub(super) fn canvas_checked(&mut self, id: CanvasId, canvas: &Arc<Canvas>, checked: Checked, known: bool) -> Effect {
        let Some(drawn) = self.state.drawn_mut(&id).filter(|drawn| Arc::ptr_eq(drawn.view.canvas(), canvas) && (known || drawn.asks == Asks::Again)) else { return Effect::default() };
        drawn.checked = checked;
        // The code may have changed while it was read.
        Effect { repaint: self.canvas_check(&ResultOf::Canvas(id), &|_| true, &mut None), ..Effect::default() }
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
    pub(super) fn canvas_check(&mut self, of: &ResultOf, touched: &dyn Fn(&str) -> bool, code: &mut Option<Once>) -> bool {
        let uses = self.state.canvas_view(of).is_some_and(|v| v.canvas().nodes.iter().filter_map(|n| n.at.as_ref()).any(|at| touched(&at.file)));
        if !uses { return false; }
        if code.is_none() { *code = self.code_now(); }
        let Some(code) = &*code else { return false };
        let fresh = match of {
            ResultOf::Sketch(_) => None,
            ResultOf::Trace(request) => {
                let Some(trace) = self.state.trace_mut(*request) else { return false };
                let LineageView { graph: Some(graph), fresh: Some(fresh), .. } = trace else { return false };
                graph.refresh(fresh, touched, code);
                trace.marks()
            }
            ResultOf::Canvas(id) => self.state.drawn_mut(id).map(|drawn| {
                drawn.view.canvas().refresh(&mut drawn.checked, touched, code);
                marks(drawn.view.canvas(), &drawn.checked)
            }),
        };
        let (Some(mut fresh), Some(view)) = (fresh, self.state.canvas_view_mut(of)) else { return false };
        for (stop, node) in fresh.stops.iter_mut().zip(&view.canvas().nodes) {
            if node.at.as_ref().is_some_and(|at| stop.here == Here::Changed && code.text(&at.file).is_none()) { stop.here = Here::Gone; }
        }
        let changed = view.mark(fresh);
        view.want_code();
        changed
    }

    /// Gives the canvases on screen the code of their open stops.
    fn canvas_fill(&mut self, code: Option<Once>) -> bool {
        let shown: Vec<ResultOf> = (0..2).filter_map(|pane| self.state.shown(pane)?.result_of().cloned()).filter(|of| match of {
            ResultOf::Sketch(id) => self.state.sketch_of(*id).is_some_and(|v| v.wants),
            _ => self.state.canvas_view(of).is_some_and(CanvasView::wants_code),
        }).collect();
        if shown.is_empty() { return false; }
        let Some(code) = code.or_else(|| self.code_now()) else { return false };
        // Not any(): each one is filled.
        shown.iter().fold(false, |repaint, of| (if let ResultOf::Sketch(id) = of { self.sketch_fill(*id, &code) } else { self.canvas_fill_one(of, &code) }) | repaint)
    }

    /// Gives a Sketch the colours of its method's lines and of the lines that run.
    fn sketch_fill(&mut self, id: u64, code: &Once) -> bool {
        let Some(view) = self.state.sketch_of(id) else { return false };
        let mut asks: Vec<Paint> = Vec::new();
        let (file, start, end) = (&view.unit.file, view.unit.start.max(1), view.unit.end);
        let text = code.text(file).unwrap_or_default();
        let language = language_in(file, &text);
        let found: Vec<LineSpans> = match self.parsed(file) {
            Some(Ok(parsed)) => parsed.spans(start as usize - 1..end as usize),
            Some(Err(())) => Vec::new(),
            None => {
                let spans = self.colours(&view.paints, Text::File(file.clone()), &text, || (language, (start..=end).collect()), &mut asks);
                (start..=end).map(|n| spans.get(&n).cloned().unwrap_or_default()).collect()
            }
        };
        // The lines show as they were read; one that reads differently by now waits for its colours.
        let same = |(i, line): (usize, &str)| {
            let spans = found.get(i).filter(|_| view.original.as_ref().and_then(|o| o.get(i)).is_some_and(|shown| *shown == spaced(line) && visible(shown) == shown.as_str()));
            spans.into_iter().flatten().map(|(at, capture)| { let place = |byte: usize| byte + 3 * line.bytes().take(byte).filter(|b| *b == b'\t').count(); (place(at.start)..place(at.end), *capture) }).collect()
        };
        let lines: Vec<LineSpans> = text.lines().skip(start as usize - 1).take((end + 1).saturating_sub(start) as usize).enumerate().map(same).collect();
        let retold: Vec<Vec<LineSpans>> = view.runs.iter().enumerate().map(|(run, r)| {
            let texts: Vec<String> = r.sketch.iter().flat_map(|s| &s.lines).map(|l| retold_text(&l.text)).collect();
            if texts.is_empty() { return Vec::new(); }
            let spans = self.colours(&view.paints, Text::Code(run), &texts.join("\n"), || (language, (1..=texts.len() as u32).collect()), &mut asks);
            (1..=texts.len() as u32).map(|n| spans.get(&n).cloned().unwrap_or_default()).collect()
        }).collect();

        let Some(view) = self.state.sketch_mut(id) else { return false };
        for ask in &asks { view.paints.ask(ask.text.clone(), ask.mark); }
        let changed = view.paint(lines, retold);
        self.find_colours(ResultOf::Sketch(id), asks);
        changed
    }

    fn canvas_fill_one(&mut self, of: &ResultOf, code: &Once) -> bool {
        let Some(view) = self.state.canvas_view(of) else { return false };
        let mut asks: Vec<Paint> = Vec::new();
        let wanted = |row: usize| view.place(row).map(|(file, start, end)| {
            let (first, last) = if start >= end { (start.saturating_sub(AROUND).max(1), start + AROUND) } else { (start, end.min(start + MOST - 1)) };
            (file, start..end + 1, first, last)
        });
        let mut snippets = Vec::new();
        for row in (0..view.rows()).filter(|row| view.is_open(*row) && !view.is_hidden(*row)) {
            let drawn = view.node(row).and_then(|n| n.code.as_ref()).map(|c| (c.text.trim_end_matches('\n'), &c.language));
            if let Some((text, language)) = drawn {
                let lines: Vec<String> = text.lines().map(str::to_owned).collect();
                let spans = self.colours(view.paints(), Text::Code(row), text, || (language_of(language), (1..=lines.len() as u32).collect()), &mut asks);
                snippets.push(Snippet::new(row, 1, 0..0, &lines, &(1..=lines.len() as u32).map(|n| spans.get(&n).cloned().unwrap_or_default()).collect::<Vec<_>>()));
            } else if let Some((file, own, first, last)) = wanted(row) && let Some(text) = code.text(file) {
                let lines: Vec<String> = text.lines().skip(first as usize - 1).take((last + 1 - first) as usize).map(str::to_owned).collect();
                // A file that ends before them now.
                if lines.is_empty() { continue; }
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
        }
        // A title in the language of its own code, else of the canvas's first.
        let its = |row: usize| { let (file, ..) = view.place(row)?; language_in(file, &code.text(file)?) };
        let titles: Vec<LineSpans> = (0..view.rows()).map(|row| {
            let (title, node) = (view.title(row), view.node(row));
            if node.is_none_or(|n| n.kind == Kind::Note) || !is_code(&title) { return LineSpans::new(); }
            let language = || its(row).or_else(|| language_of(&node?.code.as_ref()?.language)).or_else(|| (0..view.rows()).find_map(its));
            self.colours(view.paints(), Text::Title(row), &title, || (language(), [1].into()), &mut asks).get(&1).cloned().unwrap_or_default()
        }).collect();

        let Some(view) = self.state.canvas_view_mut(of) else { return false };
        for ask in &asks { view.ask(ask.text.clone(), ask.mark); }
        let changed = view.fill(snippets, titles);
        self.find_colours(of.clone(), asks);
        changed
    }

    fn find_colours(&self, of: ResultOf, asks: Vec<Paint>) {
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
    pub(super) fn canvas_painted(&mut self, of: &ResultOf, painted: Vec<Painted>) -> Effect {
        if let ResultOf::Sketch(id) = of {
            if let Some(view) = self.state.sketch_mut(*id) { for text in painted { view.wants |= view.paints.take(text); } }
        } else if let Some(view) = self.state.canvas_view_mut(of) { for text in painted { view.paint(text); } }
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
