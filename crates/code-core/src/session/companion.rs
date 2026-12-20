//! Claude Code in Lenz's terminal, as the session knows it. One listener per window ([`lenz_agent::companion`]) opens off
//! the UI thread, for the open project or for the first terminal, whichever comes first, and what a `claude` says
//! arrives as a [`Completion`]. It is there while AI Features are on and the project allows Agents elsewhere. Nothing of
//! the project goes out before the user agreed to Claude Code for it, in the confirmation every Agent shares
//! ([`Session::consent_text`]); a `claude` that connects never opens that by itself.
use super::*;
use lenz_agent::companion::{Event, Folders, Listener};
use lenz_agent::config::{Agent, Config, Kind};
use std::ffi::OsString;
use std::sync::{Mutex, OnceLock, PoisonError};

/// The terminal tab Start Claude Code runs in.
pub(super) const TAB: &str = "claude";
const SENDS: &str = "the lines you select, the places you ask about and the errors it finds";
const NOT_YET: &str = "The user has not let Lenz and Claude Code work together in this project yet. Tell them to choose \"Claude\" in Lenz's status bar, then try again.";

#[derive(Default)]
pub(super) struct Companion {
    /// A test's own folders; a test that gives none has no listener.
    folders: Option<Folders>,
    door: Option<Arc<Door>>,
    /// Counts doors: a word that came through one since closed changes nothing.
    doors: u64,
    /// The project the two answers below are for; the outer None: they are for none yet.
    asked_for: Option<Option<u64>>,
    agreed: bool,
    local_only: bool,
    connected: Vec<u64>,
    /// Sessions that answer a prompt.
    working: Vec<String>,
    /// Whether the user was told, for this project, that a Claude wants to connect.
    announced: bool,
}

/// The window's listener, opened by the first thread that needs it.
pub(super) struct Door {
    folders: Folders,
    number: u64,
    tx: async_channel::Sender<Completion>,
    listener: OnceLock<Result<Listener, String>>,
    /// The open folder, and whether the listener's files name it.
    folder: Mutex<(Option<PathBuf>, bool)>,
}

impl Door {
    /// The listener, with the open folder named. Opening it and its files take some milliseconds: never on the UI thread.
    fn listener(&self) -> Result<&Listener, &str> {
        let listener = self.listener.get_or_init(|| {
            let (tx, door) = (self.tx.clone(), self.number);
            Listener::open(&self.folders, move |event| { let _ = tx.send_blocking(Completion::Companion { door, event }); }).map_err(|e| e.to_string())
        }).as_ref().map_err(String::as_str)?;
        let mut folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner);
        // Without the name a `claude` still finds Lenz by its variables.
        if !folder.1 { folder.1 = listener.project(folder.0.as_deref()).is_ok(); }
        Ok(listener)
    }

    /// The variables by which a `claude` in a terminal finds this window.
    pub(super) fn env(&self) -> Vec<(OsString, OsString)> { self.listener().map(Listener::env).unwrap_or_default() }
}

fn claude() -> Agent { Agent::new("claude", Kind::ClaudeCode) }

impl Session {
    /// Keeps the listener's files in these folders, in place of the user's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_claude_folders(&mut self, folders: Folders) { self.companion.folders = Some(folders); }

    /// The variables a terminal started now would have.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claude_env_for_test(&self) -> Vec<(OsString, OsString)> { self.claude_door().map(|door| door.env()).unwrap_or_default() }

    pub(super) fn claude_door(&self) -> Option<Arc<Door>> { self.companion.door.clone() }

    fn claude_folders(&self) -> Option<Folders> {
        if cfg!(any(test, feature = "test-support")) { return self.companion.folders.clone(); }
        Some(lenz_agent::companion::folders())
    }

