//! Recording's orchestration, the same for both adapters: **Record Values…** on a shown Lineage asks the Agent the
//! Lineage uses for a driver, written to the recipe of the asked file's language; Lenz turns its answer into a
//! [`Plan`] the user confirms (Run or Cancel, before anything runs or is written). A worker then makes a throwaway Git
//! worktree when the driver changes project files, writes the plan's files, and the driver runs in a terminal tab
//! (cancellable, its output visible) with the probes' file named by `LENZ_PROBE_FILE`. Each wake reads the probes
//! (bounded, redacted); once the program ends their values replace the Lineage's examples, the worktree, the scratch
//! driver and the probes' file are removed, and each file the run added to the project is offered to keep or remove.
//! Work for an older request, after Cancel or for a closed or replaced Lineage is dropped by its request number.
use super::*;
use super::test_runs::PrivateDir;
use crate::agent::context::{Ask as PackAsk, Wanted};
use crate::agent::lineage::LineageView;
use crate::agent::recording::{self as rec, Plan, Reader, Recipe};
use std::collections::HashMap;
use std::ffi::OsString;
use lenz_agent::ask::{self, Place, RecordingStep, Runner};
use lenz_agent::config::{Agent, Feature};
use lenz_agent::context::Part;
use lenz_agent::live::Given;
use lenz_agent::result::Lines;
use lenz_agent::result::recording::PROBE_ENV;
use lenz_agent::run::{Ending, Outcome, Progress};
use lenz_agent::tools::{Cancel, Submitted, Task, Toolbox};

const NO_LINEAGE: &str = "Ask Where Did This Come From? or Where Does This Go? first";
const NO_GRAPH: &str = "The Lineage has no steps yet";
const LINEAGE_BUSY: &str = "Wait for the Lineage to finish";
/// Why Record Values… is unavailable: no recipe covers the asked file's language.
pub const NO_RECIPE: &str = "Recording does not support this language yet";
/// Why Record Values… is unavailable: the folder is not trusted, and Recording runs its code.
pub const NOT_TRUSTED: &str = "Trust this folder first: Recording runs its code";
const BUSY: &str = "A Recording is in progress";
const REVIEWING: &str = "Keep or remove the last Recording's files first";
const NOT_RECORDING: &str = "No Recording is in progress";
const NO_HITS: &str = "The selected step has no other recorded hit";
/// The terminal tab Recordings run in, reused by the next.
const REUSE: &str = "lenz-recording";
/// Lines around a step sent when no declaration holds it.
const AROUND: u32 = 20;
/// The Recording plan's confirmation title.
pub const PLAN_TITLE: &str = "Record values?";
/// The title of the question about a file a Recording added to the project.
pub const REVIEW_TITLE: &str = "Keep the Recording's file?";

/// A Recording command, the same from both adapters' menus, keys and clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingCommand {
    /// Ask the Agent for a driver for the shown Lineage.
    Start,
    /// Stop it: before the run nothing runs; during the run its program is stopped and nothing is recorded.
    Cancel,
    /// Show the selected step's next (or previous) recorded hit.
    Hit { forward: bool },
}

/// What a Recording's workers report.
pub enum RecordingEvent {
    /// The Context Pack, rendered, and what it holds in a sentence for the confirmation.
    Packed { pack: Vec<Part>, summary: String },
    Progress(String),
    Finished { outcome: Box<Outcome>, agent: String, limit: u64 },
    /// The worktree is made and the plan's files written: the run can start.
    Prepared(Result<Prepared, String>),
    /// The worktree and scratch files are removed; what could not be, in a line each.
    Cleaned(Vec<String>),
    Failed(String),
}

/// A throwaway Git worktree of the project, removed when cleaned up or dropped.
struct Worktree {
    root: PathBuf,
    path: PathBuf,
    removed: bool,
}

impl Worktree {
    fn remove(&mut self) -> Result<(), String> {
        if self.removed { return Ok(()); }
        let path = self.path.to_string_lossy().into_owned();
        if lenz_content::git::run(&self.root, &["worktree", "remove", "--force", &path]).is_err() {
            let _ = std::fs::remove_dir_all(&self.path);
            let _ = lenz_content::git::run(&self.root, &["worktree", "prune"]);
        }
        self.removed = !self.path.exists();
        if self.removed { Ok(()) } else { Err(format!("Lenz could not remove the throwaway copy at {path}")) }
    }
}

impl Drop for Worktree {
    fn drop(&mut self) { let _ = self.remove(); }
}

/// Where the run happens and what Lenz wrote for it.
pub struct Prepared {
    cwd: PathBuf,
    worktree: Option<Worktree>,
    /// Files written into the project itself (no worktree), relative to it, with the folders made for them.
    written: Vec<String>,
    folders: Vec<PathBuf>,
    /// The folder of stand-in programs put first on the run's PATH, in the private folder.
    stand_ins: Option<PathBuf>,
}

/// Where a Recording is.
enum Phase {
    Idle,
    /// Gathering the code, waiting for the first-send confirmation, or the Agent writing the driver.
    Asking { lineage: u64, recipe: Box<Recipe> },
    /// The plan waits for Run or Cancel.
    Confirming { lineage: u64, plan: Box<Plan> },
    /// A worker makes the worktree and writes the files.
    Preparing { lineage: u64, plan: Box<Plan>, cancelled: bool },
    Running(Box<Run>),
}

struct Run {
    lineage: u64,
    plan: Plan,
    terminal: crate::terminal::Id,
    generation: u64,
    reader: Reader,
    prepared: Prepared,
    cancelled: bool,
}

/// A file the run added to the project, waiting for Keep or Remove.
struct Added {
    path: String,
    content: String,
    /// Already in the project (the run had no worktree); else written there only on Keep.
    written: bool,
}

/// The files the last run added, asked about one at a time.
struct Review {
    root: PathBuf,
    files: Vec<Added>,
    folders: Vec<PathBuf>,
    kept: Vec<String>,
}

/// How Recording asks and runs: the Agents in `agents.toml` and this build's recipes unless a test gives its own.
pub(super) struct RecordingEnv {
    runner: Arc<dyn Runner>,
    recipes: Vec<Recipe>,
    pub(super) cancel: Cancel,
    next: u64,
    phase: Phase,
    /// The waiting first-send confirmation is the Recording's.
    confirming: bool,
    review: Option<Review>,
    dir: Option<PrivateDir>,
    /// Cleanups still running, so tests (and a quick second Recording) can wait for them.
    cleaning: usize,
    /// How long each project's last build took, for the next plan.
    builds: HashMap<PathBuf, std::time::Duration>,
}

