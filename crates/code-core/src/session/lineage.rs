//! Lineage's orchestration, the same for both adapters: **Where Did This Come From?** and **Where Does This Go?**
//! (optionally narrowed) on the name at the caret. The project's rules choose the Agent; a worker looks for a cached
//! answer, else gathers the Context Pack for that Agent's budget; the first-send confirmation names what is sent; a
//! second worker runs the Agent with Lenz's tools, streaming progress, and keeps the checked result in the cache.
//! Work for an older question, or after Cancel or Close, is dropped by its request number; a result whose asked line
//! changed while the Agent worked is refused. Replay's moves open each step's code.
use super::*;
use crate::agent::context::{Ask as PackAsk, Wanted};
use crate::agent::lineage::{Code, LineageView, Origin, Status, Step, View};
use lenz_agent::ask::{self, Filter, Place, Runner};
use lenz_agent::cache::{self, Cache, Cached, Model};
use lenz_agent::config::{Agent, Feature};
use lenz_agent::context::Part;
use lenz_agent::live::Given;
use lenz_agent::result::Lines;
use lenz_agent::result::lineage::{Direction, Question};
use lenz_agent::run::{Ending, Outcome, Progress};
use lenz_agent::tools::{Cancel, Submitted, Task, Toolbox};
use crate::text::SnapshotKey;

/// Why a Lineage question cannot be asked: no project folder.
pub const NO_PROJECT: &str = "Open a project folder first";
/// Why a Lineage question cannot be asked: the active tab is not a file of the project.
pub const NO_PROJECT_FILE: &str = "Open a file of the project";
/// Why a question cannot be asked: the Lineage or Sketch is in front, and a question is about the code at the caret.
pub const IN_RESULT: &str = "Go to the code to ask about it";
/// Why a Lineage question cannot be asked: the caret is not on a name.
pub const NO_NAME: &str = "Put the caret on a variable, parameter or field";
const NO_LINEAGE: &str = "Ask Where Did This Come From? or Where Does This Go? first";
const NO_GRAPH: &str = "The Lineage has no steps yet";
const AT_FIRST: &str = "Replay is at the first step";
const AT_LAST: &str = "Replay is at the last step";
const NOT_RUNNING: &str = "No Lineage question is running";
/// Lines around the asked line sent when no declaration holds it.
const AROUND: u32 = 20;

/// A Lineage command, the same from both adapters' menus, keys and clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineageCommand {
    /// Ask about the name at the caret.
    Ask { direction: Direction, filter: Option<Filter> },
    Step(Step),
    /// Select a node (by index).
    Select(usize),
    /// Switch between the diagram (tree) and Replay.
    ToggleReplay,
    Cancel,
    Close,
}

/// What a Lineage worker reports.
pub enum LineageEvent {
    /// A cached answer that still matches the code.
    Cached(Box<cache::Hit>),
    /// The Context Pack, and what it holds in a sentence for the confirmation.
    Packed { pack: Vec<Part>, summary: String },
    /// A line of progress.
    Progress(Progress),
    Finished { outcome: Box<Outcome>, model: Model, limit: u64 },
    Failed(String),
}

/// The asked name: its question, its name for titles and its line's text when asked.
struct Target {
    question: Question,
    label: String,
    text: String,
}

/// A tab, the text it shows and its project file.
type Document = (TabId, SnapshotKey, Option<String>);

/// How Lineage asks: the Agents in `agents.toml` unless a test gives a script, and where answers are cached.
pub(super) struct LineageEnv {
    runner: Arc<dyn Runner>,
    /// None: nothing is cached (tests that give no folder of their own).
    cache_root: Option<PathBuf>,
    pub(super) cancel: Cancel,
    next: u64,
    /// The asked line's text, to refuse a result once it changed.
    asked: Option<String>,
    /// Each tab's document and project file when a shown Lineage's steps were last checked; `None` with none shown.
    seen: Option<Vec<Document>>,
    /// The asked Context Pack, waiting for the first-send confirmation.
    #[cfg(any(test, feature = "test-support"))]
    packs: Vec<String>,
}

