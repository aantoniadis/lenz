//! The AI Agents dialog's orchestration. [`lenz_agent::setup::Setup`] is the dialog: its pages, fields, validation
//! and file writes. The session opens it on a user command (never at startup), runs its Tests, model lists and
//! looks for local servers on their own thread, drops results the dialog no longer waits for, and keeps the status
//! bar's Agent. Every AI command goes through [`Session::ask_agent`]: the project's rules choose the Agent, and code
//! goes to a remote one only after the user agreed to its destination for this project, in a dialog that is the same
//! in both adapters (Cancel sends nothing).
use super::*;
use lenz_agent::config::{Agent, Config, Feature};
use lenz_agent::policy::{Choice, Place};
use lenz_agent::setup::{self, Active, Setup};
use lenz_agent::tools::Cancel;

pub use lenz_agent::setup::{Host as AgentsHost, Paths as AgentsPaths};

/// Why AI Agents… cannot open: there is nowhere to keep `agents.toml`.
pub const NO_CONFIG_FOLDER: &str = "Lenz cannot find a configuration folder: set HOME or XDG_CONFIG_HOME";

/// Where the dialog reads and writes and the computer it asks: the user's, unless a test gives its own.
pub(super) struct Env {
    paths: Option<AgentsPaths>,
    host: Option<Arc<dyn AgentsHost + Send + Sync>>,
    /// Stops the open dialog's work; replaced each time the dialog opens.
    cancel: Cancel,
    /// Counts openings: work of a dialog since closed is dropped, though a new dialog numbers its work afresh.
    opened: u64,
    /// `agents.toml` as last read, for the status bar when the folder's trust changes.
    config: Option<Config>,
    /// An AI command waiting for the first-send confirmation.
    pending: Option<Pending>,
    /// What tests' AI commands would have sent, and to which Agent.
    #[cfg(any(test, feature = "test-support"))]
    sent: Vec<String>,
}

/// What an AI command does once it may send: given the session and the chosen Agent.
type Then = Box<dyn FnOnce(&mut Session, Agent) -> Effect + Send>;

/// An AI command held until the user answers the first-send confirmation.
pub(super) struct Pending {
    agent: Agent,
    folder: Option<PathBuf>,
    then: Then,
    /// What it does when nothing is sent.
    unsent: Box<dyn FnOnce(&mut Session) + Send>,
}

impl Env {
    /// The user's folders and this computer, resolved when the dialog first needs them.
    pub(super) fn user() -> Env {
        Env { paths: None, host: None, cancel: Cancel::default(), opened: 0, config: None, pending: None,
            #[cfg(any(test, feature = "test-support"))]
            sent: Vec::new() }
    }

    /// Test builds never fall back to the user's files: a test that did not give its own has none.
    fn paths(&self) -> Option<AgentsPaths> {
        if cfg!(any(test, feature = "test-support")) { return self.paths.clone(); }
        self.paths.clone().or_else(AgentsPaths::user)
    }

    fn host(&self, paths: &AgentsPaths) -> Arc<dyn AgentsHost + Send + Sync> {
        self.host.clone().unwrap_or_else(|| Arc::new(setup::Machine { secrets: paths.secrets.clone() }))
    }

    fn restart(&mut self) {
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.opened += 1;
    }
}

