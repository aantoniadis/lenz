//! Lineage's orchestration, the same for both adapters: **Where Did This Come From?** and **Where Does This Go?**
//! (optionally narrowed) on the name at the caret. The project's rules choose the Agent; a worker looks for a cached
//! answer, else gathers the Context Pack for that Agent's budget; the first-send confirmation names what is sent; a
//! second worker runs the Agent with Lenz's tools, streaming progress, and keeps the checked result in the cache.
//! Work for an older question, or after Cancel or Close, is dropped by its request number; a result whose asked line
//! changed while the Agent worked is refused. Its answer is a canvas ([`super::canvas`]).
use super::*;
use crate::agent::context::{Ask as PackAsk, Wanted};
use crate::agent::lineage::{LineageView, Origin, Status};
use crate::tabs::ResultOf;
use lenz_agent::ask::{self, Filter, Place, Runner};
use lenz_agent::cache::{self, Cache, Cached, Model};
use lenz_agent::config::{Agent, Feature};
use lenz_agent::context::Part;
use lenz_agent::live::Given;
use lenz_agent::result::Lines;
use lenz_agent::result::lineage::{Direction, Question};
use lenz_agent::run::{Ending, Outcome, Progress};
use lenz_agent::tools::{Cancel, Submitted, Task, Toolbox};

/// Why a Lineage question cannot be asked: no project folder.
pub const NO_PROJECT: &str = "Open a project folder first";
/// Why a Lineage question cannot be asked: the active tab is not a file of the project.
pub const NO_PROJECT_FILE: &str = "Open a file of the project";
/// Why a question cannot be asked: the Lineage or Sketch is in front, and a question is about the code at the caret.
pub const IN_RESULT: &str = "Go to the code to ask about it";
/// Why a Lineage question cannot be asked: the caret is not on a name.
pub const NO_NAME: &str = "Put the caret on a variable, parameter or field";
const NO_LINEAGE: &str = "Ask Where Did This Come From? or Where Does This Go? first";
const NOT_RUNNING: &str = "No Lineage question is running";
/// Lines around the asked line sent when no declaration holds it.
const AROUND: u32 = 20;

/// A Lineage command, the same from both adapters' menus, keys and clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineageCommand {
    /// Ask about the name at the caret.
    Ask { direction: Direction, filter: Option<Filter> },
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

/// How Lineage asks: the Agents in `agents.toml` unless a test gives a script, and where answers are cached.
pub(super) struct LineageEnv {
    runner: Arc<dyn Runner>,
    /// None: nothing is cached (tests that give no folder of their own).
    cache_root: Option<PathBuf>,
    /// The questions at work, each with its asked line's text.
    pub(super) works: Works,
    /// The asked Context Pack, waiting for the first-send confirmation.
    #[cfg(any(test, feature = "test-support"))]
    packs: Vec<String>,
}

impl LineageEnv {
    pub(super) fn user(runner: Arc<dyn Runner>) -> LineageEnv {
        let cache_root = if cfg!(any(test, feature = "test-support")) { None } else { cache::root() };
        LineageEnv { runner, cache_root, works: Works::default(),
            #[cfg(any(test, feature = "test-support"))]
            packs: Vec::new() }
    }
}

/// What workers and Agents do for a feature's questions, several at once: each is stopped alone, by its request.
#[derive(Default)]
pub(super) struct Works {
    next: u64,
    /// The text a question is about as it was asked, to refuse an answer once it changed.
    running: std::collections::HashMap<u64, (Cancel, Option<String>)>,
}

impl Works {
    /// A number no other question of the feature has in this session.
    pub(super) fn number(&mut self) -> u64 { self.next += 1; self.next }

    /// Numbers a question whose work begins.
    pub(super) fn start(&mut self) -> u64 {
        let request = self.number();
        self.running.insert(request, Default::default());
        request
    }