impl LineageEnv {
    pub(super) fn user(runner: Arc<dyn Runner>) -> LineageEnv {
        let cache_root = if cfg!(any(test, feature = "test-support")) { None } else { cache::root() };
        LineageEnv { runner, cache_root, cancel: Cancel::default(), next: 0, asked: None, seen: None,
            #[cfg(any(test, feature = "test-support"))]
            packs: Vec::new() }
    }

    /// Stops the current question's work and numbers the next.
    fn restart(&mut self) -> u64 {
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.next += 1;
        self.next
    }
}

fn model_of(agent: &Agent) -> Model {
    Model { agent: agent.id.clone(), model: agent.model.clone().unwrap_or_else(|| "default".into()) }
}

fn command_of(id: CommandId) -> Option<LineageCommand> {
    Some(match id {
        CommandId::LineageCameFrom => LineageCommand::Ask { direction: Direction::CameFrom, filter: None },
        CommandId::LineageGoesTo => LineageCommand::Ask { direction: Direction::GoesTo, filter: None },
        CommandId::LineageWhyNil => LineageCommand::Ask { direction: Direction::CameFrom, filter: Some(Filter::WhyNil) },
        CommandId::LineageWritesBefore => LineageCommand::Ask { direction: Direction::CameFrom, filter: Some(Filter::WritesBefore) },
        CommandId::LineageFirst => LineageCommand::Step(Step::First),
        CommandId::LineageBack => LineageCommand::Step(Step::Back),
        CommandId::LineageNext => LineageCommand::Step(Step::Next),
        CommandId::LineageLast => LineageCommand::Step(Step::Last),
        CommandId::LineageReplay => LineageCommand::ToggleReplay,
        CommandId::CancelLineage => LineageCommand::Cancel,
        CommandId::CloseLineage => LineageCommand::Close,
        _ => return None,
    })
}