impl Session {
    /// Use these files and this host for the AI Agents dialog instead of the user's (tests: a temporary folder and a
    /// fake keyring, so no test reads or writes the real ones).
    /// A test that gives its own Agents is about AI: the AI Features setting is on for it (in memory; the default,
    /// and a session that never calls this, stay off).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_agents_env(&mut self, paths: AgentsPaths, host: Arc<dyn AgentsHost + Send + Sync>) {
        self.agents_env.paths = Some(paths);
        self.agents_env.host = Some(host);
        self.state.settings.ai_features = true;
    }

    /// Turns the AI Features setting on or off and saves it. Off stops what the Agents were doing and takes away what
    /// they showed: a Lineage (and its Recording, whose worktree is removed as on Cancel), a Sketch and its Case
    /// picker, AI Agents…, the first-send confirmation and the status bar's Agent. While a file a Recording added waits
    /// for Keep or Remove the setting stays on: turning it off neither deletes nor keeps a file for the user.
    pub(super) fn set_ai_features(&mut self, on: bool) -> Effect {
        if self.state.settings.ai_features == on || self.disabled(CommandId::AiFeatures).is_some() { return Effect::default(); }
        if !on {
            // Closing a Lineage stops its Recording; a Sketch closes its picker.
            self.close_results();
            self.close_chat();
            self.close_agents();
            if self.state.consent.is_some() { self.drop_consent(); }
            self.state.active_agent = None;
            self.agents_env.config = None;
        }
        self.state.settings.ai_features = on;
        self.save_settings();
        // The status bar's last message may be an Agent's: this one takes its place.
        self.state.messages.push(if on { "AI Features are on" } else { "AI Features are off: nothing goes to an Agent" }.into());
        Effect { repaint: true, ..Effect::default() }
    }

    /// The real project folder the dialog and the status bar's Agent are for.
    pub(super) fn agents_folder(&self) -> Option<PathBuf> { self.state.project.as_ref().map(|p| lenz_agent::policy::real_folder(p.root())) }

    /// Whether the open folder's tools are trusted (Codex runs only then).
    pub(super) fn agents_trusted(&self) -> bool { self.folder_trust() == Some(crate::semantics::provider::Trust::Trusted) }

    /// The status bar's Agent for `config` here, remembering `config` for when the folder's trust changes.
    fn set_active_agent(&mut self, config: &Config) {
        let folder = self.agents_folder();
        let place = Place { folder: folder.as_deref(), trusted: self.agents_trusted() };
        self.state.active_agent = Some(Active::of(config, place));
        self.agents_env.config = Some(config.clone());
        self.companion_config(config);
    }

    /// `agents.toml` as it is now; empty when there is none.
    #[cfg(unix)]
    pub(super) fn agents_config(&self) -> Config { self.agents_env.paths().map(|paths| setup::load(&paths.agents).0).unwrap_or_default() }

    /// The folder's trust changed: the status bar's Agent may run here now, or no longer (Codex).
    pub(super) fn refresh_active_agent(&mut self) {
        if let Some(config) = self.agents_env.config.take() { self.set_active_agent(&config); }
    }

    pub(super) fn agents_disabled(&self, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::AiAgents | CommandId::ReloadAgents => self.agents_env.paths().is_none().then_some(NO_CONFIG_FOLDER),
            _ => None,
        }
    }

    /// The status bar's AI item, once `agents.toml` has been read: `AI: claude · remote`, and whether the Agent cannot
    /// run in this project (shown as an error). A click opens AI Agents….
    pub fn agent_status(&self) -> Option<(String, bool)> {
        if self.state.plain() || self.state.hidden(CommandId::AiAgents) { return None; }
        let active = self.state.active_agent()?;
        Some((format!("AI: {}", active.label()), active.unavailable.is_some()))
    }

    pub(super) fn open_agents(&mut self) -> Effect {
        if self.disabled(CommandId::AiAgents).is_some() { return Effect::default(); }
        let Some(paths) = self.agents_env.paths() else { return Effect::default() };
        self.agents_env.restart();
        let host = self.agents_env.host(&paths);
        let folder = self.agents_folder();
        let dialog = Setup::open(paths, Place { folder: folder.as_deref(), trusted: self.agents_trusted() }, &*host);
        self.set_active_agent(&dialog.config().clone());
        self.state.agents = Some(dialog);
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn close_agents(&mut self) -> Effect {
        self.agents_env.restart();
        let was_open = self.state.agents.take().is_some();
        Effect { repaint: was_open, ..Effect::default() }
    }

    /// A button, key or menu item of the open dialog. One the dialog refuses changes nothing but its notice.
    pub(super) fn agents_command(&mut self, command: setup::Command) -> Effect {
        let Some(paths) = self.agents_env.paths() else { return Effect::default() };
        let host = self.agents_env.host(&paths);
        let Some(dialog) = self.state.agents.as_mut() else { return Effect::default() };
        let effect = dialog.command(command, &*host);
        let config = dialog.config().clone();
        self.set_active_agent(&config);
        match effect {
            setup::Effect::None => {}
            setup::Effect::Close => return self.close_agents(),
            setup::Effect::Job(job) => self.agents_job(job),
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// What `key` does in the open dialog, the same in both adapters: a command to dispatch, or `None` when the
    /// dialog ignores it (it still keeps it from the windows behind).
    pub fn agents_key(&self, key: &lenz_content::field_edit::Key) -> Option<Command> {
        let dialog = self.state.agents.as_ref()?;
        Some(match crate::chrome::agents::key(dialog, key)? {
            crate::chrome::agents::KeyAction::Dialog(command) => Command::Agents(command),
            crate::chrome::agents::KeyAction::Edit(command) => Command::AgentsEdit(command),
        })
    }

    /// Edits the focused field's text with the form's caret. A key field is never copied or cut.
    pub(super) fn agents_edit(&mut self, command: lenz_content::field_edit::Command) -> Effect {
        use lenz_content::field_edit::Command as E;
        let Some(setup::Page::Form(form)) = self.state.agents.as_ref().map(|d| d.page()) else { return Effect::default() };
        let Some(field) = form.focused() else { return Effect::default() };
        let secret = field.input == setup::Input::Secret;
        if !matches!(field.input, setup::Input::Text | setup::Input::Number | setup::Input::Secret) { return Effect::default(); }
        if secret && matches!(command, E::Copy | E::Cut) { return Effect::default(); }
        let (focus, mut text) = (form.focus, field.value.clone());
        let mut cursor = self.state.agents_cursor();
        let outcome = cursor.execute(&mut text, command.first_line());
        self.state.agents_cursor = (focus, cursor);
        let mut effect = if outcome.changed { self.agents_command(setup::Command::SetText(text)) } else { Effect { repaint: true, ..Effect::default() } };
        effect.copy = outcome.copy.filter(|_| !secret);
        effect
    }

    /// Runs the dialog's work on its own thread: a Test can wait on a network or a command-line agent for a minute,
    /// which would hold one of the editor's few job workers.
    fn agents_job(&mut self, job: setup::Job) {
        let (tx, cancel, dialog) = (self.tx.clone(), self.agents_env.cancel.clone(), self.agents_env.opened);
        let relay = std::env::current_exe().unwrap_or_default();
        let failed = |why: String| match &job.what {
            setup::JobKind::Test { .. } => setup::Done::Test(job.work, Err(why)),
            setup::JobKind::Models { .. } => setup::Done::Models(job.work, Err(why)),
            setup::JobKind::Look { .. } => setup::Done::Look(job.work, Vec::new()),
        };
        let fallback = failed("Lenz could not start a worker thread".into());
        let started = std::thread::Builder::new().name("agents-job".into()).spawn(move || {
            let done = job.run(&relay, &cancel);
            let _ = tx.send_blocking(Completion::Agents { dialog, done });
        });
        if started.is_err() { self.agents_done(dialog, fallback); }
    }

    pub(super) fn agents_done(&mut self, dialog: u64, done: setup::Done) -> Effect {
        if dialog != self.agents_env.opened { return Effect::default(); }
        let Some(dialog) = self.state.agents.as_mut() else { return Effect::default() };
        dialog.finished(done);
        let config = dialog.config().clone();
        self.set_active_agent(&config);
        Effect { repaint: true, ..Effect::default() }
    }

    /// Reload Agents: reads `agents.toml` again, in the open dialog too, and says what it found.
    pub(super) fn reload_agents(&mut self) -> Effect {
        if self.disabled(CommandId::ReloadAgents).is_some() { return Effect::default(); }
        let Some(paths) = self.agents_env.paths() else { return Effect::default() };
        let (config, notice) = match self.state.agents.as_mut() {
            Some(dialog) => {
                dialog.reload(&*self.agents_env.host(&paths));
                (dialog.config().clone(), dialog.notice().cloned())
            }
            None => setup::load(&paths.agents),
        };
        self.set_active_agent(&config);
        let message = match notice {
            Some(notice) => notice.text,
            None => match config.agents.len() {
                0 => format!("Reloaded {}: no Agents are set up", lenz_agent::config::FILE),
                1 => format!("Reloaded {}: 1 Agent", lenz_agent::config::FILE),
                n => format!("Reloaded {}: {n} Agents", lenz_agent::config::FILE),
            },
        };
        self.state.messages.push(message);
        Effect { repaint: true, ..Effect::default() }
    }
}

impl Session {
    /// An AI command's way to an Agent: reads `agents.toml` (an AI command is the only time Lenz does), lets the
    /// project's rules choose the Agent (`Err`: why none can run here), then runs `then` with it, at once when the code
    /// stays on this computer or the project agreed to the Agent's destination, otherwise once the user answers the
    /// first-send confirmation, which names what is sent (`what`) and where. Cancel sends nothing, and runs `unsent`.
    pub(crate) fn ask_agent(&mut self, feature: Feature, what: &str, unsent: impl FnOnce(&mut Session) + Send + 'static, then: impl FnOnce(&mut Session, Agent) -> Effect + Send + 'static) -> Result<Effect, String> {
        let (config, agent) = self.choose_agent_in(feature)?;
        if config.agreed(&agent, self.agents_folder().as_deref()) { return Ok(then(self, agent)); }
        Ok(self.ask_consent(feature.label(), agent, what, unsent, then))
    }

    /// Opens the first-send confirmation: `who` would send `what` to `agent`.
    pub(super) fn ask_consent(&mut self, who: &str, agent: Agent, what: &str, unsent: impl FnOnce(&mut Session) + Send + 'static, then: impl FnOnce(&mut Session, Agent) -> Effect + Send + 'static) -> Effect {
        let folder = self.agents_folder();
        // One confirmation waits at a time: the question whose confirmation this one replaces sends nothing.
        if let Some(replaced) = self.agents_env.pending.take() { (replaced.unsent)(self); }
        self.state.consent = Some(lenz_agent::policy::consent_text(who, &agent, folder.as_deref(), what));
        self.agents_env.pending = Some(Pending { agent, folder, then: Box::new(then), unsent: Box::new(unsent) });
        Effect { repaint: true, ..Effect::default() }
    }

    /// The Agent the project's rules choose for `feature`, reading `agents.toml` (`Err`: why none can run here). Nothing
    /// is sent: callers size their question for it, then ask through [`Self::ask_agent`].
    pub(super) fn choose_agent(&mut self, feature: Feature) -> Result<Agent, String> { self.choose_agent_in(feature).map(|(_, agent)| agent) }

    fn choose_agent_in(&mut self, feature: Feature) -> Result<(Config, Agent), String> {
        let paths = self.agents_env.paths().ok_or(NO_CONFIG_FOLDER)?;
        let (config, _) = setup::load(&paths.agents);
        self.set_active_agent(&config);
        let folder = self.agents_folder();
        let agent = match config.choose(feature, Place { folder: folder.as_deref(), trusted: self.agents_trusted() }) {
            Choice::Ready(agent) => agent.clone(),
            Choice::Unavailable { agent, reason } => return Err(format!("{}: {reason}", agent.id)),
            Choice::Unset => return Err(lenz_agent::policy::NO_AGENT.into()),
        };
        Ok((config, agent))
    }

    /// The computer Agents run on, for reading a stored key on a worker; none without a configuration folder.
    pub(super) fn agents_host(&self) -> Option<Arc<dyn AgentsHost + Send + Sync>> {
        self.agents_env.paths().map(|paths| self.agents_env.host(&paths))
    }

    /// Dismisses a waiting first-send confirmation without sending anything: its command was cancelled or replaced.
    pub(super) fn drop_consent(&mut self) {
        self.agents_env.pending = None;
        self.state.consent = None;
    }

    /// The first-send confirmation's answer. Send remembers the destination for this project (in `agents.toml`) and
    /// runs the held command; Cancel drops it, and nothing is sent.
    pub(super) fn consent_choice(&mut self, choice: ConsentChoice) -> Effect {
        let Some(pending) = self.agents_env.pending.take() else { return Effect::default() };
        self.state.consent = None;
        let repaint = Effect { repaint: true, ..Effect::default() };
        if choice == ConsentChoice::Cancel {
            self.state.messages.push(format!("Nothing was sent to {}", pending.agent.id));
            (pending.unsent)(self);
            return repaint;
        }
        if let Some(folder) = &pending.folder {
            let Some(paths) = self.agents_env.paths() else { return repaint };
            let (config, _) = setup::load(&paths.agents);
            let project = lenz_agent::policy::with_destination(&config, folder, &pending.agent.destination());
            if let Err(why) = lenz_agent::store::set_project(&paths.agents, &project) {
                self.state.messages.push(format!("Nothing was sent: Lenz could not keep your answer in {} ({why})", lenz_agent::config::FILE));
                (pending.unsent)(self);
                return repaint;
            }
            let (config, _) = setup::load(&paths.agents);
            self.set_active_agent(&config);
        }
        let mut effect = (pending.then)(self, pending.agent);
        effect.repaint = true;
        effect
    }

    /// The first-send confirmation's text, while it waits; the same in both adapters.
    pub fn consent_text(&self) -> Option<String> { self.state.consent.clone() }

    /// An AI command as a test would run it, sending nothing: what it sends is recorded for
    /// [`Self::agent_sends_for_test`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn ask_agent_for_test(&mut self, feature: Feature, what: &str) -> Result<(), String> {
        self.ask_agent(feature, what, |_| {}, |s, agent| {
            s.agents_env.sent.push(agent.id);
            Effect { repaint: true, ..Effect::default() }
        }).map(|_| ())
    }

    /// The Agents tests' AI commands sent to, in order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn agent_sends_for_test(&self) -> &[String] { &self.agents_env.sent }
}

/// A computer for tests: the given programs on `PATH`, environment variables and an in-memory secret store, so no
/// test touches the real `PATH`, environment or keyring.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct TestAgentsHost {
    pub programs: Vec<&'static str>,
    pub env: std::collections::HashMap<&'static str, &'static str>,
    pub keys: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

#[cfg(any(test, feature = "test-support"))]
impl AgentsHost for TestAgentsHost {
    fn program(&self, name: &str) -> Option<PathBuf> { self.programs.contains(&name).then(|| PathBuf::from("/usr/bin").join(name)) }
    fn env(&self, name: &str) -> Option<String> { self.env.get(name).map(|v| (*v).to_owned()) }
    fn read_key(&self, agent: &lenz_agent::config::Agent) -> Result<Option<String>, String> {
        Ok(match &agent.key {
            lenz_agent::config::Key::Env(name) => self.env(name),
            lenz_agent::config::Key::None => None,
            _ => self.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&agent.id).cloned(),
        })
    }
    fn write_key(&self, agent: &lenz_agent::config::Agent, key: &str) -> Result<(), String> {
        self.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(agent.id.clone(), key.into());
        Ok(())
    }
    fn forget_key(&self, agent: &lenz_agent::config::Agent) -> Result<(), String> {
        self.keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&agent.id);
        Ok(())
    }
}
