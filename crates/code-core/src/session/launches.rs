//! The programs Run and Debug started, side by side: each configuration's in its own tab of the Run window, what Stop and
//! Rerun act on, and what a configuration's program is doing. Their debug sessions are [`super::run_debug`]'s, a run of
//! tests [`super::test_runs`]'.

use super::*;
use crate::run_config::{self, COMPOUND, Configuration, Contents, Origin, Way};
use crate::terminal::{self, Panel};
use run_debug::{DebugHover, Site};

/// The reuse key of a configuration's Run tab starts so; its folder and name follow.
const REUSE: &str = "lenz-run";

/// The key of the Run tab that the configuration of `root` named `name` starts in again.
fn tab_key(root: &Path, name: &str) -> String {
    format!("{REUSE}:{}:{name}", root.display())
}

/// What Stop and Rerun act on: what they are shown with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum On {
    /// A menu or a key: the program of the window that has the keys; else for Stop the run widget's, else the only one
    /// running; else for Rerun the last one started.
    Focus,
    /// The run widget: its configuration.
    Chosen,
    /// The Run window: its front tab.
    Tab,
    /// The Debug window: the session it shows.
    Session,
    /// A row of the run widget's list.
    Named(String),
}

/// What a configuration's program is doing. In this order, so several together do what the greatest does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Running {
    Runs,
    Debugged,
    Paused,
}

impl Running {
    pub fn label(self) -> &'static str {
        match self {
            Self::Runs => "running",
            Self::Debugged => "debugging",
            Self::Paused => "paused",
        }
    }

    /// The colour of its mark, as the Debug window's.
    pub fn color(self, p: &lenz_content::theme::Palette) -> u32 {
        match self {
            Self::Runs | Self::Debugged => p.status[0],
            Self::Paused => p.accent,
        }
    }
}

/// The top bar's run widget: the chosen configuration, what its program does, and its buttons in their order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunWidget {
    pub name: Option<String>,
    pub running: Option<Running>,
    pub buttons: Vec<CommandId>,
}

impl CommandId {
    /// Stop and Rerun acting on `on`; `None` for every other command.
    pub fn on(self, on: On) -> Option<Command> {
        match self {
            Self::StopLaunch => Some(Command::StopLaunch(on)),
            Self::Relaunch => Some(Command::Relaunch(on)),
            _ => None,
        }
    }
}

/// How a program is started again.
#[derive(Clone)]
pub(super) enum Again {
    /// A configuration, debugged or not.
    Configuration(Box<Configuration>, bool),
    /// Tests debugged from the editor.
    Tests(test_runs::Last),
}

/// A program Run or Debug started, or one Lenz attached to.
pub(super) struct Launched {
    pub(super) id: u64,
    /// The configuration it runs: its folder and name.
    pub(super) of: Option<(PathBuf, String)>,
    /// None for a program Lenz attached to.
    pub(super) again: Option<Again>,
    /// The program's terminal tab; none for a program Lenz attached to, nor before a debugger is ready for it.
    pub(super) terminal: Option<terminal::Id>,
    pub(super) generation: u64,
    pub(super) label: String,
    /// A test run's: its own wake handling reports the end.
    pub(super) tests: bool,
    pub(super) over: bool,
    /// Rerun waits for its end.
    pub(super) restart: bool,
}

#[derive(Default)]
pub(super) struct Launches {
    pub(super) next: u64,
    /// The programs Run and Debug started, in that order: those that run, and those that ended while their tab or their
    /// debug session is still there to rerun them from.
    pub(super) programs: Vec<Launched>,
    /// What was started last, for Rerun where no program's window has the keys.
    pub(super) last: Option<Again>,
    /// The Debug window has the keys.
    pub(super) debug_keys: bool,
    pub(super) dir: Option<test_runs::PrivateDir>,
    /// The latest search for what the project offers to run; older ones' answers are dropped.
    pub(super) asked: u64,
    /// Expressions evaluated or watched, newest first: Evaluate's and Add Watch's earlier rows.
    pub(super) history: Vec<String>,
    /// The project's breakpoints file, once read; saves go there.
    pub(super) file: Option<PathBuf>,
    /// What the Evaluate window held when it closed.
    pub(super) window_text: String,
    pub(super) saves: Arc<std::sync::Mutex<u64>>,
    pub(super) save_seq: u64,
    /// The hover waiting for its value.
    pub(super) hover: Option<DebugHover>,
    /// What inline values last asked about (tab, version, caret line, debugger revision), so input that changes
    /// none of them asks nothing.
    pub(super) inline_asked: Option<(TabId, u64, usize, u64)>,
}

impl Launches {
    /// The name of the configuration last run or debugged.
    pub(super) fn last_name(&self) -> Option<String> {
        match &self.last {
            Some(Again::Configuration(c, _)) => Some(c.name.clone()),
            _ => None,
        }
    }

    pub(super) fn program(&self, id: u64) -> Option<&Launched> {
        self.programs.iter().find(|p| p.id == id)
    }
}