    /// After every input: opens the listener when there is something to listen for, names another project, and takes it
    /// away when AI Features are turned off or the window closes.
    pub(super) fn companion_watch(&mut self) -> bool {
        if self.closed || self.state.plain() || self.state.hidden(CommandId::StartClaudeCode) { return self.close_door() | (self.companion.asked_for.take().is_some()); }
        let project = self.state.project.as_ref().map(Project::generation);
        if self.companion.asked_for == Some(project) { return false; }
        (self.companion.asked_for, self.companion.agreed, self.companion.announced) = (Some(project), false, false);
        let config = self.agents_config();
        self.companion_config(&config);
        let folder = self.state.project.as_ref().map(|p| p.root().to_owned());
        if let Some(door) = &self.companion.door { *door.folder.lock().unwrap_or_else(PoisonError::into_inner) = (folder, false); }
        self.name_folder();
        self.announce_claude();
        true
    }

    /// What `agents.toml` says of Claude Code in this project takes effect: the answer, and Local Agents Only.
    pub(super) fn companion_config(&mut self, config: &Config) {
        // Not looked at yet: [`Self::companion_watch`] comes first.
        if self.companion.asked_for.is_none() { return; }
        let folder = self.agents_folder();
        let (agent, place) = (claude(), lenz_agent::policy::Place { folder: folder.as_deref(), trusted: self.agents_trusted() });
        self.companion.local_only = config.unavailable(&agent, place).is_some();
        // Outside a project nothing is kept: the answer holds for this window.
        self.companion.agreed = config.agreed(&agent, folder.as_deref()) || (folder.is_none() && self.companion.agreed);
        if self.companion.local_only { self.close_door(); }
        else if self.companion.door.is_none() && let Some(folders) = self.claude_folders() {
            self.companion.doors += 1;
            let folder = self.state.project.as_ref().map(|p| p.root().to_owned());
            self.companion.door = Some(Arc::new(Door { folders, number: self.companion.doors, tx: self.tx.clone(), listener: OnceLock::new(), folder: Mutex::new((folder, false)) }));
            self.name_folder();
        }
    }

    /// Has a worker open the listener, or name the folder that is open now. Without a project the first terminal does.
    fn name_folder(&self) {
        if self.state.project.is_none() && self.companion.connected.is_empty() { return; }
        if let Some(door) = self.claude_door() { self.jobs.submit(Priority::Background, move || { let _ = door.listener(); }); }
    }

    fn close_door(&mut self) -> bool {
        self.companion.connected.clear();
        self.companion.working.clear();
        self.companion.door.take().is_some()
    }

    /// What the status bar says of Claude Code; None while it cannot connect here, and before there is a project for it.
    pub fn claude_status(&self) -> Option<ClaudeStatus> {
        let Companion { door, connected, agreed, working, .. } = &self.companion;
        door.as_ref()?;
        if connected.is_empty() { return self.state.project.is_some().then_some(ClaudeStatus::NotConnected); }
        Some(if !agreed { ClaudeStatus::Asks } else if working.is_empty() { ClaudeStatus::Ready } else { ClaudeStatus::Working })
    }

    /// What a click on the status bar's Claude does: the question, a start, or the terminal it is in.
    pub fn claude_click(&self) -> Option<CommandId> {
        Some(match self.claude_status()? {
            ClaudeStatus::Asks => CommandId::ConnectClaudeCode,
            ClaudeStatus::NotConnected => CommandId::StartClaudeCode,
            ClaudeStatus::Ready | ClaudeStatus::Working if self.claude_tab().is_some() => CommandId::StartClaudeCode,
            ClaudeStatus::Ready | ClaudeStatus::Working => CommandId::FocusTerminal,
        })
    }