    /// What stops that question's work; one that is stopped already gets one that stops at once.
    pub(super) fn cancel(&self, request: u64) -> Cancel {
        self.running.get(&request).map_or_else(|| { let over = Cancel::default(); over.cancel(); over }, |work| work.0.clone())
    }

    pub(super) fn about(&mut self, request: u64, text: Option<String>) { if let Some(work) = self.running.get_mut(&request) { work.1 = text; } }

    pub(super) fn asked(&self, request: u64) -> Option<&str> { self.running.get(&request)?.1.as_deref() }

    pub(super) fn stop(&mut self, request: u64) { if let Some((cancel, _)) = self.running.remove(&request) { cancel.cancel(); } }

    pub(super) fn stop_all(&self) { for (cancel, _) in self.running.values() { cancel.cancel(); } }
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
        let view = self.state.lineage();
        match command_of(id)? {
            LineageCommand::Ask { direction, .. } => self.lineage_target(direction).err(),
            LineageCommand::Cancel => (!view.is_some_and(|v| v.status.running())).then_some(NOT_RUNNING),
            LineageCommand::Close => view.is_none().then_some(NO_LINEAGE),
        }
    }

    pub(super) fn lineage(&mut self, command: LineageCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match command {
            LineageCommand::Ask { direction, filter } => self.lineage_ask(direction, filter),
            LineageCommand::Cancel => {
                let Some(request) = self.state.lineage().filter(|v| v.status.running()).map(|v| v.request) else { return Effect::default() };
                let Some(view) = self.state.trace_mut(request) else { return Effect::default() };
                let confirming = view.status == Status::Confirming;
                view.status = Status::Cancelled;
                view.note("Cancelled".into());
                self.lineage_env.works.stop(request);
                if confirming { self.drop_consent(); }
                repaint
            }
            LineageCommand::Close => self.state.lineage().map(|v| v.request).map_or_else(Effect::default, |request| self.close_trace(request)),
        }
    }

    /// Closes a Lineage, stopping its work; nothing it was waiting for is shown.
    pub(super) fn close_trace(&mut self, request: u64) -> Effect {
        let Some(at) = self.state.traces.iter().position(|v| v.request == request) else { return Effect::default() };
        self.recording_lineage_closed(request);
        self.chat_keep_card(&ResultOf::Trace(request));
        let view = self.state.traces.remove(at);
        self.lineage_env.works.stop(request);
        if view.status == Status::Confirming { self.drop_consent(); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Shows a Lineage that was closed again, its steps checked against the code as it is now.
    pub(super) fn lineage_reopen(&mut self, mut view: LineageView) {
        if let (Some(graph), Some(workspace)) = (&view.graph, self.agent_workspace()) { view.fresh = Some(graph.freshness(&workspace)); }
        let of = ResultOf::Trace(view.request);
        self.state.traces.push(view);
        self.canvas_check(&of, &|_| true, &mut None);
    }

    /// A Lineage first-send confirmation the user answered Cancel: nothing was sent.
    fn lineage_unsent(&mut self, request: u64) {
        if let Some(view) = self.state.trace_mut(request).filter(|v| v.status == Status::Confirming) {
            view.status = Status::Cancelled;
            view.note("Nothing was sent".into());
            self.lineage_env.works.stop(request);
        }
    }

    fn lineage_ask(&mut self, direction: Direction, filter: Option<Filter>) -> Effect {
        let Ok(target) = self.lineage_target(direction) else { return Effect::default() };
        let request = self.lineage_env.works.start();
        // The same question is answered again in the tab it has.
        if let Some(before) = self.state.traces.iter().find(|v| v.question == target.question && v.filter == filter).map(|v| v.request) {
            self.close_trace(before);
            self.state.pass_tab(&ResultOf::Trace(before), ResultOf::Trace(request));
        }
        let mut view = LineageView { conversation: self.state.conversation(), ..LineageView::new(request, target.question.clone(), target.label.clone(), filter) };
        let agent = match self.choose_agent(Feature::Lineage) {
            Ok(agent) => agent,
            Err(why) => {
                view.status = Status::Failed(why);
                self.lineage_env.works.stop(request);
                self.lineage_shown(view);
                return Effect { repaint: true, ..Effect::default() };
            }
        };
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        view.note(format!("Gathering the code for {}", agent.id));
        self.lineage_shown(view);
        self.lineage_env.works.about(request, Some(target.text));
        let (tx, cancel, cache_root) = (self.tx.clone(), self.lineage_env.works.cancel(request), self.lineage_env.cache_root.clone());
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

    /// A new question's Lineage, with its card and its tab.
    fn lineage_shown(&mut self, view: LineageView) {
        let of = ResultOf::Trace(view.request);
        self.state.traces.push(view);
        self.chat_card(&of);
        self.show_result(&of);
    }

    /// A worker's report; one for a cancelled or a closed question is dropped.
    pub(super) fn lineage_done(&mut self, request: u64, event: LineageEvent) -> Effect {
        let effect = self.lineage_report(request, event);
        if !self.state.trace(request).is_some_and(|v| v.status.running()) { self.lineage_env.works.stop(request); }
        effect
    }

    fn lineage_report(&mut self, request: u64, event: LineageEvent) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let Some(view) = self.state.trace_mut(request).filter(|v| v.status.running()) else { return Effect::default() };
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
                repaint
            }
            LineageEvent::Packed { pack, summary } => {
                view.status = Status::Confirming;
                match self.ask_agent(Feature::Lineage, &summary, move |s| s.lineage_unsent(request), move |s, agent| s.lineage_run(request, agent, pack)) {
                    Ok(effect) => Effect { repaint: true, ..effect },
                    Err(why) => self.lineage_done(request, LineageEvent::Failed(why)),
                }
            }
            LineageEvent::Finished { outcome, model, limit } => {
                let report = outcome.report(limit);
                view.report = Some(report.clone());
                match outcome.ending {
                    Ending::Submitted(Submitted::Lineage(graph)) => {
                        let moved = self.lineage_asked_changed(request);
                        // Its other lines may have been edited while the Agent worked.
                        let Some(fresh) = self.agent_workspace().map(|w| graph.freshness(&w)) else { return repaint };
                        let Some(view) = self.state.trace_mut(request) else { return repaint };
                        if moved {
                            view.status = Status::Failed("The asked line changed while the Agent worked: ask again".into());
                            return repaint;
                        }
                        view.show(graph, Origin { model, cached: false, partial: false }, fresh);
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
    fn lineage_asked_changed(&self, request: u64) -> bool {
        let (Some(view), Some(asked)) = (self.state.trace(request), self.lineage_env.works.asked(request)) else { return false };
        let at = &view.question.at;
        self.code_lines(&at.file, at.start, at.start).is_some_and(|now| now.first().map(String::as_str) != Some(asked.trim_end_matches(['\r', '\n']).replace('\t', "    ").as_str()))
    }

    /// Runs the Agent once the question may be sent.
    fn lineage_run(&mut self, request: u64, agent: Agent, pack: Vec<Part>) -> Effect {
        let Some(view) = self.state.trace_mut(request).filter(|v| v.status.running()) else { return Effect::default() };
        view.status = Status::Asking { agent: agent.id.clone() };
        view.wait = Default::default();
        view.note(format!("Asking {}", agent.id));
        let (question, label, filter, conversation) = (view.question.clone(), view.label.clone(), view.filter, view.conversation);
        #[cfg(any(test, feature = "test-support"))]
        self.lineage_env.packs.push(lenz_agent::context::render(&pack));
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        let host = self.agents_host();
        let (tx, cancel, cache_root, runner) = (self.tx.clone(), self.lineage_env.works.cancel(request), self.lineage_env.cache_root.clone(), self.lineage_env.runner.clone());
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