impl Launched {
    /// A program that starts now, of no configuration and in no tab.
    pub(super) fn new(id: u64, label: String) -> Self {
        Self { id, of: None, again: None, terminal: None, generation: 0, label, tests: false, over: false, restart: false }
    }

    /// It runs in `tab`, as which of its programs.
    pub(super) fn in_tab(self, tab: Option<(terminal::Id, u64)>) -> Self {
        Self { terminal: tab.map(|t| t.0), generation: tab.map_or(0, |t| t.1), ..self }
    }

    fn name(&self) -> &str {
        self.of.as_ref().map_or(&self.label, |(_, name)| name)
    }
}

/// What Stop or Rerun found to act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Meant {
    Program(u64),
    /// The test run, unless it is debugged: that is a program.
    Tests,
}

/// What Rerun runs again.
pub(super) enum Rerun {
    Meant(Meant),
    Last(Again),
    /// The programs of a compound, those that ended too; debugged or not.
    Compound(Box<Configuration>, bool),
}

/// Which program Stop and Rerun mean.
impl Session {
    /// What the program of the configuration named `name` is doing, while it runs; the most of what a compound's do.
    pub fn running(&self, name: &str) -> Option<Running> {
        self.meant(name).into_iter().map(|m| match m {
            Meant::Tests => Running::Runs,
            Meant::Program(id) => match self.state.debug.iter().find(|d| d.id == id).map(|d| d.debugger.status()) {
                None | Some(debug_core::Status::Ended) => Running::Runs,
                Some(debug_core::Status::Stopped) => Running::Paused,
                Some(_) => Running::Debugged,
            },
        }).max()
    }

    /// Whether configuration `name` has nothing left to start: it runs, as does each program a compound lists.
    pub(super) fn all_run(&self, name: &str) -> bool {
        let Some(c) = self.compound(name) else { return self.running(name).is_some() };
        let mut programs = self.state.runs.configurations.iter().filter(|m| m.origin == Origin::File && m.starts_alone() && c.members().contains(&m.name)).peekable();
        programs.peek().is_some() && programs.all(|m| self.member(&m.name).is_some())
    }