    pub(super) fn companion_disabled(&self, id: CommandId) -> Option<&'static str> {
        if self.companion.local_only { return Some(lenz_agent::policy::LOCAL_ONLY); }
        if id == CommandId::StartClaudeCode { return None; }
        match self.claude_status() {
            Some(ClaudeStatus::Asks) => None,
            Some(ClaudeStatus::Ready | ClaudeStatus::Working) => Some("Claude Code is connected"),
            Some(ClaudeStatus::NotConnected) | None => Some("Claude Code is not connected: start it first"),
        }
    }

    /// The running terminal tab that Start Claude Code made.
    fn claude_tab(&self) -> Option<crate::terminal::Id> {
        self.state.terminal.tabs().iter().find(|t| t.reuse() == Some(TAB) && (t.running() || t.starting())).map(|t| t.id())
    }

    pub(super) fn connect_claude(&mut self) -> Effect {
        if self.disabled(CommandId::ConnectClaudeCode).is_some() { return Effect::default(); }
        self.ask_for_claude(|s| s.notice("Claude Code is connected"))
    }

    pub(super) fn start_claude(&mut self) -> Effect {
        if self.disabled(CommandId::StartClaudeCode).is_some() { return Effect::default(); }
        if self.companion.agreed { return self.run_claude(); }
        self.ask_for_claude(Session::run_claude)
    }

    fn ask_for_claude(&mut self, then: impl FnOnce(&mut Session) -> Effect + Send + 'static) -> Effect {
        self.ask_consent("Lenz Code", claude(), SENDS, |_| {}, move |s, _| { s.companion.agreed = true; then(s) })
    }

    /// Runs the user's `claude` in a terminal tab of its own, or goes to the one that runs.
    fn run_claude(&mut self) -> Effect {
        if let Some(id) = self.claude_tab() { return self.terminal_command(crate::terminal::Command::Activate(id)); }
        let config = self.agents_config();
        let set = config.agents.iter().filter(|a| a.kind == Kind::ClaudeCode).find_map(Agent::program);
        let Some(program) = self.agents_host().and_then(|host| host.program(set.unwrap_or("claude"))) else {
            return self.notice("Claude Code was not found. Install it, or start it in a terminal of Lenz");
        };
        let cwd = self.state.project.as_ref().map(|p| p.root().to_owned()).or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("/"));
        match self.run_in_terminal(crate::terminal::Program { program: program.into(), args: Vec::new(), env: Vec::new(), cwd, label: "Claude Code".into() }, TAB) {
            Ok((_, effect)) => effect,
            Err(why) => self.notice(why),
        }
    }

    fn notice(&mut self, text: impl Into<String>) -> Effect {
        self.state.messages.push(text.into());
        Effect { repaint: true, ..Effect::default() }
    }

    /// Says once for a project that a Claude waits for the user's answer.
    fn announce_claude(&mut self) {
        if self.claude_status() != Some(ClaudeStatus::Asks) || std::mem::replace(&mut self.companion.announced, true) { return; }
        self.notice("Claude Code wants to connect: choose it in the status bar");
    }

    pub(super) fn companion_event(&mut self, door: u64, event: Event) -> Effect {
        if self.companion.door.as_ref().is_none_or(|d| d.number != door) { return Effect::default(); }
        let before = self.claude_status();
        match event {
            Event::Connected { id, .. } => if !self.companion.connected.contains(&id) {
                self.companion.connected.push(id);
                self.announce_claude();
            },
            // shortcut: no report names its connection, so a second Claude that still works shows as ready until its
            // next prompt; join them once Claude Code says which session a connection has.
            Event::Gone(id) => { self.companion.connected.retain(|c| *c != id); self.companion.working.clear(); }
            Event::Working(session) => if !self.companion.working.contains(&session) { self.companion.working.push(session); },
            Event::Rested(session) => self.companion.working.retain(|s| *s != session),
            Event::Show(_, reply) if !self.companion.agreed => reply.send(Err(NOT_YET.into())),
            // Unanswered, Claude goes on as if Lenz had nothing to say.
            Event::Show(..) | Event::Prompt(_) | Event::Problems(..) => {}
        }
        Effect { repaint: self.claude_status() != before, ..Effect::default() }
    }
}
