//! The AI Agents dialog's orchestration. [`lenz_agent::setup::Setup`] is the dialog: its pages, fields, validation
//! and file writes. The session opens it on a user command (never at startup), runs its Tests, model lists and
//! looks for local servers on their own thread, drops results the dialog no longer waits for, and keeps the status
//! bar's Agent.
use super::*;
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
}

impl Env {
    /// The user's folders and this computer, resolved when the dialog first needs them.
    pub(super) fn user() -> Env { Env { paths: None, host: None, cancel: Cancel::default(), opened: 0 } }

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
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_agents_env(&mut self, paths: AgentsPaths, host: Arc<dyn AgentsHost + Send + Sync>) {
        self.agents_env.paths = Some(paths);
        self.agents_env.host = Some(host);
    }

    /// The real project folder the dialog and the status bar's Agent are for.
    fn agents_folder(&self) -> Option<PathBuf> { self.state.project.as_ref().map(|p| lenz_agent::policy::real_folder(p.root())) }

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
        let dialog = Setup::open(paths, folder.as_deref(), &*host);
        self.state.active_agent = Some(Active::of(dialog.config(), folder.as_deref()));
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
        let folder = self.agents_folder();
        let Some(dialog) = self.state.agents.as_mut() else { return Effect::default() };
        let effect = dialog.command(command, &*host);
        self.state.active_agent = Some(Active::of(dialog.config(), folder.as_deref()));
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
        let folder = self.agents_folder();
        let Some(dialog) = self.state.agents.as_mut() else { return Effect::default() };
        dialog.finished(done);
        self.state.active_agent = Some(Active::of(dialog.config(), folder.as_deref()));
        Effect { repaint: true, ..Effect::default() }
    }

    /// Reload Agents: reads `agents.toml` again, in the open dialog too, and says what it found.
    pub(super) fn reload_agents(&mut self) -> Effect {
        if self.disabled(CommandId::ReloadAgents).is_some() { return Effect::default(); }
        let Some(paths) = self.agents_env.paths() else { return Effect::default() };
        let folder = self.agents_folder();
        let (config, notice) = match self.state.agents.as_mut() {
            Some(dialog) => {
                dialog.reload(&*self.agents_env.host(&paths));
                (dialog.config().clone(), dialog.notice().cloned())
            }
            None => setup::load(&paths.agents),
        };
        self.state.active_agent = Some(Active::of(&config, folder.as_deref()));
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
