//! Claude Code and pi in Lenz's terminal, as the session knows them. One listener per window ([`lenz_agent::companion`])
//! opens off the UI thread, for the open project or for the first terminal, whichever comes first, and what an agent says
//! arrives as a [`Completion`]. AI Features on is the permission, in every project and trusted or not, for Lenz runs
//! nothing of the folder for it: an agent that connects is told what the user selects, the places they ask about, the
//! errors and which files have unsaved edits. With them off there is no listener, file or variable.
use super::*;
use crate::agent::canvas::{one_row, CanvasView, Drawn};
use crate::semantics::diagnostics::{FileDiagnostics, Severity};
use crate::text::TextSnapshot;
use crate::host::AgentWord;
use lenz_agent::companion::{Agent, Event, FileProblems, Folders, Listener, Note, Offer, Problem, Reply};
use lenz_agent::canvas;
use std::ffi::OsString;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Which agent a tab was made for, by the key it is used again for. It stays an agent's tab wherever it stands.
fn agent_key(agent: Agent) -> &'static str { match agent { Agent::Claude => "agent: claude", Agent::Pi => "agent: pi" } }
pub(super) fn agent_of(key: &str) -> Option<Agent> { Agent::ALL.into_iter().find(|agent| agent_key(*agent) == key) }
/// The command that starts it.
fn start_of(id: CommandId) -> Option<Agent> { match id { CommandId::StartClaudeCode => Some(Agent::Claude), CommandId::StartPi => Some(Agent::Pi), _ => None } }

const NO_PROJECT_FILE: &str = "Open a file of the project";
const OFF: &str = "The user turned AI Features off in Lenz, so this is not shown. Go on in the terminal.";
const NO_FOLDER: &str = "No project folder is open in Lenz, so there is nothing to show. Go on in the terminal.";
const ANOTHER: &str = "The user opened another project in Lenz, so this is not shown. Go on in the terminal.";
const NOT_CONNECTED: &str = "No agent is connected: choose Start Claude Code or Start pi";
/// The longest model name a tab shows, in columns.
const MODEL: usize = 28;
/// How long what was found on the PATH holds.
const FOUND: Duration = Duration::from_secs(5);
/// A longer selection goes out as its lines only: the agent reads them in the file.
const TEXT: usize = 64 * 1024;
/// How long a question about a file's errors waits for those of its newest text, a little less than its asker does.
const ERRORS: Duration = Duration::from_millis(900);
/// Files with unsaved edits that are named with a prompt.
const NAMED: usize = 20;

#[derive(Default)]
pub(super) struct Companion {
    /// A test's own folders; a test that gives none has no listener.
    folders: Option<Folders>,
    /// A test's own programs in place of the user's, in the order of [`Agent::ALL`].
    programs: [Option<PathBuf>; 2],
    /// The agents that are not on the PATH, and when a worker was sent to look.
    missing: [bool; 2],
    looked: Option<Instant>,
    door: Option<Arc<Door>>,
    /// Counts doors: a word that came through one since closed changes nothing.
    doors: u64,
    /// The project the listener is for, which may be none; the outer None: it was not looked at yet.
    project: Option<Option<u64>>,
    /// The one in the terminal tab used last is at the end.
    connected: Vec<Connected>,
    /// The selection they heard of.
    told: Option<Told>,
    waiting: Vec<Waiting>,
    /// Sessions that answer a prompt.
    working: Vec<(Agent, String)>,
    /// What agents said to a host that has not collected it yet.
    words: Mutex<Vec<AgentWord>>,
    /// Who drew what the user has yet to see.
    showed: Option<Agent>,
}

struct Connected {
    id: u64,
    agent: Agent,
    /// The terminal tab it runs in; none for one outside Lenz.
    tab: Option<crate::terminal::Id>,
}

struct Told { tab: TabId, text: crate::text::SnapshotKey, range: std::ops::Range<usize>, file: PathBuf }

/// A question about the errors of an open file, whose newest text may still be on its way from the disk.
struct Waiting { tab: TabId, disk: Option<Stamp>, until: Instant, file: PathBuf, reply: Reply<Vec<FileProblems>> }