impl RecordingEnv {
    pub(super) fn user(runner: Arc<dyn Runner>) -> RecordingEnv {
        RecordingEnv { runner, recipes: rec::recipes().to_vec(), cancel: Cancel::default(), next: 0, phase: Phase::Idle, confirming: false,
            review: None, dir: None, cleaning: 0, builds: HashMap::new() }
    }

    fn restart(&mut self) -> u64 {
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.confirming = false;
        self.next += 1;
        self.next
    }

    fn private_dir(&mut self) -> std::io::Result<PathBuf> {
        if let Some(dir) = &self.dir { return Ok(dir.path().to_path_buf()); }
        Ok(self.dir.insert(PrivateDir::named("lenz-recording")?).path().to_path_buf())
    }

    fn busy(&self) -> bool { !matches!(self.phase, Phase::Idle) }

    /// The Lineage it records for.
    fn lineage(&self) -> Option<u64> {
        match &self.phase {
            Phase::Asking { lineage, .. } | Phase::Confirming { lineage, .. } | Phase::Preparing { lineage, .. } => Some(*lineage),
            Phase::Running(run) => Some(run.lineage),
            Phase::Idle => None,
        }
    }
}

fn command_of(id: CommandId) -> Option<RecordingCommand> {
    Some(match id {
        CommandId::RecordValues => RecordingCommand::Start,
        CommandId::CancelRecording => RecordingCommand::Cancel,
        CommandId::RecordingPreviousHit => RecordingCommand::Hit { forward: false },
        CommandId::RecordingNextHit => RecordingCommand::Hit { forward: true },
        _ => return None,
    })
}