    /// Why Stop or Rerun shown with `on` is off; [`Session::disabled`] for every other command.
    pub fn disabled_on(&self, id: CommandId, on: &On) -> Option<&'static str> {
        match id {
            CommandId::StopLaunch if *on != On::Focus => self.to_stop(on).err(),
            CommandId::Relaunch if *on != On::Focus => self.to_rerun(on).err(),
            _ => self.disabled(id),
        }
    }

    pub fn run_widget(&self) -> RunWidget {
        let name = self.state.run_selected.clone();
        let running = name.as_deref().and_then(|n| self.running(n));
        let buttons = match running {
            Some(_) => vec![CommandId::Relaunch, CommandId::DebugSelectedConfiguration, CommandId::StopLaunch],
            None => vec![CommandId::RunSelectedConfiguration, CommandId::DebugSelectedConfiguration],
        };
        RunWidget { name, running, buttons }
    }

    /// Stop on row `index` of the open list of configurations, when its program runs.
    pub fn navigation_stop(&self, revision: u64, index: usize) -> Option<Command> {
        let search = self.state.navigation.as_ref().filter(|s| s.revision == revision)?;
        let row = search.rows.get(index).filter(|r| r.stops())?;
        Some(Command::StopLaunch(On::Named(row.configuration()?.to_owned())))
    }

    /// An open list of configurations or debugged programs whose rows no longer say what the programs do is asked again.
    pub(super) fn follow_programs(&mut self) -> bool {
        use crate::navigation::Scope;
        let old = self.state.navigation.as_ref().is_some_and(|n| matches!(n.scope, Scope::Run | Scope::Debug | Scope::Configurations)
            && n.rows.iter().any(|r| r.configuration().is_some_and(|name| self.running(name) != r.running))
            || n.scope == Scope::Sessions && self.state.debug_sessions().iter().any(|s| n.rows.iter().any(|r| r.target == crate::navigation::Target::Session { id: s.id } && (r.running != s.running || r.detail != s.detail()))));
        if old { self.rank_navigation() }
        old
    }

    /// Whether Rerun's keys are Lenz's while a terminal has them: in the Run window, not in a shell.
    pub(super) fn reruns_from_terminal(&self, id: CommandId) -> bool {
        id == CommandId::Relaunch && self.state.terminal.panel() == Panel::Run
    }

    /// Whether the Debug window has the keys, which the adapters say after each event: a Stop or Rerun key then means the
    /// session it shows.
    pub fn set_debug_keys(&mut self, on: bool) {
        self.launches.debug_keys = on;
    }

    /// Whether a run of tests that is not debugged is in progress.
    fn tests_run(&self) -> bool {
        self.state.test_results.running() && !self.launches.programs.iter().any(|p| p.tests && !p.over)
    }

    fn runs(&self, m: Meant) -> bool {
        match m {
            Meant::Program(id) => self.launches.program(id).is_some_and(|p| !p.over),
            Meant::Tests => self.tests_run(),
        }
    }

    /// The running program of this folder's configuration `name`.
    fn named(&self, name: &str) -> Option<Meant> {
        let root = self.state.project.as_ref()?.root();
        let program = self.launches.programs.iter().find(|p| !p.over && p.of.as_ref().is_some_and(|(r, n)| r == root && n == name));
        // Tests of no configuration are debugged in a program without one.
        let tests = || self.test_runs.listed(name).and_then(|_| self.launches.programs.iter().find(|p| !p.over && matches!(p.again, Some(Again::Tests(_)))));
        program.or_else(tests).map(|p| Meant::Program(p.id)).or_else(|| (self.tests_run() && self.test_runs.name() == Some(name)).then_some(Meant::Tests))
    }

    /// Whether `p` can be started again here: its configuration is the open folder's, or it is of none.
    fn of_this_folder(&self, p: &Launched) -> bool {
        p.of.as_ref().is_none_or(|(root, _)| self.state.project.as_ref().is_some_and(|project| project.root() == root))
    }

    /// The project's compound `name`.
    fn compound(&self, name: &str) -> Option<&Configuration> {
        self.state.runs.configurations.iter().find(|c| c.kind == &COMPOUND && c.name == name)
    }

    /// The running program of configuration `name`, which a compound lists: not a run of its tests.
    fn member(&self, name: &str) -> Option<Meant> {
        self.named(name).filter(|m| matches!(m, Meant::Program(id) if self.launches.program(*id).is_some_and(|p| !p.tests)))
    }

    /// What runs of configuration `name`: its program, or those of the ones a compound lists.
    fn meant(&self, name: &str) -> Vec<Meant> {
        match self.compound(name) {
            Some(c) => c.members().iter().filter_map(|m| self.member(m)).collect(),
            None => self.named(name).into_iter().collect(),
        }
    }

    /// The program of the Run window's front tab.
    fn in_front_tab(&self) -> Option<Meant> {
        let tab = self.state.terminal.view(Panel::Run).active()?;
        let program = self.launches.programs.iter().find(|p| p.terminal == Some(tab.id()) && p.generation == tab.generation());
        program.map(|p| Meant::Program(p.id)).or_else(|| self.test_runs.has_tab((tab.id(), tab.generation())).then_some(Meant::Tests))
    }

    /// The program of the session the Debug window shows.
    fn debugged(&self) -> Option<Meant> {
        let id = self.state.debug()?.id;
        self.launches.program(id).map(|p| Meant::Program(p.id))
    }

    /// The program of the window that has the keys.
    fn focused_program(&self) -> Option<Meant> {
        if self.state.terminal.focused() {
            return (self.state.terminal.panel() == Panel::Run).then(|| self.in_front_tab()).flatten();
        }
        (self.launches.debug_keys && self.state.debug_window_shown()).then(|| self.debugged()).flatten()
    }

    /// What Stop shown with `on` stops, or why nothing.
    pub(super) fn to_stop(&self, on: &On) -> Result<Vec<Meant>, &'static str> {
        let mut all: Vec<Meant> = self.launches.programs.iter().filter(|p| !p.over).map(|p| Meant::Program(p.id)).collect();
        if self.tests_run() { all.push(Meant::Tests) }
        if all.is_empty() { return Err("Nothing is running") }
        let chosen = || self.state.run_selected.as_deref().map_or_else(Vec::new, |n| self.meant(n));
        let mut found: Vec<Meant> = match on {
            On::Focus => match self.focused_program().filter(|m| self.runs(*m)) {
                Some(m) => vec![m],
                None => match chosen() {
                    none if none.is_empty() && all.len() > 1 => return Err("Several programs are running: stop one in its tab, or in the run widget's list"),
                    none if none.is_empty() => all,
                    chosen => chosen,
                },
            },
            On::Chosen => chosen(),
            On::Tab => self.in_front_tab().into_iter().collect(),
            On::Session => self.debugged().into_iter().collect(),
            On::Named(name) => self.meant(name),
        };
        found.retain(|m| self.runs(*m));
        if found.is_empty() { Err("It is not running") } else { Ok(found) }
    }

    /// What Rerun shown with `on` runs again, or why nothing.
    pub(super) fn to_rerun(&self, on: &On) -> Result<Rerun, &'static str> {
        let asked = match on { On::Chosen => self.state.run_selected.as_deref(), On::Named(name) => Some(name.as_str()), _ => None };
        if let Some(c) = asked.and_then(|name| self.compound(name)) {
            let running = self.meant(&c.name);
            if running.is_empty() { return Err("It is not running") }
            // Debugged, when one of its programs was started so.
            let debug = running.iter().any(|m| matches!(m, Meant::Program(id) if matches!(self.launches.program(*id).and_then(|p| p.again.as_ref()), Some(Again::Configuration(_, true)))));
            return Ok(Rerun::Compound(Box::new(c.clone()), debug));
        }
        let found = match on {
            On::Focus => self.focused_program(),
            On::Chosen => Some(self.state.run_selected.as_deref().and_then(|n| self.named(n)).ok_or("It is not running")?),
            On::Tab => self.in_front_tab(),
            On::Session => self.debugged(),
            On::Named(name) => Some(self.named(name).ok_or("It is not running")?),
        };
        match found {
            Some(Meant::Tests) if !self.test_runs.ran() => Err("No test run yet"),
            Some(Meant::Program(id)) => {
                let p = self.launches.program(id).ok_or("Nothing was run yet")?;
                match &p.again {
                    None => Err("Lenz did not start this program"),
                    Some(_) if !self.of_this_folder(p) => Err("It belongs to another folder: open that folder to run it again"),
                    Some(_) => Ok(Rerun::Meant(Meant::Program(id))),
                }
            }
            Some(m) => Ok(Rerun::Meant(m)),
            // Programs are known as long as their tab: only the tabs of an earlier test run are nobody's.
            None if *on == On::Tab && self.state.terminal.view(Panel::Run).active().is_some() => Err("An older test run: run its tests from the editor again"),
            None => {
                let last = self.launches.last.clone().filter(|_| *on == On::Focus).ok_or("Nothing was run yet")?;
                let running = match &last {
                    Again::Configuration(c, debug) if c.kind == &COMPOUND => return Ok(Rerun::Compound(c.clone(), *debug)),
                    Again::Configuration(c, _) => self.named(&c.name),
                    Again::Tests(_) => self.launches.programs.iter().find(|p| p.tests && !p.over).map(|p| Meant::Program(p.id)),
                };
                Ok(running.map_or(Rerun::Last(last), Rerun::Meant))
            }
        }
    }

    /// The configurations Run… and Debug… list: the project's, then the active file when it can run by itself.
    pub(crate) fn run_configurations(&self) -> Contents {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Contents::default() };
        let (mut list, _) = run_config::all(&root, &self.state.found);
        if let Some(t) = self.state.active().filter(|t| !t.untitled() && t.source.starts_with(&root)) {
            list.configurations.extend(run_config::open_file(&root, &t.source, &self.state.head(t)));
        }
        list
    }

    pub(super) fn launch_refused(&mut self, why: &str) -> Effect {
        self.state.messages.push(why.to_owned());
        Effect { repaint: true, ..Effect::default() }
    }

    /// The configuration named `name` as it is now (see [`Self::run_configurations`]), or why it cannot run; `None` when
    /// there is none.
    fn configuration(&self, name: &str) -> Option<Result<Configuration, String>> {
        let list = self.run_configurations();
        if let Some(b) = list.broken.iter().find(|b| b.name == name) { return Some(Err(format!("“{name}” cannot run: {}", b.why))) }
        list.configurations.into_iter().find(|c| c.name == name).map(Ok)
    }

    /// `c` as it is now, for running it again: as it was when it is no longer there.
    pub(super) fn as_now(&self, c: Configuration) -> Result<Configuration, String> {
        self.configuration(&c.name).unwrap_or(Ok(c))
    }

    /// Start the configuration named `name`, under the debugger when `debug`.
    pub(super) fn launch_named(&mut self, name: &str, debug: bool) -> Effect {
        match self.configuration(name) {
            Some(Ok(c)) => self.launch(c, debug),
            Some(Err(why)) => self.launch_refused(&why),
            None => {
                if let Some(effect) = self.launch_listed(name, debug) { return effect }
                let root = self.state.project.as_ref().map(|p| p.root().to_path_buf());
                let error = root.and_then(|r| run_config::all(&r, &self.state.found).1);
                self.launch_refused(&error.unwrap_or_else(|| format!("There is no configuration named “{name}”")))
            }
        }
    }

    pub(super) fn launch_file(&mut self, debug: bool) -> Effect {
        if let Some(why) = self.launch_disabled(if debug { CommandId::DebugCurrentFile } else { CommandId::RunCurrentFile }) { return self.launch_refused(why) }
        let (Some(root), Some(t)) = (self.state.project.as_ref().map(|p| p.root().to_path_buf()), self.state.active()) else { return Effect::default() };
        match run_config::open_file(&root, &t.source, &self.state.head(t)) {
            Ok(c) => self.launch(c, debug),
            Err(why) => self.launch_refused(why),
        }
    }

    /// The project's own configurations (its file's, then those found in it), without the current file's.
    pub(crate) fn saved_run_configurations(&self) -> Contents {
        self.state.project.as_ref().map_or_else(Contents::default, |p| run_config::all(p.root(), &self.state.found).0)
    }

    /// Look for what the project offers, off this thread: in `files` once they are listed, before that at its root alone.
    pub(super) fn find_run_configurations(&mut self) {
        let Some(p) = &self.state.project else { return };
        self.launches.asked += 1;
        let (root, files, asked) = (p.root().to_path_buf(), p.entries(), self.launches.asked);
        let (tx, generation, settings) = (self.tx.clone(), self.project_generation.load(Ordering::Relaxed), self.state.semantics.settings().clone());
        self.jobs.submit(Priority::Background, move || {
            let found = run_config::find(&root, files.iter().flat_map(|batch| batch.iter()).map(|e| &*e.path), &settings);
            let runs = run_config::all(&root, &found).0;
            let _ = tx.send_blocking(Completion::RunConfigurationsRead { generation, asked, found, runs });
        });
    }

    /// What the project offers was found, and its list read with it (search `asked`; an older one's answer is dropped).
    pub(super) fn run_configurations_read(&mut self, asked: u64, found: run_config::Found, runs: Contents) -> Effect {
        if asked < self.launches.asked { return Effect::default() }
        self.state.found = Arc::new(found);
        self.set_runs(runs);
        Effect { repaint: true, ..Effect::default() }
    }

    /// The list was read: the chosen one stays while it is still there, else the first is chosen.
    fn set_runs(&mut self, runs: Contents) {
        if !self.state.run_selected.as_ref().is_some_and(|s| runs.has(s) || self.test_runs.listed(s).is_some()) { self.state.run_selected = runs.names().next().map(str::to_owned) }
        self.state.runs = runs;
    }

    /// Read the list again, after the dialog or an import wrote the file.
    pub(super) fn reread_runs(&mut self) {
        let runs = self.saved_run_configurations();
        self.set_runs(runs);
        // An answer on its way has the file as it was before.
        self.find_run_configurations();
    }

    pub(super) fn select_run_configuration(&mut self, name: String) -> Effect {
        let there = |s: &Self| s.state.runs.has(&name) || s.test_runs.listed(&name).is_some();
        if !there(self) { self.reread_runs() }
        if !there(self) { return self.launch_refused(&format!("There is no configuration named “{name}”")) }
        self.state.run_selected = Some(name);
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn launch_selected(&mut self, debug: bool) -> Effect {
        let id = if debug { CommandId::DebugSelectedConfiguration } else { CommandId::RunSelectedConfiguration };
        if let Some(why) = self.launch_disabled(id) { return self.launch_refused(why) }
        let name = self.state.run_selected.clone().unwrap_or_default();
        self.launch_named(&name, debug)
    }

    /// Start `c`, as asked for: it becomes the top bar's choice, as RubyMine's run widget follows the last run.
    pub(super) fn launch(&mut self, c: Configuration, debug: bool) -> Effect {
        if self.state.runs.has(&c.name) { self.state.run_selected = Some(c.name.clone()); }
        self.start_configuration(c, debug)
    }

    fn start_configuration(&mut self, c: Configuration, debug: bool) -> Effect {
        if let Some(why) = self.launch_disabled(if debug { CommandId::DebugConfiguration } else { CommandId::RunConfiguration }) { return self.launch_refused(why) }
        if c.kind == &COMPOUND { return self.launch_all(c, debug, false) }
        // Tests report their results, and run beside a program, as those run from the editor.
        if c.kind.tests.is_some() {
            let before = self.test_runs.run_id();
            let effect = self.run_test_configuration(c.clone(), debug);
            // What was refused is not what Rerun runs.
            if self.test_runs.run_id() != before { self.launches.last = Some(Again::Configuration(Box::new(c), debug)) }
            return effect;
        }
        match self.start_program(c, debug) {
            Ok((said, effect)) => {
                self.state.messages.push(format!("{} {said}", if debug { "Debugging" } else { "Running" }));
                effect
            }
            Err(why) => self.launch_refused(&why),
        }
    }

    /// Start every program compound `c` lists, each under its debugger when `debug` and it has one. One that runs already
    /// is left or, when `again`, stopped and started again once it is over. One message says what became of each.
    fn launch_all(&mut self, c: Configuration, debug: bool, again: bool) -> Effect {
        let file = self.saved_run_configurations();
        let mut effect = Effect { repaint: true, ..Effect::default() };
        let (mut parts, mut new, mut started) = (Vec::new(), Vec::new(), false);
        for (i, name) in c.members().iter().enumerate() {
            let part = match file.configurations.iter().find(|m| m.origin == Origin::File && m.name == *name) {
                // One that still stops is started again too; without `again` its tab says so.
                Some(m) if m.starts_alone() => match if again { self.running_program(name) } else { self.busy(name) } {
                    Some(id) if again => {
                        effect = self.restart_when_over(id);
                        started = true;
                        format!("restarting {name}")
                    }
                    Some(_) => format!("{name} was already running"),
                    None => {
                        new.push((i, m.clone(), debug && run_config::for_kind(m.kind, &self.state.found).is_ok()));
                        String::new()
                    }
                },
                Some(m) => format!("“{name}” {}", run_config::not_started(Some(m.kind))),
                None => match file.broken.iter().find(|b| b.name == *name) {
                    Some(b) => format!("“{name}”: {}", b.why),
                    None => format!("“{name}” {}", run_config::not_started(None)),
                },
            };
            parts.push(part);
        }
        // Those that only run come first, so that the Debug window ends up in front.
        new.sort_by_key(|(.., debugged)| *debugged);
        for (i, m, debugged) in new {
            let name = m.name.clone();
            let said = match self.start_program(m, debugged) {
                Ok((said, done)) => {
                    (effect, started) = (done, true);
                    format!("{} {said}{}", if debugged { "debugging" } else { "running" }, if debug && !debugged { " (no debugger)" } else { "" })
                }
                Err(why) => format!("“{name}”: {why}"),
            };
            if let Some(part) = parts.get_mut(i) { *part = said }
        }
        if started { self.launches.last = Some(Again::Configuration(Box::new(c), debug)) }
        self.state.messages.push(parts.join(" · "));
        effect
    }

    /// The program of configuration `name` that is not over: it runs, or still stops.
    fn running_program(&self, name: &str) -> Option<u64> {
        match self.named(name) { Some(Meant::Program(id)) => Some(id), _ => None }
    }

    /// The program of configuration `name`, running or stopping: its tab says so when it is over.
    fn busy(&self, name: &str) -> Option<u64> {
        let id = self.running_program(name)?;
        let tab = self.launches.program(id).and_then(|p| self.state.terminal.tabs.iter().find(|t| Some(t.id()) == p.terminal));
        tab.is_none_or(|t| t.running() || t.starting()).then_some(id)
    }

    /// Start configuration `c`, one of a program, in its own Run tab: what to say it runs, or why it does not start.
    fn start_program(&mut self, c: Configuration, debug: bool) -> Result<(String, Effect), String> {
        let root = self.state.project.as_ref().map(|p| p.root().to_path_buf()).ok_or("Open a project folder first")?;
        if self.busy(&c.name).is_some() { return Err(format!("“{}” is already running", c.name)) }
        let with = match run_config::for_kind(c.kind, &self.state.found) {
            Err(why) if debug => return Err(why.to_owned()),
            with => with.ok().filter(|_| debug).map(|with| run_config::chosen(with, self.state.semantics.settings())),
        };
        let env = run_config::env(c.kind, &self.state.found, self.state.semantics.settings(), &root, &c.folder(&root), &c.env)?;
        let mut plan = run_config::plan(&c, &root, &env, &self.index_cache_dir)?;
        let with = with.map(|with| plan.under.unwrap_or(with));
        self.launches.next += 1;
        let id = self.launches.next;
        let key = tab_key(&root, &c.name);
        let own = plan.env.clone();
        let at = plan.cwd.clone();
        let debugger = match with { Some(with) => Some((with, self.reach(with, id, &mut plan, Site { root: &root, own, key: &key, at: &at })?)), None => None };
        let (tab, mut effect) = match &debugger {
            Some((_, reach)) if !reach.tab_first() => (None, Effect::default()),
            _ => { let (tab, effect) = self.run_plan(&plan, &key, true).inspect_err(|_| self.forget_socket(id))?; (Some(tab), effect) }
        };
        let label = plan.label.clone();
        let said = match &plan.from {
            Some(from) => format!("{} ({from})", c.name),
            None => c.name.clone(),
        };
        let of = Some((root, c.name.clone()));
        let again = Again::Configuration(Box::new(c), debug);
        self.launches.last = Some(again.clone());
        self.add_program(Launched { of, again: Some(again), ..Launched::new(id, label.clone()).in_tab(tab) });
        if let Some((with, reach)) = debugger { self.start_debugger(with, id, label, reach) }
        effect.repaint = true;
        Ok((said, effect))
    }

    /// Runs `plan` in the Run tab of `key`, which comes to the `front`: the tab, and which of its programs this is. The keys
    /// stay where they were, as in other editors.
    pub(super) fn run_plan(&mut self, plan: &crate::test_run::Plan, key: &str, front: bool) -> Result<((terminal::Id, u64), Effect), String> {
        let program = terminal::Program { program: plan.program.clone(), args: plan.args.clone(), env: plan.env.clone(), cwd: plan.cwd.clone(), label: plan.label.clone(), tap: plan.tap.clone() };
        let keys = self.state.terminal.focused().then(|| self.state.terminal.active().map(|t| (t.id(), t.panel()))).flatten();
        let (tab, effect) = if front {
            let started = self.run_in_terminal(program, key, Panel::Run)?;
            match keys {
                None => { self.terminal_command(terminal::Command::Focus(false)); }
                Some((agent, Panel::Agents)) => { self.terminal_command(terminal::Command::Activate(agent)); }
                Some(_) => {}
            }
            started
        } else { self.run_behind(program, key, Panel::Run)? };
        let generation = self.state.terminal.tabs.iter().find(|t| t.id() == tab).map_or(0, |t| t.generation());
        Ok(((tab, generation), effect))
    }

    /// Configurations of `root` got other names (from, to): their programs and tabs, the chosen one and what Rerun
    /// means are theirs still.
    pub(super) fn configurations_renamed(&mut self, root: &Path, names: &[(String, String)]) {
        let follow = |name: &mut String| if let Some((_, to)) = names.iter().find(|(from, _)| from == name) { to.clone_into(name) };
        for p in &mut self.launches.programs {
            let Some((_, name)) = p.of.as_mut().filter(|(folder, _)| folder == root) else { continue };
            follow(name);
            if let Some(Again::Configuration(c, _)) = &mut p.again { follow(&mut c.name) }
        }
        for key in self.state.terminal.tabs.iter_mut().filter_map(|t| t.reuse.as_mut()) {
            if let Some((_, to)) = names.iter().find(|(from, _)| *key == tab_key(root, from)) { *key = tab_key(root, to) }
        }
        if let Some(Again::Configuration(c, _)) = &mut self.launches.last { follow(&mut c.name) }
        if let Some(c) = self.test_runs.configuration_mut() { follow(&mut c.name) }
        if let Some(name) = &mut self.state.run_selected { follow(name) }
    }

    /// Keep `p`, and of those that ended only the ones that can still be rerun from their tab or the Debug window.
    pub(super) fn add_program(&mut self, p: Launched) {
        let (tabs, sessions) = (&self.state.terminal.tabs, &self.state.debug);
        self.launches.programs.retain(|p| !p.over || sessions.iter().any(|d| d.id == p.id) || tabs.iter().any(|t| Some(t.id()) == p.terminal && t.generation() == p.generation));
        self.launches.programs.push(p);
    }

    pub(super) fn relaunch(&mut self, on: &On) -> Effect {
        let what = match self.to_rerun(on) { Ok(what) => what, Err(why) => return self.launch_refused(why) };
        let m = match what {
            Rerun::Last(again) => return self.start_again(again),
            Rerun::Compound(c, debug) => return match self.as_now(*c) {
                Ok(c) if c.kind == &COMPOUND => self.launch_all(c, debug, true),
                Ok(c) => self.start_configuration(c, debug),
                Err(why) => self.launch_refused(&why),
            },
            Rerun::Meant(m) => m,
        };
        if !self.runs(m) {
            return match m {
                Meant::Tests => self.rerun_tests(false),
                Meant::Program(id) => match self.launches.program(id).and_then(|p| p.again.clone()) { Some(again) => self.start_again(again), None => Effect::default() },
            };
        }
        // It starts again once it is over.
        let (name, effect) = match m {
            Meant::Tests => {
                let effect = self.stop_tests();
                (self.test_runs.restart().unwrap_or_default(), effect)
            }
            Meant::Program(id) => {
                let effect = self.restart_when_over(id);
                let Some((name, again)) = self.launches.program(id).map(|p| (p.name().to_owned(), p.again.clone())) else { return effect };
                // Now it is what was started last, not a compound that lists it (see `launch_wake`).
                self.launches.last = again;
                (name, effect)
            }
        };
        self.state.messages.push(format!("Restarting {name}…"));
        effect
    }

    fn start_again(&mut self, again: Again) -> Effect {
        match again {
            Again::Configuration(c, debug) => match self.as_now(*c) {
                Ok(c) => self.start_configuration(c, debug),
                Err(why) => self.launch_refused(&why),
            },
            Again::Tests(last) => self.repeat(last, true),
        }
    }

    /// Restart Terminal in the Run window is Rerun, which Lenz follows, or says why it cannot; `None` in any other panel.
    pub(super) fn restart_program(&mut self) -> Option<Effect> {
        let run = self.state.terminal.active().is_some_and(|t| t.panel() == Panel::Run && !t.running() && !t.starting());
        run.then(|| self.relaunch(&On::Tab))
    }

    pub(super) fn stop_launch(&mut self, on: &On) -> Effect {
        let mut effect = Effect { repaint: true, ..Effect::default() };
        match self.to_stop(on) {
            Ok(all) => for m in all {
                effect = match m { Meant::Program(id) => self.stop_program(id), Meant::Tests => self.stop_tests() };
            },
            Err(why) => return self.launch_refused(why),
        }
        effect
    }

    /// Stop program `id` and start it again once it is over; asked twice, it is stopped once.
    fn restart_when_over(&mut self, id: u64) -> Effect {
        let waits = self.launches.program(id).is_some_and(|p| p.restart);
        let effect = if waits { Effect { repaint: true, ..Effect::default() } } else { self.stop_program(id) };
        match self.launches.programs.iter_mut().find(|p| p.id == id) {
            // It had no tab yet: nothing is left to wait for.
            Some(Launched { over: true, again: Some(again), .. }) => { let again = again.clone(); self.start_again(again) }
            Some(p) => { p.restart = true; effect }
            None => effect,
        }
    }

    /// Stop program `id`: a debugged one is told to end through the debugger; anything else, and one that did not end when
    /// it was told so before, with its tab's program.
    pub(super) fn stop_program(&mut self, id: u64) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        let folder = self.folder_of(id);
        let Some(p) = self.launches.programs.iter_mut().find(|p| p.id == id) else { return repaint };
        p.restart = false;
        let terminal = p.terminal;
        if p.tests { self.test_runs.stopped_debugged() }
        if let Some(d) = self.state.session_mut(id) {
            let attached = d.debugger.attached();
            if let (Way::Held { .. }, Some(folder)) = (&d.with.way, &folder) { held::end(folder) }
            // An adapter that has not asked for the tab yet has no program to end: it goes itself. Some debuggers only let go of
            // the program: the tab's end is the program's.
            if d.with.ends() && !d.held() && d.connection.is_some() && !d.ended() && (attached || terminal.is_some()) && !std::mem::replace(&mut d.stopping, true) {
                // A program Lenz attached to goes on: Stop detaches from it.
                d.debugger.disconnect(!attached);
                d.debugger.note(if attached { "Detaching…" } else { "Stopping the program…" });
                self.flush_debugger();
                return repaint;
            }
            d.cancel.store(true, Ordering::Relaxed);
        }
        match terminal {
            Some(tab) => self.stop_terminal(tab),
            None => {
                let label = p.label.clone();
                let attached = self.state.session_mut(id).is_some_and(|d| d.debugger.attached());
                return self.program_over(id, true, &if attached { format!("Detached from {label}") } else { format!("{label} ended") });
            }
        }
        repaint
    }

    /// Something changed in terminal tab `terminal`: when the program Run or Debug started there is over, say so, or start
    /// it again for a Rerun that waited for this.
    pub(super) fn launch_wake(&mut self, terminal: terminal::Id) -> Effect {
        let Some((id, generation)) = self.launches.programs.iter().find(|p| !p.over && p.terminal == Some(terminal)).map(|p| (p.id, p.generation)) else { return Effect::default() };
        let Some(exit) = self.terminal_over(terminal, generation) else { return Effect::default() };
        // Its tab closed, or another folder opened: that ends a Rerun too.
        let open = self.state.terminal.tabs.iter().any(|t| t.id() == terminal);
        let label = self.launches.program(id).map_or("", |p| &p.label);
        let ended = match exit { Some(e) => format!("{label} ended: {e}"), None => format!("{label} ended") };
        self.program_over(id, open, &ended)
    }

    /// Program `id` is over, as `ended` says: say so, or start it again for a Rerun that waited for this while its tab is
    /// `open`. Tests say it with their results.
    pub(super) fn program_over(&mut self, id: u64, open: bool, ended: &str) -> Effect {
        let open = open && self.launches.program(id).is_some_and(|p| self.of_this_folder(p));
        let Some(p) = self.launches.programs.iter_mut().find(|p| p.id == id && !p.over) else { return Effect::default() };
        p.over = true;
        let again = if p.restart && open { p.again.clone() } else { None };
        let (tests, tab) = (p.tests, p.terminal);
        // A program that never came, though what was to build it ended well.
        let none = self.folder_of(id).is_some_and(|folder| !held::came(&folder)) && self.state.terminal.tabs.iter().any(|t| Some(t.id()) == tab && t.exit.is_some_and(|e| e.success()));
        self.forget_socket(id);
        self.state.semantics.close_debugger(id);
        let mut ended = std::borrow::Cow::Borrowed(ended);
        // Its debugger's failure, which was said, ended it.
        let mut failed = false;
        if let Some(d) = self.state.session_mut(id) {
            let stopped = d.cancel.swap(true, Ordering::Relaxed);
            if tab.is_some() && !stopped && *d.debugger.status() == debug_core::Status::Starting {
                match d.with.way {
                    // Its build failed, or ran no program of its own.
                    Way::LanguageServer { .. } => ended.to_mut().push_str(" · No Java program of this run came to the debugger"),
                    Way::Held { none: why, .. } if none => { ended.to_mut().push_str(" · "); ended.to_mut().push_str(why) }
                    _ => {}
                }
            }
            // An adapter goes with its connection.
            d.connection = None;
            d.debugger.closed();
            d.debugger.note(&ended);
            failed = d.failed;
        }
        if tests && tab.is_none() { self.tests_without_tab(&ended); }
        if !tests && !failed && again.is_none() { self.state.messages.push(ended.into_owned()) }
        self.refresh_debug_view();
        let Some(again) = again else { return Effect { repaint: true, ..Effect::default() } };
        // Started again with its compound: Rerun still means the compound.
        let compound = self.launches.last.take_if(|last| matches!((last, &again), (Again::Configuration(all, _), Again::Configuration(c, _)) if all.members().contains(&c.name)));
        let effect = self.start_again(again);
        if compound.is_some() { self.launches.last = compound }
        effect
    }
}