/// The window's listener, opened by the first thread that needs it.
pub(super) struct Door {
    folders: Folders,
    offer: Offer,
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
            Listener::open(&self.folders, self.offer.clone(), move |event| {
                let disk = match &event { Event::Problems(Some(file), _) => Stamp::of(file), _ => None };
                let _ = tx.send_blocking(Completion::Companion { door, event: Some(event), disk });
            }).map_err(|e| e.to_string())
        }).as_ref().map_err(String::as_str)?;
        let mut folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner);
        // Without the name a `claude` still finds Lenz by its variables.
        if !folder.1 { folder.1 = listener.project(folder.0.as_deref()).is_ok(); }
        Ok(listener)
    }

    /// The variables by which an agent in a terminal finds this window.
    pub(super) fn env(&self) -> Vec<(OsString, OsString)> { self.listener().map(Listener::env).unwrap_or_default() }

    /// What Lenz starts it with: pi knows Lenz by an extension only, whose file is another one after AI Features were off.
    pub(super) fn args(&self, agent: Agent) -> Vec<OsString> {
        match (agent, self.listener()) { (Agent::Pi, Ok(listener)) => vec!["-e".into(), listener.extension().into()], _ => Vec::new() }
    }
}

/// A place in a text as editors tell it: the line and the UTF-16 column, from 0.
fn point(text: &TextSnapshot, byte: usize) -> (u32, u32) {
    let (byte, line) = (text.floor_char_boundary(byte), text.line_of(byte));
    let units = |byte| text.byte_to_utf16(byte).unwrap_or_default();
    (line as u32, (units(byte) - units(text.line_range(line).map_or(byte, |r| r.start))) as u32)
}

pub(super) fn said_unsaved(mut names: Vec<String>) -> String {
    if names.is_empty() { return String::new(); }
    let more = names.len().saturating_sub(NAMED);
    names.truncate(NAMED);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("These files have unsaved edits in Lenz, so the saved text you read differs from what the user sees: {}{more}.", names.join(", "))
}

/// The user's program of an agent.
fn found(agent: Agent) -> Option<PathBuf> { crate::semantics::provider::find_executable(Path::new(agent.program()), None) }

impl Session {
    /// Turns AI Features on, with the listener's files in these folders in place of the user's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_claude_folders(&mut self, folders: Folders) { (self.companion.folders, self.state.settings.ai_features) = (Some(folders), true); }

    /// Start Claude Code runs this program; a test that gives none finds none.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_claude_program(&mut self, program: PathBuf) { self.companion.programs[0] = Some(program); }

    /// The same for Start pi.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pi_program(&mut self, program: PathBuf) { self.companion.programs[1] = Some(program); }

    /// The variables a terminal started now would have.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claude_env_for_test(&self) -> Vec<(OsString, OsString)> { self.claude_door().map(|door| door.env()).unwrap_or_default() }

    /// Each agent that is connected, and its terminal tab.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claudes_for_test(&self) -> Vec<(u64, Option<crate::terminal::Id>)> { self.companion.connected.iter().map(|c| (c.id, c.tab)).collect() }

    /// Whether a selection is kept as told.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claude_told_for_test(&self) -> bool { self.companion.told.is_some() }

    /// Turns the AI Features setting on or off and saves it. On is the permission, so the message says who hears what;
    /// off takes away what it showed, and [`Self::companion_watch`] closes the connection.
    pub(super) fn set_ai_features(&mut self, on: bool) -> Effect {
        if self.state.settings.ai_features == on || self.disabled(CommandId::AiFeatures).is_some() { return Effect::default(); }
        if !on { self.forget_canvases(); }
        self.state.settings.ai_features = on;
        self.save_settings();
        let on_here = self.state.host.as_ref().and_then(|h| h.agents.as_ref()).map(|agents| agents.notice);
        self.notice(if let Some(notice) = on_here.filter(|_| on) { notice } else if on { "AI Features are on: Claude Code in Lenz's terminal, and pi when Lenz starts it, hear what you select, the errors and which files have unsaved edits. Either may send it to a model in the cloud" } else { "AI Features are off: Claude Code and pi hear nothing from Lenz" })
    }

    pub(super) fn claude_door(&self) -> Option<Arc<Door>> { self.companion.door.clone() }

    fn claude_folders(&self) -> Option<Folders> {
        if cfg!(any(test, feature = "test-support")) { return self.companion.folders.clone(); }
        Some(lenz_agent::companion::folders())
    }