impl Session {
    /// Record through this runner and these recipes instead of the Agents in `agents.toml` and this build's recipes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recording_env(&mut self, runner: Arc<dyn Runner>, recipes: Vec<Recipe>) {
        self.recording_env.runner = runner;
        self.recording_env.recipes = recipes;
    }

    /// The private folder a Recording's scratch driver, probes and worktree go in, once one was needed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn recording_dir_for_test(&self) -> Option<PathBuf> { self.recording_env.dir.as_ref().map(|d| d.path().to_path_buf()) }

    /// Whether a Recording's cleanup is still running.
    #[cfg(any(test, feature = "test-support"))]
    pub fn recording_cleaning_for_test(&self) -> bool { self.recording_env.cleaning > 0 }

    /// Whether a Recording is under way: asking, confirming, preparing or running.
    pub fn recording(&self) -> bool { self.recording_env.busy() }

    /// The command a Recording menu item runs.
    pub(crate) fn recording_command_of(id: CommandId) -> Option<RecordingCommand> { command_of(id) }

    /// The Lineage a Recording is under way for.
    pub fn recording_of(&self) -> Option<u64> { self.recording_env.lineage() }

    /// The recipe for a Lineage's asked file.
    fn recording_recipe(&self, view: &LineageView) -> Option<Recipe> {
        self.recording_env.recipes.iter().copied().find(|r| r.records(&view.question.at.file))
    }

    /// Why AI Features cannot be turned off now: the files a Recording added wait for Keep or Remove, and the
    /// setting neither deletes nor keeps a file for the user.
    pub(super) fn ai_features_disabled(&self) -> Option<&'static str> {
        (self.state.ai_on() && self.recording_env.review.is_some()).then_some(REVIEWING)
    }

    pub(super) fn recording_disabled(&self, id: CommandId) -> Option<&'static str> {
        let view = self.state.lineage();
        match command_of(id)? {
            RecordingCommand::Start => {
                let view = view.ok_or(NO_LINEAGE).ok();
                let Some(view) = view else { return Some(NO_LINEAGE) };
                if view.status.running() { return Some(LINEAGE_BUSY); }
                if view.graph.as_ref().is_none_or(|g| g.steps.is_empty()) { return Some(NO_GRAPH); }
                if self.recording_env.busy() { return Some(BUSY); }
                if self.recording_env.review.is_some() { return Some(REVIEWING); }
                if self.recording_recipe(view).is_none() { return Some(NO_RECIPE); }
                (self.folder_trust() != Some(crate::semantics::provider::Trust::Trusted)).then_some(NOT_TRUSTED)
            }
            RecordingCommand::Cancel => (!self.recording_env.busy()).then_some(NOT_RECORDING),
            RecordingCommand::Hit { forward } => {
                let Some(view) = view else { return Some(NO_LINEAGE) };
                let record = view.selected().and_then(|n| view.recorded(n));
                let other = record.is_some_and(|r| if forward { r.hit + 1 < r.hits.len() } else { r.hit > 0 });
                (!other).then_some(NO_HITS)
            }
        }
    }

    pub(super) fn recording_command(&mut self, command: RecordingCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match command {
            RecordingCommand::Start => self.recording_start(),
            RecordingCommand::Cancel => self.recording_cancel(),
            RecordingCommand::Hit { forward } => {
                let Some(view) = self.state.lineage().map(|v| v.request).and_then(|request| self.state.trace_mut(request)) else { return Effect::default() };
                if view.step_hit(forward) { repaint } else { Effect::default() }
            }
        }
    }

    /// Notes a Recording's progress in its Lineage's status and log.
    fn recording_note(&mut self, lineage: u64, line: String) {
        if let Some(view) = self.state.trace_mut(lineage) {
            view.note(line.clone());
            view.recording_note = Some(line);
        }
    }

    /// Ends the Recording that is not running yet, with `why` in its Lineage.
    fn recording_failed(&mut self, why: String) -> Effect {
        let lineage = self.recording_env.lineage();
        self.recording_env.phase = Phase::Idle;
        self.recording_env.restart();
        if let Some(lineage) = lineage { self.recording_note(lineage, format!("Recording: {why}")); }
        self.state.messages.push(format!("Recording: {why}"));
        Effect { repaint: true, ..Effect::default() }
    }

    fn recording_start(&mut self) -> Effect {
        if let Some(why) = self.recording_disabled(CommandId::RecordValues) {
            return self.command(Command::Notice(format!("{}: {why}", CommandId::RecordValues.label())));
        }
        let Some((view, recipe)) = self.state.lineage().and_then(|view| Some((view, self.recording_recipe(view)?))) else { return Effect::default() };
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Effect::default() };
        let recipe = recipe.for_project(&root);
        let Some(graph) = view.graph.as_ref() else { return Effect::default() };
        let lineage = view.request;
        let asked = view.question.at.clone();
        let mut places: Vec<(String, u32)> = Vec::new();
        for node in graph.steps.iter().filter_map(|&i| graph.nodes.get(i)) {
            let place = (node.anchor.anchor.file.clone(), node.anchor.anchor.start);
            if place.0 != asked.file || place.1 != asked.start { places.push(place); }
        }
        let request = self.recording_env.restart();
        let agent = match self.choose_agent(Feature::Lineage) {
            Ok(agent) => agent,
            Err(why) => {
                self.recording_env.phase = Phase::Asking { lineage, recipe: Box::new(recipe) };
                return self.recording_failed(why);
            }
        };
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        self.recording_env.phase = Phase::Asking { lineage, recipe: Box::new(recipe) };
        self.recording_note(lineage, format!("Recording: gathering the code for {}", agent.id));
        let (tx, cancel, budget, explores) = (self.tx.clone(), self.recording_env.cancel.clone(), ask::budget(&agent), ask::explores(&agent));
        let text = self.recording_question(lineage, recipe).unwrap_or_default();
        let started = std::thread::Builder::new().name("recording-pack".into()).spawn(move || {
            let send = |event| { let _ = tx.send_blocking(Completion::Recording { request, event }); };
            let around = |file: &str, line: u32| workspace.enclosing(file, line).unwrap_or(Lines { start: line.saturating_sub(AROUND).max(1), end: line + AROUND });
            let target = Wanted { file: asked.file.clone(), lines: around(&asked.file, asked.start), why: "the asked code".into(), focus: Some(asked.start) };
            let related = places.into_iter().map(|(file, line)| Wanted { lines: around(&file, line), file, why: "a step to observe".into(), focus: Some(line) }).collect();
            let ask = PackAsk { text, target: Some(target), related };
            send(match workspace.pack(&ask, budget, explores, &cancel) {
                Ok(pack) => RecordingEvent::Packed { summary: crate::agent::context::sends(&pack, explores), pack: pack.parts },
                Err(why) => RecordingEvent::Failed(why),
            });
        });
        if started.is_err() { return self.recording_failed("Lenz could not start a worker thread".into()); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// The question the Agent is asked: the recipe and the Lineage's steps, with their examples.
    fn recording_question(&self, lineage: u64, recipe: Recipe) -> Option<String> {
        let view = self.state.trace(lineage)?;
        let graph = view.graph.as_ref()?;
        let examples = view.examples();
        let steps: Vec<RecordingStep> = graph.steps.iter().filter_map(|&i| {
            let node = graph.nodes.get(i)?;
            let name = node.anchor.anchor.symbol.clone().unwrap_or_else(|| node.label.clone());
            Some(RecordingStep { file: node.anchor.anchor.file.clone(), line: node.anchor.anchor.start, name, example: examples.get(i).cloned().flatten() })
        }).collect();
        Some(ask::recording_question(recipe.language, &recipe.command_text(), &recipe.instructions_text(), &steps))
    }

    /// Sets the plan's program and variables from its recipe's runtime, so the plan shows the program that runs: the
    /// provider's Ruby, or the project's Python interpreter for `asked`'s project.
    fn recording_runtime(&self, plan: &mut Plan, asked: &Path) {
        let settings = self.state.semantics.settings();
        let mut env = match plan.recipe.runtime {
            rec::Runtime::Plain | rec::Runtime::Python => Vec::new(),
            rec::Runtime::Ruby => crate::semantics::provider::ruby_provider_env(settings),
            rec::Runtime::Node => crate::semantics::provider::PROVIDERS.iter().find(|p| p.id == "typescript-language-server")
                .map(|p| settings.launch(p).env).unwrap_or_default(),
            rec::Runtime::Java => crate::semantics::provider::PROVIDERS.iter().find(|p| p.id == "jdtls")
                .map(|p| settings.launch(p).env).unwrap_or_default(),
            rec::Runtime::Rust => crate::semantics::provider::PROVIDERS.iter().find(|p| p.id == "rust-analyzer")
                .map(|p| settings.launch(p).env).unwrap_or_default(),
        };
        if plan.recipe.runtime == rec::Runtime::Java && let Some(program) = plan.command.first_mut() && program == "java" {
            // The JDK JAVA_HOME names, as Maven and Gradle find it.
            let home = env.iter().rev().find(|(k, _)| k == "JAVA_HOME").map(|(_, v)| PathBuf::from(v)).or_else(|| std::env::var_os("JAVA_HOME").map(PathBuf::from));
            let java = home.map(|h| h.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" })).filter(|j| j.is_file());
            if let Some(java) = java { *program = java.to_string_lossy().into_owned(); }
        }
        if let Some(program) = plan.command.first_mut() {
            if plan.recipe.runtime == rec::Runtime::Python && program == "python" {
                let project = self.state.project.as_ref().map(|p| p.root().to_path_buf());
                match python_interpreter(asked, project.as_deref(), settings) {
                    Some((python, prefix)) => {
                        *program = python.to_string_lossy().into_owned();
                        if let Some(prefix) = prefix {
                            // As an activated environment: its tools first on PATH.
                            let bin = prefix.join(if cfg!(windows) { "Scripts" } else { "bin" });
                            let mut path = vec![bin];
                            path.extend(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
                            if let Ok(joined) = std::env::join_paths(path) { env.push(("PATH".into(), joined.to_string_lossy().into_owned())); }
                            env.push(("VIRTUAL_ENV".into(), prefix.to_string_lossy().into_owned()));
                        }
                    }
                    None => {
                        let found = ["python3", "python"].iter().find_map(|n| crate::semantics::provider::find_executable(Path::new(n), None));
                        *program = found.map_or_else(|| "python3".to_owned(), |p| p.to_string_lossy().into_owned());
                    }
                }
            } else if Path::new(program.as_str()).components().count() == 1
                && let Some(found) = crate::semantics::provider::path_in(&env).and_then(|p| crate::semantics::provider::find_executable(Path::new(program.as_str()), Some(p))) {
                // A bare name on the runtime's PATH, as the Tests tab finds it.
                *program = found.to_string_lossy().into_owned();
            }
        }
        env.extend(plan.recipe.env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        plan.env = env;
    }

    /// The Lineage's steps, as the recipe's probe helper watches them.
    fn recording_watches(&self, lineage: u64) -> Vec<rec::Watch> {
        let Some(graph) = self.state.trace(lineage).and_then(|v| v.graph.as_ref()) else { return Vec::new() };
        let mut watches: Vec<rec::Watch> = Vec::new();
        for node in graph.steps.iter().filter_map(|&i| graph.nodes.get(i)) {
            let a = &node.anchor.anchor;
            let watch = rec::Watch { file: a.file.clone(), line: a.start, name: a.symbol.clone().unwrap_or_else(|| node.label.clone()) };
            if !watches.contains(&watch) { watches.push(watch); }
        }
        watches
    }

    fn recording_cancel(&mut self) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match std::mem::replace(&mut self.recording_env.phase, Phase::Idle) {
            Phase::Idle => Effect::default(),
            Phase::Asking { lineage, .. } => {
                if self.recording_env.confirming { self.drop_consent(); }
                self.recording_env.restart();
                self.recording_note(lineage, "Recording cancelled: nothing ran".into());
                repaint
            }
            Phase::Confirming { lineage, .. } => {
                self.recording_env.restart();
                self.recording_note(lineage, "Recording cancelled: nothing ran".into());
                repaint
            }
            Phase::Preparing { lineage, plan, .. } => {
                // The worker's files are cleaned once it reports.
                self.recording_env.phase = Phase::Preparing { lineage, plan, cancelled: true };
                self.recording_note(lineage, "Recording cancelled".into());
                repaint
            }
            Phase::Running(mut run) => {
                run.cancelled = true;
                let (lineage, terminal) = (run.lineage, run.terminal);
                self.recording_env.phase = Phase::Running(run);
                self.recording_note(lineage, "Recording: stopping the run".into());
                self.terminal_command(crate::terminal::Command::Activate(terminal));
                let mut effect = self.terminal_command(crate::terminal::Command::Stop);
                effect.repaint = true;
                effect
            }
        }
    }

    /// A first-send confirmation the user answered Cancel: nothing was sent.
    fn recording_unsent(&mut self) {
        if let Phase::Asking { lineage, .. } = self.recording_env.phase {
            self.recording_env.phase = Phase::Idle;
            self.recording_env.restart();
            self.recording_note(lineage, "Recording: nothing was sent".into());
        }
    }

    /// That Lineage closed: a Recording for it that has not started running ends; a running one is stopped and records
    /// nothing.
    pub(super) fn recording_lineage_closed(&mut self, request: u64) {
        if self.recording_env.lineage() != Some(request) { return; }
        match &self.recording_env.phase {
            Phase::Idle => {}
            Phase::Running(_) | Phase::Preparing { .. } => { self.recording_cancel(); }
            Phase::Asking { .. } | Phase::Confirming { .. } => {
                if self.recording_env.confirming { self.drop_consent(); }
                self.recording_env.phase = Phase::Idle;
                self.recording_env.restart();
            }
        }
    }

    /// A worker's report; one for an older request is dropped.
    pub(super) fn recording_done(&mut self, request: u64, event: RecordingEvent) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        if let RecordingEvent::Cleaned(problems) = event {
            self.recording_env.cleaning = self.recording_env.cleaning.saturating_sub(1);
            for problem in problems { self.state.messages.push(format!("Recording: {problem}")); }
            return repaint;
        }
        if let RecordingEvent::Prepared(prepared) = event {
            return self.recording_prepared(request, prepared);
        }
        if request != self.recording_env.next { return Effect::default(); }
        let Phase::Asking { lineage, ref recipe } = self.recording_env.phase else { return Effect::default() };
        let recipe = **recipe;
        match event {
            RecordingEvent::Progress(line) => { self.recording_note(lineage, format!("Recording: {line}")); repaint }
            RecordingEvent::Failed(why) => self.recording_failed(why),
            RecordingEvent::Packed { pack, summary } => {
                self.recording_env.confirming = true;
                match self.ask_agent(Feature::Lineage, &summary, |s| s.recording_unsent(), move |s, agent| s.recording_ask(request, agent, pack)) {
                    Ok(effect) => Effect { repaint: true, ..effect },
                    Err(why) => self.recording_failed(why),
                }
            }
            RecordingEvent::Finished { outcome, agent, limit } => {
                let report = outcome.report(limit);
                match outcome.ending {
                    Ending::Submitted(Submitted::Recording(recording)) => {
                        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.recording_failed("the project closed".into()) };
                        let private = match self.recording_env.private_dir() {
                            Ok(dir) => dir,
                            Err(why) => return self.recording_failed(format!("Lenz could not make its private folder ({why})")),
                        };
                        let label = self.state.trace(lineage).map(|v| v.label.clone()).unwrap_or_default();
                        match Plan::new(request, recipe, &agent, &label, recording, &root, &private) {
                            Ok(mut plan) => {
                                if recipe.helper.is_some() { plan.steps = self.recording_watches(lineage); }
                                if !recipe.build.is_empty() { plan.last_build = self.recording_env.builds.get(&root).copied(); }
                                let asked = self.state.trace(lineage).map(|v| root.join(&v.question.at.file)).unwrap_or_else(|| root.clone());
                                self.recording_runtime(&mut plan, &asked);
                                self.state.messages.push(format!("Recording: {report}"));
                                self.recording_note(lineage, "Recording: waiting for Run or Cancel".into());
                                self.recording_env.phase = Phase::Confirming { lineage, plan: Box::new(plan) };
                                repaint
                            }
                            Err(why) => self.recording_failed(why),
                        }
                    }
                    Ending::Cancelled => { self.recording_env.phase = Phase::Idle; repaint }
                    Ending::Submitted(Submitted::Lineage(_) | Submitted::Sketch(_) | Submitted::Answer(_)) => self.recording_failed("the Agent did not answer with a driver".into()),
                    Ending::Limit | Ending::NoResult(_) | Ending::Failed(_) => self.recording_failed(report),
                }
            }
            RecordingEvent::Prepared(_) | RecordingEvent::Cleaned(_) => Effect::default(),
        }
    }

    /// Runs the Agent once the question may be sent.
    fn recording_ask(&mut self, request: u64, agent: Agent, pack: Vec<Part>) -> Effect {
        let Phase::Asking { lineage, ref recipe } = self.recording_env.phase else { return Effect::default() };
        let recipe = **recipe;
        if request != self.recording_env.next { return Effect::default(); }
        self.recording_env.confirming = false;
        self.recording_note(lineage, format!("Recording: asking {} for a driver", agent.id));
        let Some(text) = self.recording_question(lineage, recipe) else { return self.recording_failed("the Lineage closed".into()) };
        let conversation = self.state.trace(lineage).map(|v| v.conversation).unwrap_or_default();
        let Some(workspace) = self.agent_workspace() else { return Effect::default() };
        let host = self.agents_host();
        let (tx, cancel, runner) = (self.tx.clone(), self.recording_env.cancel.clone(), self.recording_env.runner.clone());
        let relay = std::env::current_exe().unwrap_or_default();
        let progress_tx = tx.clone();
        let started = std::thread::Builder::new().name("recording-run".into()).spawn(move || {
            let send = |event| { let _ = tx.send_blocking(Completion::Recording { request, event }); };
            let key = match host.map(|h| h.read_key(&agent)).transpose() {
                Ok(key) => key.flatten(),
                Err(why) => return send(RecordingEvent::Failed(why)),
            };
            let mut toolbox = Toolbox::new(Task::Recording(recipe.rules()), &workspace, &workspace, &workspace);
            let asked = lenz_agent::run::Ask { system: ask::RECORDING_SYSTEM, question: &text, limits: ask::limits(&agent) };
            let place = Place { root: workspace.root(), relay: &relay };
            let given = Given { pack, conversation, ..Given::default() };
            let mut progress = |p: Progress| {
                let Some(line) = p.step() else { return };
                let _ = progress_tx.send_blocking(Completion::Recording { request, event: RecordingEvent::Progress(line) });
            };
            let outcome = runner.run(&agent, key, &mut toolbox, asked, &given, place, &cancel, &mut progress);
            send(RecordingEvent::Finished { outcome: Box::new(outcome), agent: agent.id.clone(), limit: agent.max_question_tokens });
        });
        if started.is_err() { return self.recording_failed("Lenz could not start a worker thread".into()); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// The confirmation or the question about an added file, while one waits: its title and text.
    pub fn recording_prompt(&self) -> Option<(&'static str, String)> {
        if let Phase::Confirming { plan, .. } = &self.recording_env.phase { return Some((PLAN_TITLE, plan.text())); }
        let review = self.recording_env.review.as_ref()?;
        let file = review.files.first()?;
        let left = review.files.len().saturating_sub(1);
        let more = match left { 0 => String::new(), 1 => " (1 more after it)".into(), n => format!(" ({n} more after it)") };
        let place = if file.written { "It is in the project now" } else { "It was in the throwaway copy; Keep writes it into the project" };
        Some((REVIEW_TITLE, format!("The Recording added {}{more}. {place}.\n\nKeep it, or Remove it so the project is as it was. Lenz does not commit it: a kept file shows in Git's local changes.\n\n{}", file.path, file.content)))
    }

    /// The open Recording question's buttons, in order: Run and Cancel, or Keep and Remove. Empty while none waits.
    pub fn recording_choices(&self) -> Vec<(&'static str, RecordingChoice)> {
        match self.recording_prompt() {
            Some((PLAN_TITLE, _)) => vec![("Run", RecordingChoice::Run), ("Cancel", RecordingChoice::Cancel)],
            Some(_) => vec![("Keep", RecordingChoice::Keep), ("Remove", RecordingChoice::Remove)],
            None => Vec::new(),
        }
    }

    /// What `key` answers in the open Recording question, the same in both adapters. The plan: R runs, Escape or C
    /// cancels (Enter does nothing: running code takes R). A file: K keeps, R or Escape removes.
    pub fn recording_key(&self, key: &lenz_content::field_edit::Key) -> Option<RecordingChoice> {
        let (title, _) = self.recording_prompt()?;
        let plain = !(key.control || key.command || key.alt);
        match (title, key.name) {
            (PLAN_TITLE, "escape") => Some(RecordingChoice::Cancel),
            (PLAN_TITLE, "r") if plain => Some(RecordingChoice::Run),
            (PLAN_TITLE, "c") if plain => Some(RecordingChoice::Cancel),
            (_, "escape") => Some(RecordingChoice::Remove),
            (_, "k") if plain => Some(RecordingChoice::Keep),
            (_, "r") if plain => Some(RecordingChoice::Remove),
            _ => None,
        }
    }

    /// The answer to the open Recording question; one that does not fit it does nothing.
    pub(super) fn recording_choice(&mut self, choice: RecordingChoice) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match choice {
            RecordingChoice::Run | RecordingChoice::Cancel => {
                let Phase::Confirming { lineage, plan } = std::mem::replace(&mut self.recording_env.phase, Phase::Idle) else { return Effect::default() };
                if choice == RecordingChoice::Cancel {
                    self.recording_env.restart();
                    self.recording_note(lineage, "Recording cancelled: nothing ran".into());
                    return repaint;
                }
                self.recording_note(lineage, "Recording: preparing the run".into());
                let (tx, request) = (self.tx.clone(), plan.request);
                let worker = (*plan).clone();
                self.recording_env.phase = Phase::Preparing { lineage, plan, cancelled: false };
                let private = self.recording_env.private_dir();
                let started = std::thread::Builder::new().name("recording-prepare".into()).spawn(move || {
                    let prepared = private.map_err(|e| format!("Lenz could not make its private folder ({e})")).and_then(|dir| prepare(&worker, &dir));
                    let _ = tx.send_blocking(Completion::Recording { request, event: RecordingEvent::Prepared(prepared) });
                });
                if started.is_err() { return self.recording_failed("Lenz could not start a worker thread".into()); }
                repaint
            }
            RecordingChoice::Keep | RecordingChoice::Remove => {
                let Some(review) = self.recording_env.review.as_mut() else { return Effect::default() };
                if review.files.is_empty() { return Effect::default(); }
                let file = review.files.remove(0);
                let problem = match (choice, file.written) {
                    (RecordingChoice::Keep, true) => { review.kept.push(file.path.clone()); None }
                    (RecordingChoice::Keep, false) => match write_new(&review.root, &file.path, &file.content, &mut review.folders) {
                        Ok(()) => { review.kept.push(file.path.clone()); None }
                        Err(why) => Some(format!("{} was not kept: {why}", file.path)),
                    },
                    (_, true) => remove_written(&review.root, &file.path, &file.content).err(),
                    (_, false) => None,
                };
                if let Some(problem) = problem { self.state.messages.push(format!("Recording: {problem}")); }
                if review.files.is_empty() && let Some(review) = self.recording_env.review.take() {
                    remove_empty(&review.folders);
                    if !review.kept.is_empty() {
                        self.state.messages.push(format!("Recording: kept {} (not committed; see Git's local changes)", review.kept.join(", ")));
                    }
                }
                repaint
            }
        }
    }

    /// The worktree is made and the files written: start the run, unless it was cancelled meanwhile.
    fn recording_prepared(&mut self, request: u64, prepared: Result<Prepared, String>) -> Effect {
        let current = matches!(&self.recording_env.phase, Phase::Preparing { plan, .. } if plan.request == request);
        if !current {
            // Cancelled and replaced, or the Lineage closed: undo what the worker wrote.
            if let Ok(prepared) = prepared { self.recording_clean(request, prepared, None, Vec::new()); }
            return Effect::default();
        }
        let Phase::Preparing { lineage, plan, cancelled } = std::mem::replace(&mut self.recording_env.phase, Phase::Idle) else { return Effect::default() };
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(why) => {
                self.recording_env.phase = Phase::Preparing { lineage, plan, cancelled };
                return self.recording_failed(why);
            }
        };
        if cancelled {
            self.recording_clean(request, prepared, Some(&plan), Vec::new());
            return Effect { repaint: true, ..Effect::default() };
        }
        let probe = match self.recording_env.private_dir() {
            Ok(dir) => dir.join(format!("probe-{request}.jsonl")),
            Err(why) => {
                self.recording_clean(request, prepared, Some(&plan), Vec::new());
                self.recording_env.phase = Phase::Preparing { lineage, plan, cancelled };
                return self.recording_failed(format!("Lenz could not make its private folder ({why})"));
            }
        };
        let _ = std::fs::remove_file(&probe);
        let Some((program, args)) = plan.command.split_first() else {
            self.recording_clean(request, prepared, Some(&plan), Vec::new());
            self.recording_env.phase = Phase::Preparing { lineage, plan, cancelled };
            return self.recording_failed("the recipe has no command".into());
        };
        let label = format!("Recording: {}", plan.label);
        let program = run_program(program, &prepared.cwd);
        let mut env: Vec<(OsString, OsString)> = plan.env.iter().filter(|(k, _)| k != "PATH").map(|(k, v)| (k.into(), v.into())).collect();
        let path = plan.env.iter().rev().find(|(k, _)| k == "PATH").map(|(_, v)| OsString::from(v)).or_else(|| std::env::var_os("PATH"));
        // The stand-ins come first on PATH, so the run's commands and its children's reach them.
        let stand_ins = prepared.stand_ins.clone().into_iter().chain(path.iter().flat_map(std::env::split_paths));
        if let Ok(joined) = std::env::join_paths(stand_ins) { env.push(("PATH".into(), joined)); }
        env.push((PROBE_ENV.into(), probe.clone().into_os_string()));
        if let Some(dir) = probe.parent() && let Some(helper) = plan.recipe.helper {
            env.push((rec::HELPER_ENV.into(), dir.join(helper.file).into_os_string()));
            env.push((rec::STEPS_ENV.into(), dir.join(steps_file(request)).into_os_string()));
            env.push((rec::WORK_ENV.into(), dir.join(work_dir(request)).into_os_string()));
        }
        env.push((rec::PROJECT_ENV.into(), plan.root.clone().into_os_string()));
        let program = crate::terminal::Program { program, args: args.iter().map(Into::into).collect(), env, cwd: prepared.cwd.clone(), label };
        let editing = !self.state.terminal.focused();
        let (terminal, mut effect) = match self.run_in_terminal(program, REUSE) {
            Ok(started) => started,
            Err(why) => {
                self.recording_clean(request, prepared, Some(&plan), Vec::new());
                self.recording_env.phase = Phase::Preparing { lineage, plan, cancelled };
                return self.recording_failed(why);
            }
        };
        if editing { self.terminal_command(crate::terminal::Command::Focus(false)); }
        let generation = self.state.terminal.tabs.iter().find(|t| t.id == terminal).map_or(0, |t| t.generation());
        let mut roots = vec![plan.root.clone(), prepared.cwd.clone()];
        roots.extend(std::fs::canonicalize(&plan.root).ok());
        roots.extend(std::fs::canonicalize(&prepared.cwd).ok());
        let reader = Reader::new(probe, roots, rec::secrets_of(std::env::vars()));
        self.recording_note(lineage, format!("Recording: running {}", plan.command_line()));
        self.recording_env.phase = Phase::Running(Box::new(Run { lineage, plan: *plan, terminal, generation, reader, prepared, cancelled: false }));
        effect.repaint = true;
        effect
    }

    /// The Recording's terminal tab while its run goes on, and that tab's generation (`None`: the tab is gone).
    pub(super) fn recording_tab(&self) -> Option<(crate::terminal::Id, Option<u64>)> {
        let Phase::Running(run) = &self.recording_env.phase else { return None };
        Some((run.terminal, self.state.terminal.tabs.iter().find(|t| t.id == run.terminal).map(|t| t.generation())))
    }

    /// The Recording's terminal woke: read the probes, and finish once the program has ended.
    pub(super) fn recording_wake(&mut self, terminal: crate::terminal::Id) -> Effect {
        let Phase::Running(run) = &mut self.recording_env.phase else { return Effect::default() };
        if run.terminal != terminal { return Effect::default(); }
        let tab = self.state.terminal.tabs.iter().find(|t| t.id == terminal);
        let exit = match tab {
            Some(t) if t.generation() == run.generation => t.exit(),
            _ => Some(crate::terminal::Exit { code: None, signal: None }),
        };
        let failed_start = tab.is_some_and(|t| t.generation() == run.generation && !t.running() && t.error().is_some());
        let read = run.reader.poll();
        if exit.is_none() && !failed_start {
            if read > 0 {
                let (lineage, count) = (run.lineage, run.reader.records.len());
                self.recording_note(lineage, format!("Recording: {count} value{} so far", if count == 1 { "" } else { "s" }));
                return Effect { repaint: true, ..Effect::default() };
            }
            return Effect::default();
        }
        let Phase::Running(run) = std::mem::replace(&mut self.recording_env.phase, Phase::Idle) else { return Effect::default() };
        let Run { lineage, plan, reader, prepared, cancelled, .. } = *run;
        let ended = exit.map_or_else(|| "did not start".to_owned(), |e| e.to_string());
        let mut problems = Vec::new();
        if reader.dropped > 0 { problems.push(format!("{} probe line{} could not be read or went over the limits", reader.dropped, if reader.dropped == 1 { " was" } else { "s were" })); }
        let message = if cancelled {
            self.recording_note(lineage, "Recording cancelled: nothing recorded".into());
            "Recording cancelled: nothing recorded".to_owned()
        } else if let Some(view) = self.state.trace_mut(lineage) && let Some(graph) = &view.graph {
            let examples = view.examples();
            let recorded = rec::observe(graph, &reader.records, &examples);
            let summary = recorded.summary.clone();
            view.record(recorded);
            view.recording_note = None;
            view.note(format!("Recording: {summary} ({ended})"));
            format!("Recording: {summary} ({ended})")
        } else {
            "Recording: the Lineage closed; nothing recorded".to_owned()
        };
        self.state.messages.push(message);
        if !plan.recipe.build.is_empty() && let Ok(dir) = self.recording_env.private_dir() {
            let written = std::fs::read_to_string(dir.join(work_dir(plan.request)).join(rec::BUILD_SECONDS)).ok();
            if let Some(took) = written.and_then(|t| t.trim().parse::<f64>().ok()).and_then(|s| std::time::Duration::try_from_secs_f64(s).ok()) {
                self.recording_env.builds.insert(plan.root.clone(), took);
                self.state.messages.push(format!("Recording: the build took {:.1}s", took.as_secs_f64()));
            }
        }
        let added = if cancelled { Vec::new() } else { plan.created.clone() };
        self.recording_clean(plan.request, prepared, Some(&plan), added);
        for problem in problems { self.state.messages.push(format!("Recording: {problem}")); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Removes the worktree, the scratch driver and the probes' file on a worker; files the run added to the project
    /// are kept for the review (`added`), the rest removed now.
    fn recording_clean(&mut self, request: u64, prepared: Prepared, plan: Option<&Plan>, added: Vec<lenz_agent::result::recording::File>) {
        let Prepared { worktree, written, folders, stand_ins, .. } = prepared;
        let root = plan.map(|p| p.root.clone());
        let in_project = worktree.is_none();
        // Files written into the project itself and not offered for the review are removed at once.
        let mut problems = Vec::new();
        if let Some(root) = &root {
            for path in &written {
                if added.iter().any(|f| &f.path == path) { continue; }
                let content = plan.and_then(|p| p.created.iter().find(|f| &f.path == path)).map(|f| f.content.clone()).unwrap_or_default();
                if let Err(why) = remove_written(root, path, &content) { problems.push(why); }
            }
        }
        if !added.is_empty() && let Some(root) = root.clone() {
            let files = added.into_iter().map(|f| Added { written: in_project && written.contains(&f.path), path: f.path, content: f.content }).collect();
            self.recording_env.review = Some(Review { root, files, folders: folders.clone(), kept: Vec::new() });
        } else {
            remove_empty(&folders);
        }
        let mut scratch: Vec<PathBuf> = Vec::new();
        let mut work = None;
        if let Some(plan) = plan.filter(|p| p.scratch()) { scratch.push(plan.driver.clone()); }
        if let Ok(dir) = self.recording_env.private_dir() {
            scratch.push(dir.join(format!("probe-{request}.jsonl")));
            scratch.push(dir.join(steps_file(request)));
            work = Some(dir.join(work_dir(request)));
        }
        self.recording_env.cleaning += 1;
        let tx = self.tx.clone();
        let started = std::thread::Builder::new().name("recording-clean".into()).spawn(move || {
            let mut problems = problems;
            for file in scratch { let _ = std::fs::remove_file(file); }
            if let Some(dir) = stand_ins { let _ = std::fs::remove_dir_all(dir); }
            // The helper's builds, when it made one.
            if let Some(dir) = work && let Err(why) = std::fs::remove_dir_all(&dir) && why.kind() != std::io::ErrorKind::NotFound {
                problems.push(format!("Lenz could not remove its build folder {} ({why})", dir.display()));
            }
            if let Some(mut worktree) = worktree && let Err(why) = worktree.remove() { problems.push(why); }
            let _ = tx.send_blocking(Completion::Recording { request, event: RecordingEvent::Cleaned(problems) });
        });
        if started.is_err() { self.recording_env.cleaning -= 1; }
    }
}

/// Makes the worktree when the plan changes project files and writes the plan's files; on failure removes what it
/// wrote.
fn prepare(plan: &Plan, private: &Path) -> Result<Prepared, String> {
    let mut prepared = Prepared { cwd: plan.root.clone(), worktree: None, written: Vec::new(), folders: Vec::new(), stand_ins: None };
    if plan.worktree() {
        let path = private.join(format!("worktree-{}", plan.request));
        let shown = path.to_string_lossy().into_owned();
        // The working tree as it is: `git stash create` commits the uncommitted changes to tracked files without
        // touching the stash, the index or any file; untracked files are copied below.
        let base = lenz_content::git::run(&plan.root, &["stash", "create"]).ok().map(|b| String::from_utf8_lossy(&b).trim().to_owned()).filter(|s| !s.is_empty());
        lenz_content::git::run(&plan.root, &["worktree", "add", "--detach", &shown, base.as_deref().unwrap_or("HEAD")])
            .map_err(|e| format!("Lenz could not make a throwaway copy of the project with Git ({})", e.trim()))?;
        let worktree = Worktree { root: plan.root.clone(), path: path.clone(), removed: false };
        // The project may be a folder inside the repository.
        let prefix = lenz_content::git::run(&plan.root, &["rev-parse", "--show-prefix"]).ok().map(|b| String::from_utf8_lossy(&b).trim().to_owned()).unwrap_or_default();
        prepared.cwd = if prefix.is_empty() { path } else { path.join(prefix) };
        prepared.worktree = Some(worktree);
        if let Err(why) = copy_untracked(&plan.root, &prepared.cwd) {
            undo(&plan.root, &prepared, plan);
            return Err(format!("Lenz could not copy the project's new files into the throwaway copy ({why})"));
        }
        for file in &plan.edited {
            let target = lenz_agent::tools::project_path(&prepared.cwd, &file.path)?;
            std::fs::write(&target, &file.content).map_err(|e| format!("Lenz could not change {} in the throwaway copy ({e})", file.path))?;
        }
    }
    let in_project = prepared.worktree.is_none();
    for file in &plan.created {
        if let Err(why) = write_new(&prepared.cwd, &file.path, &file.content, &mut prepared.folders) {
            undo(&plan.root, &prepared, plan);
            return Err(format!("Lenz could not add {} ({why})", file.path));
        }
        if in_project { prepared.written.push(file.path.clone()); }
    }
    if plan.scratch() && let Err(why) = std::fs::write(&plan.driver, &plan.driver_text) {
        undo(&plan.root, &prepared, plan);
        return Err(format!("Lenz could not write the driver ({why})"));
    }
    if !plan.stand_ins.is_empty() && let Err(why) = write_stand_ins(plan, private, &mut prepared) {
        undo(&plan.root, &prepared, plan);
        return Err(format!("Lenz could not write the stand-ins ({why})"));
    }
    if let Some(helper) = plan.recipe.helper {
        // The steps by absolute path in the folder the run happens in: the worktree's copies when there is one.
        let written = std::fs::write(private.join(helper.file), helper.source)
            .and_then(|()| std::fs::write(private.join(steps_file(plan.request)), rec::steps_text(helper.steps, &plan.steps, &prepared.cwd)));
        if let Err(why) = written {
            undo(&plan.root, &prepared, plan);
            return Err(format!("Lenz could not write its probe helper ({why})"));
        }
    }
    Ok(prepared)
}

/// The most bytes of untracked files a worktree gets copied; past it the copy is refused, as a sign of build output
/// the project does not ignore.
const UNTRACKED_BYTES: u64 = 64 * 1024 * 1024;

/// Copies the project's untracked, not ignored files (new source files) into the worktree at `to`.
fn copy_untracked(root: &Path, to: &Path) -> Result<(), String> {
    let listed = lenz_content::git::run(root, &["ls-files", "-z", "--others", "--exclude-standard"]).map_err(|e| e.trim().to_owned())?;
    let mut bytes = 0;
    for name in listed.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let name = String::from_utf8_lossy(name);
        let (from, target) = (root.join(name.as_ref()), lenz_agent::tools::project_path(to, &name)?);
        let Ok(meta) = std::fs::symlink_metadata(&from) else { continue };
        if !meta.is_file() { continue; }
        bytes += meta.len();
        if bytes > UNTRACKED_BYTES { return Err(format!("untracked files over {} MiB", UNTRACKED_BYTES / 1024 / 1024)); }
        if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        std::fs::copy(&from, &target).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// The steps file of run `request`, in the private folder.
fn steps_file(request: u64) -> String { format!("steps-{request}.json") }

/// The folder a helper builds run `request`'s project in ([`rec::WORK_ENV`]), in the private folder.
fn work_dir(request: u64) -> String { format!("work-{request}") }

/// The program to start for `name`: one named with a relative folder (`bin/rails`) is in `cwd`, the folder the run
/// happens in; others as they are (a bare name was looked up when the plan was made, else the terminal finds it).
fn run_program(name: &str, cwd: &Path) -> OsString {
    let path = Path::new(name);
    if path.components().count() > 1 && path.is_relative() { cwd.join(path).into_os_string() } else { name.into() }
}

/// The interpreter of the Python project holding `file`, and its environment's folder: the environment Pyright's
/// settings configure, else the project's `.venv` or `venv`. `None`: neither, so the run uses `python3` on `PATH`.
/// Recording runs only in a trusted folder, where the project's own interpreter may run.
fn python_interpreter(file: &Path, project: Option<&Path>, settings: &crate::semantics::provider::Settings) -> Option<(PathBuf, Option<PathBuf>)> {
    use crate::semantics::provider as p;
    let root = project.filter(|r| file.starts_with(r)).map(Path::to_path_buf).or_else(|| file.parent().map(Path::to_path_buf))?;
    let workspace = p::python_root(file, project, p::lookup_bound(file, project, settings).as_deref()).unwrap_or_else(|| root.clone());
    if let Some(pyright) = p::PROVIDERS.iter().find(|x| x.id == "pyright")
        && let Ok(Some(c)) = crate::semantics::python::configured(&workspace, &settings.initialization(pyright, Some(&workspace)), &root)
        && let Some(python) = c.interpreter.filter(|i| i.is_file()) {
        return Some((python, c.prefix));
    }
    let bin = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
    [&workspace, &root].into_iter().flat_map(|d| [d.join(".venv"), d.join("venv")])
        .find(|prefix| prefix.join("pyvenv.cfg").is_file() && prefix.join(bin).is_file())
        .map(|prefix| (prefix.join(bin), Some(prefix)))
}

/// Writes a stand-in program for each of the plan's stand-ins in a folder of the private folder ([`rec::stand_in_script`]).
/// Not on Windows, where the plan's stand-ins are the driver's own.
fn write_stand_ins(plan: &Plan, private: &Path, prepared: &mut Prepared) -> std::io::Result<()> {
    if cfg!(windows) { return Ok(()); }
    let dir = private.join(format!("stand-ins-{}", plan.request));
    std::fs::create_dir_all(&dir)?;
    prepared.stand_ins = Some(dir.clone());
    for name in &plan.stand_ins {
        let file = dir.join(name);
        std::fs::write(&file, rec::stand_in_script(name))?;
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?; }
    }
    Ok(())
}

/// Removes the files `prepared` wrote into the project.
fn undo(root: &Path, prepared: &Prepared, plan: &Plan) {
    for path in &prepared.written {
        let content = plan.created.iter().find(|f| &f.path == path).map(|f| f.content.as_str()).unwrap_or_default();
        let _ = remove_written(root, path, content);
    }
    remove_empty(&prepared.folders);
    if let Some(dir) = &prepared.stand_ins { let _ = std::fs::remove_dir_all(dir); }
}

/// Writes a new file at `path` under `root`, refusing one that exists; records the folders it makes.
fn write_new(root: &Path, path: &str, content: &str, folders: &mut Vec<PathBuf>) -> Result<(), String> {
    use std::io::Write;
    let target = lenz_agent::tools::project_path(root, path)?;
    if let Some(parent) = target.parent() {
        let mut missing: Vec<PathBuf> = parent.ancestors().take_while(|p| !p.exists()).map(Path::to_path_buf).collect();
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        missing.reverse();
        folders.extend(missing);
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{path} already exists"),
        _ => e.to_string(),
    })?;
    file.write_all(content.as_bytes()).map_err(|e| e.to_string())
}

/// Removes a file Lenz wrote into the project, unless it changed since.
fn remove_written(root: &Path, path: &str, content: &str) -> Result<(), String> {
    let target = root.join(path);
    match std::fs::read(&target) {
        Ok(bytes) if bytes == content.as_bytes() => std::fs::remove_file(&target).map_err(|e| format!("Lenz could not remove {path} ({e})")),
        Ok(_) => Err(format!("{path} changed since the Recording wrote it; Lenz left it in place")),
        Err(_) => Ok(()),
    }
}

/// Removes the folders Lenz made that are empty again, deepest first.
fn remove_empty(folders: &[PathBuf]) {
    for folder in folders.iter().rev() { let _ = std::fs::remove_dir(folder); }
}

/// The scripted Recording the core's, the GUI's and the TUI's tests replay on the Lineage demo: a recipe for its Ruby
/// files whose driver is a POSIX shell script (no Ruby needed) and the Agent's answers.
#[cfg(any(test, feature = "test-support"))]
pub mod recording_demo {
    use crate::agent::recording::{Driver, Recipe, Runtime};

    /// The demo's recipe: a scratch shell driver run with `sh`.
    pub const RECIPE: Recipe = Recipe { language: "Ruby", extensions: &["rb"], driver: Driver::Scratch { extension: "sh" }, command: &["sh", "{driver}"],
        variants: &[], env: &[], runtime: Runtime::Plain, helper: None, instructions: "Write a POSIX shell script.", note: "", create: false, edit: false,
        stand_ins: &[], build: "" };

    /// Probes for the demo's first three steps (count twice, as in a loop); the last step is not reached.
    pub const DRIVER: &str = "p() { printf '%s\\n' \"$1\" >> \"$LENZ_PROBE_FILE\"; }\n\
        p '{\"anchor\": \"orders.rb:3\", \"name\": \"qty\", \"value\": \"5\", \"hit\": 1}'\n\
        p '{\"anchor\": \"cart.rb:2\", \"name\": \"qty\", \"value\": \"5\", \"hit\": 1}'\n\
        p '{\"anchor\": \"cart.rb:3\", \"name\": \"count\", \"value\": 5, \"hit\": 1}'\n\
        p '{\"anchor\": \"cart.rb:3\", \"name\": \"count\", \"value\": 7, \"hit\": 2}'\n";

    /// The Agent's submission: `driver`, with these created and edited files.
    pub fn answer(driver: &str, created: &[(&str, &str)], edited: &[(&str, &str)]) -> String {
        let files = |list: &[(&str, &str)]| list.iter().map(|(path, content)| serde_json::json!({"path": path, "content": content})).collect::<Vec<_>>();
        serde_json::json!({"summary": "Adds 5, then 7, to a cart", "driver": driver, "created": files(created), "edited": files(edited)}).to_string()
    }
}