impl Session {
    /// Ask Lineage through this runner and cache folder instead of the Agents in `agents.toml` and the user's cache.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lineage_env(&mut self, runner: Arc<dyn Runner>, cache_root: Option<PathBuf>) {
        self.lineage_env.runner = runner;
        self.lineage_env.cache_root = cache_root;
    }

    /// The Context Packs Lineage questions sent, in order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn lineage_packs_for_test(&self) -> &[String] { &self.lineage_env.packs }

    /// Drops the Packs kept for tests, so a long probe measures only what a release build keeps.
    #[cfg(test)]
    pub(crate) fn forget_lineage_packs_for_test(&mut self) { self.lineage_env.packs = Vec::new(); }

    /// The command a Lineage menu item runs.
    pub(crate) fn lineage_command_of(id: CommandId) -> Option<LineageCommand> { command_of(id) }

    /// The name at the caret of the active project file: the file, its zero-based line and the name.
    fn name_at_caret(&self) -> Result<(String, usize, String), &'static str> {
        let project = self.state.project.as_ref().ok_or(NO_PROJECT)?;
        if self.state.result_active() { return Err(IN_RESULT); }
        let tab = self.state.active().ok_or(NO_PROJECT_FILE)?;
        let view = self.state.view(tab.id).ok_or(NO_PROJECT_FILE)?;
        let file = crate::agent::lineage::project_file(project.root(), &tab.source).ok_or(NO_PROJECT_FILE)?;
        let caret = view.tab().selection().ok_or(NO_NAME)?;
        let snapshot = view.snapshot();
        let line = snapshot.line_of(caret.head);
        let name_at = |at: usize| snapshot.copy_range(snapshot.word_at(at)).filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_'));
        // A caret right after a name, where a double-click leaves it, is on that name too.
        let before = snapshot.previous_char_boundary(caret.head);
        let word = name_at(caret.head).or_else(|| (snapshot.line_of(before) == line).then(|| name_at(before)).flatten()).ok_or(NO_NAME)?;
        Ok((file, line, word))
    }

    /// What the chat's asks would follow, in at most `cols` columns: `count, line 4`, else why there is nothing. A long
    /// name is cut, never its line.
    pub fn chat_target(&self, cols: usize) -> String {
        match self.name_at_caret() {
            Ok((_, line, name)) => {
                let line = format!(", line {}", line + 1);
                crate::chrome::ellipsize(&crate::agent::chat::rows::visible(&name), cols.saturating_sub(line.len())) + &line
            }
            Err(why) => crate::chrome::ellipsize(if why == NO_NAME { crate::agent::chat::rows::NO_TARGET } else { why }, cols),
        }
    }

    /// That name as a Lineage question asks it.
    fn lineage_target(&self, direction: Direction) -> Result<Target, &'static str> {
        let (file, line, word) = self.name_at_caret()?;
        let snapshot = self.state.active().and_then(|tab| self.state.view(tab.id)).ok_or(NO_PROJECT_FILE)?.snapshot();
        let text = snapshot.line_range(line).and_then(|r| snapshot.copy_range(r)).unwrap_or_default();
        let line = line as u32 + 1;
        let at = lenz_agent::result::Anchor { file, start: line, end: line, symbol: Some(word.clone()) };
        Ok(Target { question: Question { direction, at }, label: word, text })
    }

    pub(super) fn lineage_disabled(&self, id: CommandId) -> Option<&'static str> {
        let view = self.state.lineage.as_ref();
        let graph = || view.and_then(|v| v.graph.as_ref());
        match command_of(id)? {
            LineageCommand::Ask { direction, .. } => self.lineage_target(direction).err(),
            LineageCommand::Step(step) => {
                let v = view.ok_or(NO_LINEAGE).ok();
                let Some(v) = v else { return Some(NO_LINEAGE) };
                let count = v.steps();
                if count == 0 { return Some(NO_GRAPH); }
                let at = v.step.min(count - 1);
                match step {
                    Step::First | Step::Back if at == 0 => Some(AT_FIRST),
                    Step::Next | Step::Last if at + 1 >= count => Some(AT_LAST),
                    _ => None,
                }
            }
            LineageCommand::Select(_) => None,
            LineageCommand::ToggleReplay => if view.is_none() { Some(NO_LINEAGE) } else if graph().is_none() { Some(NO_GRAPH) } else { None },
            LineageCommand::Cancel => (!view.is_some_and(|v| v.status.running())).then_some(NOT_RUNNING),
            LineageCommand::Close => view.is_none().then_some(NO_LINEAGE),
        }
    }

    /// Whether Replay is on, for its menu item's check mark.
    pub(super) fn lineage_on(&self, id: CommandId) -> Option<bool> {
        (id == CommandId::LineageReplay).then(|| self.state.lineage.as_ref().is_some_and(|v| v.view == View::Replay))
    }

    pub(super) fn lineage(&mut self, command: LineageCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match command {
            LineageCommand::Ask { direction, filter } => self.lineage_ask(direction, filter),
            LineageCommand::Step(step) => {
                let Some(view) = self.state.lineage.as_mut() else { return Effect::default() };
                view.go(step);
                self.lineage_code();
                repaint
            }
            LineageCommand::Select(node) => {
                let Some(view) = self.state.lineage.as_mut() else { return Effect::default() };
                if !view.select(node) { return Effect::default(); }
                self.lineage_code();
                repaint
            }
            LineageCommand::ToggleReplay => {
                let Some(view) = self.state.lineage.as_mut().filter(|v| v.graph.is_some()) else { return Effect::default() };
                if view.view == View::Replay {
                    view.view = View::Diagram;
                    return repaint;
                }
                view.replay();
                self.lineage_code();
                repaint
            }
            LineageCommand::Cancel => {
                let Some(view) = self.state.lineage.as_mut().filter(|v| v.status.running()) else { return Effect::default() };
                let confirming = view.status == Status::Confirming;
                view.status = Status::Cancelled;
                view.note("Cancelled".into());
                self.lineage_env.restart();
                if confirming { self.drop_consent(); }
                repaint
            }
            LineageCommand::Close => self.close_lineage(),
        }
    }

    /// The command a key in the Lineage's tab gives. `cards`: the adapter draws the steps as cards, one after the other,
    /// so Up and Down step as Left and Right do; without them they move through the list. A key with Ctrl, Cmd or Alt is
    /// the editor's.
    pub fn lineage_key(&self, key: &lenz_content::field_edit::Key, page: usize, cards: bool) -> Option<Command> {
        let view = self.state.lineage.as_ref()?;
        if key.control || key.command || key.alt { return None; }
        let step = |step: Step| Some(Command::Lineage(LineageCommand::Step(step)));
        let rows = view.rows();
        let at = view.selected_row(&rows).unwrap_or(0);
        let to = match key.name {
            "enter" => return Some(Command::OpenResultCode),
            "r" => return Some(Command::Lineage(LineageCommand::ToggleReplay)),
            "left" => return step(Step::Back),
            "right" => return step(Step::Next),
            "up" if cards => return step(Step::Back),
            "down" if cards => return step(Step::Next),
            "home" if cards => return step(Step::First),
            "end" if cards => return step(Step::Last),
            "up" => at.saturating_sub(1),
            "down" => at + 1,
            "pageup" => at.saturating_sub(page),
            "pagedown" => at.saturating_add(page),
            "home" => 0,
            "end" => usize::MAX,
            _ => return None,
        };
        Some(Command::Lineage(LineageCommand::Select(rows.get(to.min(rows.len().saturating_sub(1)))?.node)))
    }

    /// Closes the Lineage, stopping its work; nothing it was waiting for is shown.
    pub(super) fn close_lineage(&mut self) -> Effect {
        if self.state.lineage.is_none() { return Effect::default(); }
        self.recording_lineage_closed();
        self.chat_keep_card();
        let Some(view) = self.state.lineage.take() else { return Effect::default() };
        self.lineage_env.restart();
        if view.status == Status::Confirming { self.drop_consent(); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Shows a Lineage that was closed or replaced again, its steps checked against the code as it is now.
    pub(super) fn lineage_reopen(&mut self, mut view: LineageView) {
        if let (Some(graph), Some(workspace)) = (&view.graph, self.agent_workspace()) { view.fresh = Some(graph.freshness(&workspace)); }
        self.state.lineage = Some(view);
        self.lineage_code();
    }

    /// After each input: the steps in a file whose document changed, opened or closed are checked against its text.
    /// Nothing to do without a shown Lineage.
    pub(super) fn lineage_watch(&mut self) -> bool {
        let Some(root) = self.state.project.as_ref().map(|p| p.root()).filter(|_| self.state.lineage.as_ref().is_some_and(|v| v.graph.is_some())) else {
            self.lineage_env.seen = None;
            return false;
        };
        let state = &self.state;
        let documents = || state.tabs.iter().filter_map(|t| Some((t, state.source(t.id)?.key())));
        if self.lineage_env.seen.as_ref().is_some_and(|seen| documents().map(|(t, key)| (t.id, key)).eq(seen.iter().map(|(id, key, _)| (*id, *key)))) { return false; }
        let now: Vec<_> = documents().map(|(t, key)| (t.id, key, crate::agent::lineage::project_file(root, &t.source))).collect();
        let Some(before) = self.lineage_env.seen.replace(now.clone()) else { return false };
        let differ = |a: &[Document], b: &[Document]| a.iter().filter(|d| !b.contains(d)).filter_map(|d| d.2.clone()).collect::<Vec<_>>();
        let mut files = differ(&now, &before);
        files.extend(differ(&before, &now));
        files.retain(|file| self.state.lineage.as_ref().and_then(|v| v.graph.as_ref()).is_some_and(|g| g.touches(file)));
        if files.is_empty() { return false; }
        let Some(workspace) = self.agent_workspace() else { return false };
        let Some(LineageView { graph: Some(graph), fresh: Some(fresh), .. }) = self.state.lineage.as_mut() else { return false };
        graph.refresh(fresh, &|file| files.iter().any(|f| f == file), &workspace);
        self.lineage_code();
        true
    }

    /// A Lineage first-send confirmation the user answered Cancel: nothing was sent.
    pub(super) fn lineage_consent_cancelled(&mut self) {
        if let Some(view) = self.state.lineage.as_mut().filter(|v| v.status == Status::Confirming) {
            view.status = Status::Cancelled;
            view.note("Nothing was sent".into());
            self.lineage_env.restart();
        }
    }

    /// Reads the code around the selected step.
    fn lineage_code(&mut self) {
        let Some((file, start, end)) = self.state.lineage.as_ref().map(|v| { let (file, start, end) = v.place(); (file.to_owned(), start, end) }) else { return };
        let (first, last) = Code::wanted(start, end);
        let lines = self.code_lines(&file, first, last);
        if let Some(view) = self.state.lineage.as_mut() { view.code = lines.map(|lines| Code { file, start, end, first, lines }); }
    }

    fn lineage_ask(&mut self, direction: Direction, filter: Option<Filter>) -> Effect {
        let Ok(target) = self.lineage_target(direction) else { return Effect::default() };
        // One Agent panel at a time: a Lineage question replaces an open Sketch and its picker, and a Recording of
        // the Lineage it replaces.
        self.close_sketch();
        self.recording_lineage_closed();
        self.chat_keep_card();
        let request = self.lineage_env.restart();
        if self.state.lineage.as_ref().is_some_and(|v| v.status == Status::Confirming) { self.drop_consent(); }
        let mut view = LineageView { conversation: self.state.conversation(), ..LineageView::new(request, target.question.clone(), target.label.clone(), filter) };
        let agent = match self.choose_agent(Feature::Lineage) {
            Ok(agent) => agent,
            Err(why) => {
                view.status = Status::Failed(why);
                self.state.lineage = Some(view);
                self.chat_card();
                self.show_result();
                return Effect { repaint: true, ..Effect::default() };
            }
        };
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        view.note(format!("Gathering the code for {}", agent.id));
        self.state.lineage = Some(view);
        self.lineage_code();
        self.chat_card();
        self.show_result();
        self.lineage_env.asked = Some(target.text.clone());
        let (tx, cancel, cache_root) = (self.tx.clone(), self.lineage_env.cancel.clone(), self.lineage_env.cache_root.clone());
        let (model, budget, explores) = (model_of(&agent), ask::budget(&agent), ask::explores(&agent));
        let question = target.question;
        let text = ask::lineage_question(&question, &target.label, filter);
        let send = move |event| { let _ = tx.send_blocking(Completion::Lineage { request, event }); };
        let started = std::thread::Builder::new().name("lineage-pack".into()).spawn(move || {
            if filter.is_none() && let Some(root) = cache_root {
                let mut cache = Cache::open(&root, workspace.root());
                let asked = cache::Ask::Lineage(question.clone());
                let hit = cache.get(&asked, &model, &workspace).or_else(|| cache.overlapping(&question, &model, &workspace));
                if let Some(hit) = hit.filter(|h| h.fresh.all_current()) { return send(LineageEvent::Cached(Box::new(hit))); }
            }
            let line = question.at.start;
            let lines = workspace.enclosing(&question.at.file, line).unwrap_or(Lines { start: line.saturating_sub(AROUND).max(1), end: line + AROUND });
            let wanted = Wanted { file: question.at.file.clone(), lines, why: "the asked code".into(), focus: Some(line) };
            let ask = PackAsk { text, target: Some(wanted), related: Vec::new() };
            send(match workspace.pack(&ask, budget, explores, &cancel) {
                Ok(pack) => LineageEvent::Packed { summary: crate::agent::context::sends(&pack, explores), pack: pack.parts },
                Err(why) => LineageEvent::Failed(why),
            });
        });
        if started.is_err() { return self.lineage_done(request, LineageEvent::Failed("Lenz could not start a worker thread".into())); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// A worker's report; one for an older question, a cancelled or a closed one is dropped.
    pub(super) fn lineage_done(&mut self, request: u64, event: LineageEvent) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(view) = self.state.lineage.as_mut().filter(|v| v.request == request && v.status.running()) else { return Effect::default() };
        match event {
            LineageEvent::Progress(p) => { view.progress(&p); repaint }
            LineageEvent::Failed(why) => {
                view.note(why.clone());
                view.status = Status::Failed(why);
                repaint
            }
            LineageEvent::Cached(hit) => {
                let cache::Hit { result, model, fresh, partial } = *hit;
                let (Cached::Lineage(graph), cache::Freshness::Lineage(fresh)) = (result, fresh) else { return Effect::default() };
                view.report = Some(format!("From the cache: {} · {}{}", model.agent, model.model, if partial { ", part of a larger Lineage" } else { "" }));
                view.show(graph, Origin { model, cached: true, partial }, fresh);
                self.lineage_code();
                repaint
            }
            LineageEvent::Packed { pack, summary } => {
                view.status = Status::Confirming;
                match self.ask_agent(Feature::Lineage, &summary, move |s, agent| s.lineage_run(request, agent, pack)) {
                    Ok(effect) => Effect { repaint: true, ..effect },
                    Err(why) => self.lineage_done(request, LineageEvent::Failed(why)),
                }
            }
            LineageEvent::Finished { outcome, model, limit } => {
                let report = outcome.report(limit);
                view.report = Some(report.clone());
                match outcome.ending {
                    Ending::Submitted(Submitted::Lineage(graph)) => {
                        let moved = self.lineage_asked_changed();
                        // Its other lines may have been edited while the Agent worked.
                        let Some(fresh) = self.agent_workspace().map(|w| graph.freshness(&w)) else { return repaint };
                        let Some(view) = self.state.lineage.as_mut() else { return repaint };
                        if moved {
                            view.status = Status::Failed("The asked line changed while the Agent worked: ask again".into());
                            return repaint;
                        }
                        view.show(graph, Origin { model, cached: false, partial: false }, fresh);
                        self.lineage_code();
                        self.state.messages.push(format!("Lineage: {report}"));
                    }
                    Ending::Cancelled => view.status = Status::Cancelled,
                    Ending::Submitted(Submitted::Sketch(_)) => view.status = Status::Failed("The Agent answered with a Sketch".into()),
                    Ending::Submitted(Submitted::Recording(_)) => view.status = Status::Failed("The Agent answered with a Recording driver".into()),
                    Ending::Submitted(Submitted::Answer(_)) => view.status = Status::Failed("The Agent answered in words, not with a Lineage".into()),
                    Ending::Limit | Ending::NoResult(_) | Ending::Failed(_) => view.status = Status::Failed(report),
                }
                repaint
            }
        }
    }

    /// Whether the asked line reads differently now.
    fn lineage_asked_changed(&self) -> bool {
        let (Some(view), Some(asked)) = (self.state.lineage.as_ref(), self.lineage_env.asked.as_deref()) else { return false };
        let at = &view.question.at;
        self.code_lines(&at.file, at.start, at.start).is_some_and(|now| now.first().map(String::as_str) != Some(asked.trim_end_matches(['\r', '\n']).replace('\t', "    ").as_str()))
    }

    /// Runs the Agent once the question may be sent.
    fn lineage_run(&mut self, request: u64, agent: Agent, pack: Vec<Part>) -> Effect {
        let Some(view) = self.state.lineage.as_mut().filter(|v| v.request == request && v.status.running()) else { return Effect::default() };
        view.status = Status::Asking { agent: agent.id.clone() };
        view.wait = Default::default();
        view.note(format!("Asking {}", agent.id));
        let (question, label, filter, conversation) = (view.question.clone(), view.label.clone(), view.filter, view.conversation);
        #[cfg(any(test, feature = "test-support"))]
        self.lineage_env.packs.push(lenz_agent::context::render(&pack));
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        let host = self.agents_host();
        let (tx, cancel, cache_root, runner) = (self.tx.clone(), self.lineage_env.cancel.clone(), self.lineage_env.cache_root.clone(), self.lineage_env.runner.clone());
        let relay = std::env::current_exe().unwrap_or_default();
        let progress_tx = tx.clone();
        let started = std::thread::Builder::new().name("lineage-run".into()).spawn(move || {
            let send = |event| { let _ = tx.send_blocking(Completion::Lineage { request, event }); };
            let key = match host.map(|h| h.read_key(&agent)).transpose() {
                Ok(key) => key.flatten(),
                Err(why) => return send(LineageEvent::Failed(why)),
            };
            let model = model_of(&agent);
            let mut toolbox = Toolbox::new(Task::Lineage(question.clone()), &workspace, &workspace, &workspace);
            let text = ask::lineage_question(&question, &label, filter);
            let asked = lenz_agent::run::Ask { system: ask::LINEAGE_SYSTEM, question: &text, limits: ask::limits(&agent) };
            let place = Place { root: workspace.root(), relay: &relay };
            let given = Given { pack, conversation, ..Given::default() };
            let mut news = crate::agent::wait::News::default();
            let mut progress = |p: Progress| {
                if !news.is(&p) { return; }
                let _ = progress_tx.send_blocking(Completion::Lineage { request, event: LineageEvent::Progress(p) });
            };
            let outcome = runner.run(&agent, key, &mut toolbox, asked, &given, place, &cancel, &mut progress);
            if let (Ending::Submitted(Submitted::Lineage(graph)), None, Some(root)) = (&outcome.ending, filter, cache_root) {
                let _ = Cache::open(&root, workspace.root()).put(&cache::Ask::Lineage(question), &model, Cached::Lineage(graph.clone()), &workspace);
            }
            send(LineageEvent::Finished { outcome: Box::new(outcome), model, limit: agent.max_question_tokens });
        });
        if started.is_err() { return self.lineage_done(request, LineageEvent::Failed("Lenz could not start a worker thread".into())); }
        Effect { repaint: true, ..Effect::default() }
    }
}

/// An Agent for tests: it waits while `hold` is set (Cancel stops it), then submits each of `answers` in turn with
/// its task's submit tool until Lenz accepts one, recording each question it was asked. When Lenz accepts none, the
/// last answer is the run's partial result, as a real run reports it.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct ScriptedAgent {
    pub answers: Vec<String>,
    /// The changes it proposes before it answers a chat question, as `propose_change` takes them.
    pub changes: std::sync::Mutex<Vec<serde_json::Value>>,
    /// What it draws as soon as a chat question arrives, as `draw_canvas` takes it, and what Lenz replied.
    pub draws: std::sync::Mutex<Vec<serde_json::Value>>,
    pub replies: std::sync::Mutex<Vec<String>>,
    pub hold: std::sync::atomic::AtomicBool,
    pub asked: std::sync::Mutex<Vec<String>>,
    /// What each question told it of its task: the system text.
    pub told: std::sync::Mutex<Vec<String>>,
    /// The chat conversation each question was asked in.
    pub conversations: std::sync::Mutex<Vec<u64>>,
    /// How often all its conversations were ended, and which were ended alone.
    pub closed: std::sync::atomic::AtomicUsize,
    pub ended: std::sync::Mutex<Vec<u64>>,
    /// How many questions were cancelled while `hold` was set.
    pub cancelled: std::sync::atomic::AtomicUsize,
    /// It keeps its conversation: each question is asked in the one before it.
    pub continues: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl Runner for ScriptedAgent {
    fn close(&self) { self.closed.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }

    fn end(&self, conversation: u64) { self.ended.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(conversation); }

    fn run(&self, _: &Agent, _: Option<String>, toolbox: &mut Toolbox<'_>, ask: lenz_agent::run::Ask<'_>, given: &Given, _: Place<'_>,
        cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        use std::sync::atomic::Ordering;
        self.conversations.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(given.conversation);
        self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(given.replayed(ask.question));
        self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(ask.system.to_owned());
        for drawing in if toolbox.task.is_chat() { self.draws.lock().unwrap().clone() } else { Vec::new() } {
            let reply = toolbox.call("draw_canvas", &drawing.to_string(), cancel);
            progress(Progress::Tool { name: "draw_canvas".into(), summary: drawing["canvas"]["title"].as_str().unwrap_or_default().into(), is_error: reply.is_error });
            self.replies.lock().unwrap().push(reply.text);
        }
        let outcome = |ending, turns| Outcome { turns, unsent: if self.continues { 0 } else { given.left_out.len() }, ..Outcome::ended(ending) };
        while self.hold.load(Ordering::Relaxed) {
            if cancel.is_cancelled() { self.cancelled.fetch_add(1, Ordering::Relaxed); return outcome(Ending::Cancelled, 0); }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        for change in if toolbox.task.is_chat() { self.changes.lock().unwrap().clone() } else { Vec::new() } {
            let reply = toolbox.call("propose_change", &change.to_string(), cancel);
            progress(Progress::Tool { name: "propose_change".into(), summary: change["file"].as_str().unwrap_or_default().into(), is_error: reply.is_error });
        }
        let tool = toolbox.task.submit().name();
        for (turn, answer) in self.answers.iter().enumerate() {
            let reply = toolbox.call(tool, answer, cancel);
            progress(Progress::Tool { name: tool.into(), summary: String::new(), is_error: reply.is_error });
            if let Some(result) = reply.submitted { return outcome(Ending::Submitted(result), turn + 1); }
        }
        let mut failed = outcome(Ending::NoResult("Lenz could not accept the model's answer".into()), self.answers.len());
        failed.partial = self.answers.last().cloned();
        failed
    }
}


/// The scripted Lineage scenario the core's, the GUI's and the TUI's tests replay: a Ruby project where `count` at
/// line 4 of cart.rb came from a request's `qty`, and a local Agent set up for it.
#[cfg(any(test, feature = "test-support"))]
pub mod lineage_demo {
    /// `agents.toml` with one local Agent: no first-send confirmation.
    pub const LOCAL: &str = "default = \"local\"\n[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"qwen\"\n";

    pub const CART: &str = "class Cart\n  def add(item, qty)\n    count = qty.to_i\n    @total = count * 2\n  end\nend\n";
    pub const ORDERS: &str = "class Orders\n  def create(params)\n    qty = params[:qty]\n    Cart.new.add(nil, qty)\n  end\nend\n";

    /// Where `count` at line 4 of cart.rb came from: the request's qty, passed to add, converted, used.
    pub fn answer() -> String {
        serde_json::json!({
            "focus": "used",
            "nodes": [
                {"id": "param", "kind": "source", "source": "request", "anchor": {"file": "orders.rb", "start": 3, "end": 3, "symbol": "qty"},
                 "label": "params[:qty]", "explanation": "The quantity arrives with the request.", "value": "\"3\""},
                {"id": "qty", "kind": "transform", "anchor": {"file": "cart.rb", "start": 2, "end": 2, "symbol": "qty"},
                 "label": "qty", "explanation": "add receives it.", "value": "\"3\""},
                {"id": "count", "kind": "transform", "anchor": {"file": "cart.rb", "start": 3, "end": 3, "symbol": "count"},
                 "label": "count", "explanation": "Converted to a number.", "value": "3"},
                {"id": "used", "kind": "target", "anchor": {"file": "cart.rb", "start": 4, "end": 4, "symbol": "count"},
                 "label": "count", "explanation": "Doubled into the total.", "value": "3"}
            ],
            "edges": [
                {"from": "param", "to": "qty", "kind": "passed", "explanation": "Passed to add.", "at": {"file": "orders.rb", "start": 4, "end": 4, "symbol": "add"}},
                {"from": "qty", "to": "count", "kind": "assigned", "explanation": "qty.to_i"},
                {"from": "count", "to": "used", "kind": "renamed", "explanation": "Read on the next line."}
            ]
        }).to_string()
    }
}