    /// After every input: what an agent wants to know of it.
    pub(super) fn companion_watch(&mut self) -> bool {
        let changed = self.watch_door();
        self.look_for_agents();
        if self.companion.connected.is_empty() { self.companion.told = None; return changed; }
        let front = self.state.terminal.active_id();
        if let Some(at) = self.companion.connected.iter().position(|c| c.tab.is_some() && c.tab == front) { self.companion.connected[at..].rotate_left(1); }
        self.tell_selection();
        self.answer_waiting();
        changed
    }

    /// Opens the listener when there is something to listen for, names another project, and takes it away when AI
    /// Features are turned off or the window closes.
    fn watch_door(&mut self) -> bool {
        let none_here = self.state.host.as_ref().is_some_and(|h| h.plain && !h.has_agents());
        if self.closed || none_here || self.state.hidden(CommandId::StartClaudeCode) { return self.close_door() | self.companion.project.take().is_some() | self.state.terminal.join(); }
        let project = self.state.project.as_ref().map(Project::generation);
        if self.companion.project == Some(project) { return false; }
        self.companion.project = Some(project);
        let folder = self.state.project.as_ref().map(|p| p.root().to_owned());
        if let Some(door) = &self.companion.door { *door.folder.lock().unwrap_or_else(PoisonError::into_inner) = (folder, false); }
        else if let Some(folders) = self.claude_folders() {
            self.companion.doors += 1;
            let offer = self.state.host.as_ref().and_then(|h| h.agents.as_ref()).map_or_else(Offer::lenz_code, |agents| agents.offer.clone());
            self.companion.door = Some(Arc::new(Door { folders, offer, number: self.companion.doors, tx: self.tx.clone(), listener: OnceLock::new(), folder: Mutex::new((folder, false)) }));
        }
        self.name_folder();
        true
    }

    /// Has a worker open the listener, or name the folder that is open now. Without a project the first terminal does.
    fn name_folder(&self) {
        if self.state.project.is_none() && self.companion.connected.is_empty() { return; }
        if let Some(door) = self.claude_door() { self.jobs.submit(Priority::Background, move || { let _ = door.listener(); }); }
    }

    /// The host is another one: what the listener offered is out of date.
    pub(super) fn reopen_door(&mut self) {
        self.close_door();
        self.companion.project = None;
    }

    /// Whether an agent is connected.
    pub fn agent_connected(&self) -> bool { !self.companion.connected.is_empty() }

    /// What agents said to the host since it asked last; a word of one it has no more is among them.
    pub fn agent_words(&self) -> Vec<AgentWord> { std::mem::take(&mut *self.companion.words.lock().unwrap_or_else(PoisonError::into_inner)) }

    /// Keeps a word for the host, which looks after every change of the session; nothing without a host with agents.
    fn tell_host(&mut self, word: AgentWord) { self.companion.words.get_mut().unwrap_or_else(PoisonError::into_inner).push(word); }

    /// The host whose tools the agents use.
    fn hosted(&self) -> bool { self.state.host.as_ref().is_some_and(|h| h.agents.is_some()) }

    fn close_door(&mut self) -> bool {
        for Connected { tab, agent, .. } in std::mem::take(&mut self.companion.connected) {
            self.name_model(tab, None);
            if self.hosted() { self.tell_host(AgentWord::Gone(agent)); }
        }
        self.companion.working.clear();
        self.companion.waiting.clear();
        self.companion.door.take().is_some()
    }

    /// What the status bar says of the agent used last; None while none can connect here, and before there is a project for one.
    pub fn claude_status(&self) -> Option<ClaudeStatus> {
        let Companion { door, connected, working, showed, .. } = &self.companion;
        door.as_ref()?;
        let Some(last) = connected.last() else { return self.state.project.is_some().then_some(ClaudeStatus::NotConnected) };
        // shortcut: Claude Code's reports do not name their connection, so with two of them the work of either shows; tell
        // them apart once it says which session a connection has.
        let busy = working.iter().any(|(agent, session)| *agent == last.agent && (*agent == Agent::Claude || *session == last.id.to_string()));
        if busy { return Some(ClaudeStatus::Working(last.agent.name())); }
        let who = showed.unwrap_or(last.agent).name();
        Some(match self.state.arrived() {
            None => ClaudeStatus::Ready(last.agent.name()),
            // With another canvas in front, Show in Files means that one.
            Some(of) if self.to_files() == Ok(of.clone()) && !self.state.canvas_view(&of).is_some_and(CanvasView::seen_whole) => ClaudeStatus::NewWalkthrough(who),
            Some(_) => ClaudeStatus::NewCanvas(who),
        })
    }

    /// The button of a note that asks the agent used last about it.
    pub(super) fn ask_label(&self) -> &'static str {
        match self.companion.connected.last().map(|last| last.agent) {
            None => CommandId::AskClaudeAboutThis.label(),
            Some(Agent::Claude) => "Ask Claude About This",
            Some(Agent::Pi) => "Ask pi About This",
        }
    }

    /// What a click on the status bar's agent does: what it showed, or the terminal it is in, or else the agents' panel.
    pub fn claude_click(&self) -> Option<CommandId> {
        Some(match self.claude_status()? {
            ClaudeStatus::NewWalkthrough(_) => CommandId::ShowInFiles,
            ClaudeStatus::NewCanvas(_) => CommandId::GoToCanvas,
            ClaudeStatus::NotConnected | ClaudeStatus::Ready(_) | ClaudeStatus::Working(_) => CommandId::FocusAgent,
        })
    }

    pub(super) fn companion_disabled(&self, id: CommandId) -> Option<&'static str> {
        match id {
            CommandId::StartClaudeCode if self.missing(Agent::Claude) => Some("Claude Code was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json"),
            CommandId::StartPi if self.missing(Agent::Pi) => Some("pi was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json"),
            CommandId::StartAgent if Agent::ALL.into_iter().all(|agent| self.missing(agent)) => Some("Neither Claude Code nor pi was found. Install one, or quit Lenz and add its folder to \"path\" in settings.json"),
            CommandId::AskClaudeAboutThis | CommandId::AskClaudeAboutEntry if self.companion.connected.is_empty() => Some(NOT_CONNECTED),
            CommandId::AskClaudeAboutThis | CommandId::AskClaudeAboutEntry => self.claude_place(id == CommandId::AskClaudeAboutEntry).err(),
            _ => None,
        }
    }

    /// The terminal tab of the agent used last, which may be a shell's the user typed `claude` in.
    pub(super) fn agent_used_last(&self) -> Option<crate::terminal::Id> {
        self.companion.connected.iter().rev().filter_map(|c| c.tab).find(|id| self.state.terminal.tabs().iter().any(|t| t.id() == *id && t.running()))
    }

    fn missing(&self, agent: Agent) -> bool {
        if cfg!(any(test, feature = "test-support")) { return self.companion.programs[agent as usize].is_none(); }
        self.companion.missing[agent as usize]
    }

    /// Has a worker look which agents are installed, now and then, so that one installed meanwhile can be started.
    fn look_for_agents(&mut self) {
        if cfg!(any(test, feature = "test-support")) || self.companion.door.is_none() || self.companion.looked.is_some_and(|at| at.elapsed() < FOUND) { return; }
        self.companion.looked = Some(Instant::now());
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Background, move || { let _ = tx.send_blocking(Completion::AgentsMissing(Agent::ALL.map(|agent| found(agent).is_none()))); });
    }

    pub(super) fn agents_missing(&mut self, missing: [bool; 2]) -> Effect {
        Effect { repaint: std::mem::replace(&mut self.companion.missing, missing) != missing, ..Effect::default() }
    }

    /// Runs the user's agent in a tab of its own in the agents' panel; in a test only the one it gave.
    pub(super) fn start_agent(&mut self, id: CommandId) -> Effect {
        let Some(agent) = start_of(id) else { return Effect::default() };
        if let Some(why) = self.disabled(id) { return self.notice(why); }
        let program = if cfg!(any(test, feature = "test-support")) { self.companion.programs[agent as usize].clone() } else { found(agent) };
        let Some(program) = program else {
            self.companion.missing[agent as usize] = true;
            let why = self.companion_disabled(id).unwrap_or_default();
            return self.notice(why);
        };
        let cwd = self.state.host_place.clone().or_else(|| self.state.project.as_ref().map(|p| p.root().to_owned())).or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("/"));
        self.run_agent(crate::terminal::Program { program: program.into(), args: Vec::new(), env: Vec::new(), cwd, label: agent.title().into(), tap: None }, agent_key(agent))
    }

    fn notice(&mut self, text: impl Into<String>) -> Effect {
        self.state.messages.push(text.into());
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn companion_event(&mut self, door: u64, event: Option<Event>, disk: Option<Stamp>) -> Effect {
        if self.companion.door.as_ref().is_none_or(|d| d.number != door) { return Effect::default(); }
        // Time is up for a question; [`Self::companion_watch`] sees to it.
        let Some(event) = event else { return Effect::default() };
        let before = self.claude_status();
        match event {
            Event::Connected { id, agent, pid } => {
                let tab = pid.and_then(|pid| self.terminals.holding(pid));
                match self.companion.connected.iter_mut().find(|c| c.id == id) {
                    Some(known) => known.tab = known.tab.or(tab),
                    None => {
                        self.companion.connected.push(Connected { id, agent, tab });
                        // The newcomer hears the selection too.
                        self.companion.told = None;
                    }
                }
            }
            Event::Gone(id) => {
                let Some(at) = self.companion.connected.iter().position(|c| c.id == id) else { return Effect::default() };
                let Connected { agent, tab, .. } = self.companion.connected.remove(at);
                // shortcut: a second Claude that still works shows as ready until its next prompt, for the same reason as above.
                self.companion.working.retain(|(by, session)| *by != agent || agent == Agent::Pi && *session != id.to_string());
                if self.hosted() && !self.companion.connected.iter().any(|c| c.agent == agent) { self.tell_host(AgentWord::Gone(agent)); }
                if self.name_model(tab, None) { return Effect { repaint: true, ..Effect::default() }; }
            }
            Event::Model { id, name, provider, local } => {
                let Some(Connected { agent, tab, .. }) = self.companion.connected.iter().find(|c| c.id == id) else { return Effect::default() };
                let (who, tab, shown) = (agent.name(), *tab, |text: &str| crate::chrome::ellipsize(&one_row(text), MODEL));
                let name = shown(&name);
                let place = if local { "on this machine".into() } else { format!("from {}", shown(&provider)) };
                self.name_model(tab, Some(name.clone()));
                return self.notice(format!("{who} uses {name} {place}"));
            }
            Event::Working(agent, session) => if !self.companion.working.contains(&(agent, session.clone())) { self.companion.working.push((agent, session)); },
            Event::Rested(agent, session) => {
                self.companion.working.retain(|(by, of)| *by != agent || *of != session);
                // Another session of the same agent may be in the middle of a question.
                if self.hosted() && !self.companion.working.iter().any(|(by, _)| *by == agent) { self.tell_host(AgentWord::Rested(agent)); }
            }
            Event::Call { agent, tool, given, reply } if self.hosted() => self.tell_host(AgentWord::Call { agent, tool, given, reply }),
            Event::Call { agent, given, reply, .. } => self.read_drawing(agent, given, reply),
            Event::Prompt(agent, reply) => {
                let unsaved = self.unsaved();
                if self.hosted() { self.tell_host(AgentWord::Prompt { agent, unsaved, reply }); } else { reply.send(unsaved); }
            }
            Event::Problems(None, reply) => reply.send(self.all_problems()),
            Event::Problems(Some(file), reply) => self.claude_problems(file, disk, reply),
        }
        // A host looks after a change only: a word that waits for it is one.
        let told = !self.companion.words.get_mut().unwrap_or_else(PoisonError::into_inner).is_empty();
        Effect { repaint: told || self.claude_status() != before, ..Effect::default() }
    }

    /// Puts the model of the agent in `tab` into its title, or takes it out.
    fn name_model(&mut self, tab: Option<crate::terminal::Id>, model: Option<String>) -> bool {
        let Some(tab) = self.state.terminal.tabs.iter_mut().find(|t| Some(t.id) == tab) else { return false };
        std::mem::replace(&mut tab.model, model.clone()) != model
    }

    /// Has a worker read what an agent wants to show: its places in the saved files, which are all it knows, and then what
    /// became of them in the editor.
    fn read_drawing(&self, by: Agent, drawing: serde_json::Value, reply: Reply<Result<String, String>>) {
        let Some((project, mut code)) = self.state.project.as_ref().map(Project::generation).zip(self.agent_workspace()) else { return reply.send(Err(NO_FOLDER.into())) };
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Visible, move || {
            let drawn = code.saved(|saved| canvas::check(&drawing.to_string(), saved, saved).map(|drawing| {
                let doubts = drawing.canvas.doubts(&drawing.canvas.checked(saved, saved), saved, saved);
                (drawing, doubts)
            })).and_then(|(drawing, doubts)| Ok((Drawn::take(drawing, &code, &code).map_err(canvas::Refusal::one)?, doubts)));
            match drawn {
                Ok((drawn, doubts)) => { let _ = tx.send_blocking(Completion::Shown { project, by, said: drawn.shown(&doubts), drawn: Box::new(drawn), reply }); }
                Err(refusal) => reply.send(Err(refusal.to_string())),
            }
        });
    }

    /// Keeps what an agent shows, and says so. While the user is in the terminal its first step opens, or the canvas itself when
    /// it shows what is planned, which is in no file, or is a map. One who is in the editor keeps their place.
    pub(super) fn claude_shows(&mut self, project: u64, by: Agent, drawn: Drawn, said: String, reply: Reply<Result<String, String>>) -> Effect {
        if self.state.project.as_ref().map(Project::generation) != Some(project) { reply.send(Err(ANOTHER.into())); return Effect::default(); }
        if self.companion.door.is_none() { reply.send(Err(OFF.into())); return Effect::default(); }
        reply.send(Ok(said));
        let news = format!("{} shows \"{}\": {}", by.name(), one_row(&drawn.view.canvas().title), drawn.steps());
        let id = drawn.id.clone();
        self.drop_value();
        self.state.keep_drawn(drawn);
        // Edits since the worker read the files count when it opens.
        if self.state.canvas_tab(&id).is_some() { self.open_canvas(id.clone(), false); }
        let walks = self.state.walk.as_ref().is_some_and(|w| w.of == id);
        let view = self.state.canvas_view(&id);
        let (plan, whole) = (view.is_some_and(|v| !v.states().is_empty()), view.is_some_and(CanvasView::seen_whole));
        let seen = walks && !plan || (0..2).any(|pane| self.state.shown(pane).and_then(Tab::canvas_id) == Some(&id));
        if !seen { (self.state.arrived, self.companion.showed) = (Some(id.clone()), Some(by)); }
        if self.state.terminal.focused() && whole && !seen {
            if walks { self.state.walk = None; }
            self.open_canvas(id, true);
        }
        else if self.state.terminal.focused() && (walks || !seen) { let pane = self.walk_pane(); self.start_walk(id, pane); }
        else if walks { self.canvas_check(&id, &|_| true, &mut None); }
        self.notice(news)
    }

    fn tell_claude(&self, to: Option<u64>, note: Note) {
        if let Some(Ok(listener)) = self.companion.door.as_ref().and_then(|door| door.listener.get()) { listener.tell(to, note); }
    }

    /// Tells every agent what is selected in a file of the project, once, and once that nothing is any more.
    fn tell_selection(&mut self) {
        let view = self.state.active().filter(|tab| tab.is_file() && (self.hosted() || self.state.project.as_ref().is_some_and(|project| tab.source().starts_with(project.root()))))
            .and_then(|tab| self.state.view(tab.id())).filter(|view| !view.snapshot().source_meta().is_binary());
        let selected = view.as_ref().and_then(|view| Some((view.tab(), view.snapshot(), view.tab().selection()?.range()))).filter(|(.., range)| !range.is_empty());
        let Some((tab, text, range)) = selected else {
            self.untell_selection();
            return;
        };
        if self.companion.told.as_ref().is_some_and(|told| told.tab == tab.id() && told.text == text.key() && told.range == range) { return; }
        let (file, words) = (tab.source().to_owned(), if range.len() <= TEXT { text.copy_range(range.clone()) } else { None });
        let told = Told { tab: tab.id(), text: text.key(), range: range.clone(), file: file.clone() };
        self.tell_claude(None, Note::Selected { file, text: words.unwrap_or_default(), start: point(text, range.start), end: point(text, range.end) });
        self.companion.told = Some(told);
    }

    /// Says that nothing is selected any more, to an agent that was told of a selection.
    fn untell_selection(&mut self) {
        if let Some(told) = self.companion.told.take() { self.tell_claude(None, Note::Selected { file: told.file, text: String::new(), start: (0, 0), end: (0, 0) }); }
    }

    /// What Ask Agent is about: the explorer's entry, from the terminal the Walkthrough's step, the step the canvas in front
    /// is on, the selected lines, or the caret's line.
    fn claude_place(&self, entry: bool) -> Result<Note, &'static str> {
        if entry { return Ok(Note::Mentioned { file: self.explorer_paths().into_iter().next().ok_or("Highlight a file or folder in the explorer")?, lines: None }); }
        if let Some(view) = self.state.walk_view().filter(|_| self.state.terminal.focused()) { return self.step_place(view); }
        let (project, tab) = self.state.project.as_ref().zip(self.state.active()).ok_or(NO_PROJECT_FILE)?;
        if tab.is_canvas() { return self.step_place(self.state.canvas_of(tab.id()).ok_or("Nothing is drawn here yet")?); }
        let view = self.state.view(tab.id()).filter(|view| tab.is_file() && tab.source().starts_with(project.root()) && !view.snapshot().source_meta().is_binary()).ok_or(NO_PROJECT_FILE)?;
        let (first, last) = tab.selection().map_or((tab.top_line(), tab.top_line()), |at| if at.range().is_empty() { let line = view.snapshot().line_of(at.head); (line, line) } else { view.snapshot().lines_of(at.range()) });
        Ok(Note::Mentioned { file: tab.source().to_owned(), lines: Some((first as u32, last as u32)) })
    }

    /// The lines of the step a canvas is on.
    fn step_place(&self, canvas: &CanvasView) -> Result<Note, &'static str> {
        let project = self.state.project.as_ref().ok_or(NO_PROJECT_FILE)?;
        let (file, first, last) = canvas.place(canvas.at()).ok_or_else(|| canvas.code_off(canvas.at()).unwrap_or("This stop has no code"))?;
        Ok(Note::Mentioned { file: project.root().join(file), lines: Some((first.saturating_sub(1), last.saturating_sub(1))) })
    }

    /// The button on a note of the Walkthrough ([`Self::ask_label`]).
    pub(super) fn ask_claude_step(&mut self) -> Effect {
        if self.companion.connected.is_empty() { return self.notice(NOT_CONNECTED); }
        let place = self.state.walk_view().map_or(Err("No Walkthrough is open"), |view| self.step_place(view));
        self.ask_about(place)
    }

    pub(super) fn ask_claude(&mut self, entry: bool) -> Effect {
        if let Some(why) = self.disabled(if entry { CommandId::AskClaudeAboutEntry } else { CommandId::AskClaudeAboutThis }) { return self.notice(why); }
        if entry {
            let places = self.explorer_paths().into_iter().map(|file| Note::Mentioned { file, lines: None }).collect();
            return self.point_claude(places);
        }
        let place = self.claude_place(entry);
        self.ask_about(place)
    }

    fn ask_about(&mut self, place: Result<Note, &'static str>) -> Effect {
        match place {
            Ok(place) => self.point_claude(vec![place]),
            Err(why) => self.notice(why),
        }
    }

    /// The host's Ask Agent, whose panes Lenz Code does not know.
    pub(super) fn point_agent(&mut self, place: Option<(PathBuf, (u32, u32))>) -> Effect {
        self.point_claude(place.into_iter().map(|(file, lines)| Note::Mentioned { file, lines: Some(lines) }).collect())
    }

    /// Puts places into the prompt of the agent used last, and the user where that prompt is.
    fn point_claude(&mut self, places: Vec<Note>) -> Effect {
        let Some((id, agent, tab)) = self.companion.connected.last().map(|c| (c.id, c.agent, c.tab)) else { return self.notice(NOT_CONNECTED) };
        for place in places { self.tell_claude(Some(id), place); }
        match tab {
            Some(tab) => self.terminal_command(crate::terminal::Command::Activate(tab)),
            None => self.notice(format!("{} has it in its prompt", agent.title())),
        }
    }

    /// What an agent is told with a prompt: the files whose text on the disk is not what the user sees.
    fn unsaved(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        for tab in self.state.tabs().iter().filter(|t| t.is_file() && self.state.tab_dirty(t.id())) {
            let Some(name) = self.state.project_file_of(tab.id()) else { continue };
            let name = lenz_content::display::field_text(&name).into_owned();
            if !names.contains(&name) { names.push(name); }
        }
        said_unsaved(names)
    }

    fn claude_problems(&mut self, file: PathBuf, disk: Option<Stamp>, reply: Reply<Vec<FileProblems>>) {
        // A folder opened through a link has two names.
        let inside = self.state.project.as_ref().and_then(|p| {
            let rest = file.strip_prefix(p.root()).or_else(|_| file.strip_prefix(self.project_real.as_deref().unwrap_or(p.root()))).ok()?;
            Some(p.root().join(rest))
        });
        let Some(path) = inside else { return };
        let Some((tab, seen)) = self.state.tabs().iter().find(|t| t.is_file() && t.loaded && t.source() == path).map(|t| (t.id(), t.stamp)) else {
            return reply.send(vec![FileProblems { file, problems: self.problems_in(&path) }]);
        };
        if seen != disk { self.refresh(tab); }
        self.companion.waiting.push(Waiting { tab, disk, until: Instant::now() + ERRORS, file, reply });
        self.answer_waiting();
        let Some(door) = self.companion.door.as_ref().filter(|_| !self.companion.waiting.is_empty()).map(|door| door.number) else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(ERRORS);
            let _ = tx.send_blocking(Completion::Companion { door, event: None, disk: None });
        });
    }

    /// Answers the questions about errors whose file is up to date, and those that have waited long enough.
    fn answer_waiting(&mut self) {
        let now = Instant::now();
        while let Some(at) = self.companion.waiting.iter().position(|w| w.until <= now || self.checked(w.tab, w.disk)) {
            let Waiting { tab, file, reply, .. } = self.companion.waiting.remove(at);
            let path = self.state.tabs().iter().find(|t| t.id() == tab).map(|t| t.source().to_owned());
            reply.send(vec![FileProblems { problems: path.map(|path| self.problems_in(&path)).unwrap_or_default(), file }]);
        }
    }

    /// Whether an open file shows what the disk has and its errors are those of that text. One with unsaved edits, or
    /// whose new text waits for the user, has no more to come.
    fn checked(&self, id: TabId, disk: Option<Stamp>) -> bool {
        let Some((tab, view)) = self.state.tabs().iter().find(|t| t.id() == id).zip(self.state.view(id)) else { return true };
        if self.state.tab_dirty(id) || tab.stale_on_disk || tab.unavailable.is_some() { return true; }
        let current = |found: Option<&Arc<FileDiagnostics>>| found.is_none_or(|found| found.describes(view.snapshot()));
        tab.stamp == disk && current(self.state.semantics.diagnostics(tab.source()).as_ref())
            && (!self.is_shown(id) || current(self.state.syntax_problems.get(&view.snapshot().key().buffer)))
    }

    /// The errors and warnings of a file: those of the text an open one shows, else what the language servers said of it.
    fn problems_in(&self, path: &Path) -> Vec<Problem> {
        let told = |severity| matches!(severity, Severity::Error | Severity::Warning);
        if let Some(view) = self.state.tabs().iter().find(|t| t.is_file() && t.loaded && t.source() == path).and_then(|t| self.state.view(t.id())) {
            let text = view.snapshot();
            return self.state.diagnostics(view.tab().id()).iter().flat_map(|found| &found.items).filter(|d| told(d.severity))
                .map(|d| Problem { message: d.message.clone(), error: d.severity == Severity::Error, start: point(text, d.range.start), end: point(text, d.range.end) }).collect();
        }
        self.state.semantics.published_problems().filter(|(at, _)| *at == path).flat_map(|(_, found)| found).filter(|d| told(d.severity))
            .map(|d| Problem { message: d.message.clone(), error: d.severity == Severity::Error, start: (d.line as u32, 0), end: (d.line as u32, 0) }).collect()
    }

    /// The files of the project that have errors or warnings.
    fn all_problems(&self) -> Vec<FileProblems> {
        let Some(root) = self.state.project.as_ref().map(Project::root) else { return Vec::new() };
        let files: std::collections::BTreeSet<&Path> = self.state.tabs().iter().filter(|t| t.is_file() && t.loaded).map(|t| t.source())
            .chain(self.state.semantics.published_problems().map(|(path, _)| path)).filter(|path| path.starts_with(root)).collect();
        files.into_iter().map(|file| FileProblems { file: file.to_owned(), problems: self.problems_in(file) }).filter(|found| !found.problems.is_empty()).collect()
    }
}
