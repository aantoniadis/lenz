//! Claude Code in Lenz's terminal, as the session knows it. One listener per window ([`lenz_agent::companion`]) opens off
//! the UI thread, for the open project or for the first terminal, whichever comes first, and what a `claude` says
//! arrives as a [`Completion`]. It is there while AI Features are on and the project allows Agents elsewhere. Nothing of
//! the project goes out before the user agreed to Claude Code for it, in the confirmation every Agent shares
//! ([`Session::consent_text`]); a `claude` that connects never opens that by itself.
use super::*;
use super::lineage_work::NO_PROJECT_FILE;
use crate::agent::canvas::{one_row, CanvasId, CanvasView, Drawn, Owner, MAX_CANVASES};
use crate::semantics::diagnostics::{FileDiagnostics, Severity};
use crate::tabs::ResultOf;
use crate::text::TextSnapshot;
use lenz_agent::companion::{Event, FileProblems, Folders, Listener, Note, Problem, Reply};
use lenz_agent::config::{Agent, Config, Kind};
use lenz_agent::result::canvas;
use std::ffi::OsString;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The terminal tab Start Claude Code runs in.
pub(super) const TAB: &str = "claude";
const SENDS: &str = "the lines you select, the places you ask about, the errors it finds and which files have unsaved edits";
const NOT_YET: &str = "The user has not let Lenz and Claude Code work together in this project yet. Tell them to choose \"Claude\" in Lenz's status bar, then try again.";
const NO_FOLDER: &str = "No project folder is open in Lenz, so there is nothing to show. Go on in the terminal.";
const ANOTHER: &str = "The user opened another project in Lenz, so this is not shown. Go on in the terminal.";
const NOT_CONNECTED: &str = "Claude Code is not connected: choose Start Claude Code";
/// A longer selection goes out as its lines only: Claude reads them in the file.
const TEXT: usize = 64 * 1024;
/// How long a question about a file's errors waits for those of its newest text, a little less than its asker does.
const ERRORS: Duration = Duration::from_millis(900);
/// Files with unsaved edits that are named with a prompt.
const NAMED: usize = 20;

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
    /// The one in the terminal tab used last is at the end.
    connected: Vec<Connected>,
    /// The selection they heard of.
    told: Option<Told>,
    waiting: Vec<Waiting>,
    /// Sessions that answer a prompt.
    working: Vec<String>,
    /// Whether the user was told, for this project, that a Claude wants to connect.
    announced: bool,
}

struct Connected {
    id: u64,
    /// The terminal tab it runs in; none for one outside Lenz.
    tab: Option<crate::terminal::Id>,
}

struct Told { tab: TabId, text: crate::text::SnapshotKey, range: std::ops::Range<usize>, file: PathBuf }

/// A question about the errors of an open file, whose newest text may still be on its way from the disk.
struct Waiting { tab: TabId, disk: Option<Stamp>, until: Instant, file: PathBuf, reply: Reply<Vec<FileProblems>> }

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
            Listener::open(&self.folders, move |event| {
                let disk = match &event { Event::Problems(Some(file), _) => Stamp::of(file), _ => None };
                let _ = tx.send_blocking(Completion::Companion { door, event: Some(event), disk });
            }).map_err(|e| e.to_string())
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

impl State {
    /// Keeps what Claude Code drew: in the place of the one with its name, else of the one not used longest that neither a pane
    /// nor the Walkthrough shows.
    fn keep_drawn(&mut self, mut drawn: Drawn) {
        if let Some(at) = self.drawn.iter().position(|c| c.name == drawn.name) {
            let mut old = self.drawn.remove(at);
            old.again(drawn);
            drawn = old;
        } else if self.drawn.len() >= MAX_CANVASES {
            let shown = |c: &Drawn| (0..2).filter_map(|pane| self.shown(pane)?.result_of()).chain(self.walk.as_ref().map(|w| &w.of)).any(|of| matches!(of, ResultOf::Canvas(CanvasId { owner: Owner::Window, name }) if *name == c.name));
            self.drawn.remove(self.drawn.iter().position(|c| !shown(c)).unwrap_or(0));
        }
        self.drawn.push(drawn);
    }
}

impl Session {
    /// Keeps the listener's files in these folders, in place of the user's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_claude_folders(&mut self, folders: Folders) { self.companion.folders = Some(folders); }

    /// The variables a terminal started now would have.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claude_env_for_test(&self) -> Vec<(OsString, OsString)> { self.claude_door().map(|door| door.env()).unwrap_or_default() }

    /// Each Claude that is connected, and its terminal tab.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claudes_for_test(&self) -> Vec<(u64, Option<crate::terminal::Id>)> { self.companion.connected.iter().map(|c| (c.id, c.tab)).collect() }

    /// Whether a selection is kept as told.
    #[cfg(any(test, feature = "test-support"))]
    pub fn claude_told_for_test(&self) -> bool { self.companion.told.is_some() }

    pub(super) fn claude_door(&self) -> Option<Arc<Door>> { self.companion.door.clone() }

    fn claude_folders(&self) -> Option<Folders> {
        if cfg!(any(test, feature = "test-support")) { return self.companion.folders.clone(); }
        Some(lenz_agent::companion::folders())
    }

    /// After every input: what a Claude wants to know of it.
    pub(super) fn companion_watch(&mut self) -> bool {
        let changed = self.watch_door();
        if self.companion.connected.is_empty() { self.companion.told = None; return changed; }
        // What it was told before goes with the agreement: Claude Code would send it with the next prompt.
        if !self.companion.agreed { self.untell_selection(); return changed; }
        let front = self.state.terminal.active;
        if let Some(at) = self.companion.connected.iter().position(|c| c.tab.is_some() && c.tab == front) { self.companion.connected[at..].rotate_left(1); }
        self.tell_selection();
        self.answer_waiting();
        changed
    }

    /// Opens the listener when there is something to listen for, names another project, and takes it away when AI
    /// Features are turned off or the window closes.
    fn watch_door(&mut self) -> bool {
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
        self.companion.waiting.clear();
        self.companion.door.take().is_some()
    }

    /// What the status bar says of Claude Code; None while it cannot connect here, and before there is a project for it.
    pub fn claude_status(&self) -> Option<ClaudeStatus> {
        let Companion { door, connected, agreed, working, .. } = &self.companion;
        door.as_ref()?;
        if connected.is_empty() { return self.state.project.is_some().then_some(ClaudeStatus::NotConnected); }
        if !agreed { return Some(ClaudeStatus::Asks); }
        if !working.is_empty() { return Some(ClaudeStatus::Working); }
        Some(match self.state.arrived() {
            None => ClaudeStatus::Ready,
            // With another canvas in front, Show in Files means that one.
            Some(of) if self.to_files() == Ok(of.clone()) => ClaudeStatus::NewWalkthrough,
            Some(_) => ClaudeStatus::NewCanvas,
        })
    }

    /// What a click on the status bar's Claude does: the question, a start, what it showed, or the terminal it is in.
    pub fn claude_click(&self) -> Option<CommandId> {
        Some(match self.claude_status()? {
            ClaudeStatus::Asks => CommandId::ConnectClaudeCode,
            ClaudeStatus::NotConnected => CommandId::StartClaudeCode,
            ClaudeStatus::NewWalkthrough => CommandId::ShowInFiles,
            ClaudeStatus::NewCanvas => CommandId::FocusAgentPanel,
            ClaudeStatus::Ready | ClaudeStatus::Working if self.claude_tab().is_some() => CommandId::StartClaudeCode,
            ClaudeStatus::Ready | ClaudeStatus::Working => CommandId::FocusTerminal,
        })
    }

    pub(super) fn companion_disabled(&self, id: CommandId) -> Option<&'static str> {
        if self.companion.local_only { return Some(lenz_agent::policy::LOCAL_ONLY); }
        match id {
            CommandId::StartClaudeCode => return None,
            CommandId::AskClaudeAboutThis | CommandId::AskClaudeAboutEntry if self.companion.connected.is_empty() => return Some(NOT_CONNECTED),
            CommandId::AskClaudeAboutThis | CommandId::AskClaudeAboutEntry => return self.claude_place(id == CommandId::AskClaudeAboutEntry).err(),
            _ => {}
        }
        match self.claude_status() {
            Some(ClaudeStatus::Asks) => None,
            Some(ClaudeStatus::Ready | ClaudeStatus::Working | ClaudeStatus::NewWalkthrough | ClaudeStatus::NewCanvas) => Some("Claude Code is connected"),
            Some(ClaudeStatus::NotConnected) | None => Some("Claude Code is not connected: start it first"),
        }
    }

    /// The terminal tab of the Claude used last, or the one that Start Claude Code made for one that has yet to connect.
    fn claude_tab(&self) -> Option<crate::terminal::Id> {
        let running = || self.state.terminal.tabs().iter().filter(|t| t.running() || t.starting());
        let used = self.companion.connected.iter().rev().filter_map(|c| c.tab).find(|id| running().any(|t| t.id() == *id));
        used.or_else(|| running().find(|t| t.reuse() == Some(TAB)).map(|t| t.id()))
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

    pub(super) fn companion_event(&mut self, door: u64, event: Option<Event>, disk: Option<Stamp>) -> Effect {
        if self.companion.door.as_ref().is_none_or(|d| d.number != door) { return Effect::default(); }
        // Time is up for a question; [`Self::companion_watch`] sees to it.
        let Some(event) = event else { return Effect::default() };
        let before = self.claude_status();
        match event {
            Event::Connected { id, pid } => {
                let tab = pid.and_then(|pid| self.terminals.holding(pid));
                match self.companion.connected.iter_mut().find(|c| c.id == id) {
                    Some(known) => known.tab = known.tab.or(tab),
                    None => {
                        self.companion.connected.push(Connected { id, tab });
                        // The newcomer hears the selection too.
                        self.companion.told = None;
                        self.announce_claude();
                    }
                }
            }
            // shortcut: no report names its connection, so a second Claude that still works shows as ready until its
            // next prompt; join them once Claude Code says which session a connection has.
            Event::Gone(id) => { self.companion.connected.retain(|c| c.id != id); self.companion.working.clear(); }
            Event::Working(session) => if !self.companion.working.contains(&session) { self.companion.working.push(session); },
            Event::Rested(session) => self.companion.working.retain(|s| *s != session),
            Event::Show(_, reply) if !self.companion.agreed => reply.send(Err(NOT_YET.into())),
            Event::Show(drawing, reply) => self.read_drawing(drawing, reply),
            // Unanswered, Claude goes on as if Lenz had nothing to say.
            Event::Prompt(_) | Event::Problems(..) if !self.companion.agreed => {}
            Event::Prompt(reply) => reply.send(self.unsaved()),
            Event::Problems(None, reply) => reply.send(self.all_problems()),
            Event::Problems(Some(file), reply) => self.claude_problems(file, disk, reply),
        }
        Effect { repaint: self.claude_status() != before, ..Effect::default() }
    }

    /// Has a worker read what Claude wants to show: its places in the saved files, which are all Claude knows, and then what
    /// became of them in the editor.
    fn read_drawing(&self, drawing: serde_json::Value, reply: Reply<Result<String, String>>) {
        let Some((project, mut code)) = self.state.project.as_ref().map(Project::generation).zip(self.agent_workspace()) else { return reply.send(Err(NO_FOLDER.into())) };
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Visible, move || {
            let drawn = code.saved(|saved| canvas::check(&drawing.to_string(), saved, saved))
                .and_then(|drawing| Drawn::take(drawing, &[], &code, &code).map_err(canvas::refused));
            match drawn {
                Ok(drawn) => { let _ = tx.send_blocking(Completion::Shown { project, drawn: Box::new(drawn), reply }); }
                Err(refusal) => reply.send(Err(refusal.to_string())),
            }
        });
    }

    /// Keeps what Claude shows, and says so. While the user is in the terminal its first step opens; one who is in the editor
    /// keeps their place.
    pub(super) fn claude_shows(&mut self, project: u64, drawn: Drawn, reply: Reply<Result<String, String>>) -> Effect {
        if self.state.project.as_ref().map(Project::generation) != Some(project) { reply.send(Err(ANOTHER.into())); return Effect::default(); }
        if self.companion.door.is_none() || !self.companion.agreed { reply.send(Err(NOT_YET.into())); return Effect::default(); }
        reply.send(Ok(drawn.shown()));
        let news = format!("Claude shows \"{}\": {}", one_row(&drawn.view.canvas().title), drawn.steps());
        let id = CanvasId { owner: Owner::Window, name: drawn.name.clone() };
        self.state.keep_drawn(drawn);
        let of = ResultOf::Canvas(id.clone());
        // Edits since the worker read the files count when it opens.
        if self.state.tabs().iter().any(|t| t.result_of() == Some(&of)) { self.open_canvas(id.clone(), false); }
        let walks = self.state.walk.as_ref().is_some_and(|w| w.of == of);
        let seen = walks || (0..2).any(|pane| self.state.shown(pane).and_then(Tab::result_of) == Some(&of));
        if !seen { self.state.arrived = Some(id); }
        if self.state.terminal.focused() && (walks || !seen) { let pane = self.walk_pane(); self.start_walk(of, pane); }
        else if walks { self.canvas_check(&of, &|_| true, &mut None); }
        self.notice(news)
    }

    fn tell_claude(&self, to: Option<u64>, note: Note) {
        if let Some(Ok(listener)) = self.companion.door.as_ref().and_then(|door| door.listener.get()) { listener.tell(to, note); }
    }

    /// Tells every Claude what is selected in a file of the project, once, and once that nothing is any more.
    fn tell_selection(&mut self) {
        let view = self.state.project.as_ref().zip(self.state.active()).filter(|(project, tab)| tab.is_file() && tab.source().starts_with(project.root()))
            .and_then(|(_, tab)| self.state.view(tab.id())).filter(|view| !view.snapshot().source_meta().is_binary());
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

    /// Says that nothing is selected any more, to a Claude that was told of a selection.
    fn untell_selection(&mut self) {
        if let Some(told) = self.companion.told.take() { self.tell_claude(None, Note::Selected { file: told.file, text: String::new(), start: (0, 0), end: (0, 0) }); }
    }

    /// What Ask Claude is about: the explorer's entry, from the terminal the Walkthrough's step, the step the canvas in front
    /// is on, the selected lines, or the caret's line.
    fn claude_place(&self, entry: bool) -> Result<Note, &'static str> {
        if entry { return Ok(Note::Mentioned { file: self.explorer_path().ok_or("Highlight a file or folder in the explorer")?, lines: None }); }
        if let Some(view) = self.state.walk_view().filter(|_| self.state.terminal.focused()) { return self.step_place(view); }
        let (project, tab) = self.state.project.as_ref().zip(self.state.active()).ok_or(NO_PROJECT_FILE)?;
        if tab.is_result() { return self.step_place(self.state.canvas_of(tab.id()).ok_or("Nothing is drawn here yet")?); }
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

    /// Ask Claude About This on a note of the Walkthrough.
    pub(super) fn ask_claude_step(&mut self) -> Effect {
        if self.companion.connected.is_empty() { return self.notice(if self.companion.local_only { lenz_agent::policy::LOCAL_ONLY } else { NOT_CONNECTED }); }
        let place = self.state.walk_view().map_or(Err("No Walkthrough is open"), |view| self.step_place(view));
        self.ask_about(place)
    }

    pub(super) fn ask_claude(&mut self, entry: bool) -> Effect {
        if let Some(why) = self.disabled(if entry { CommandId::AskClaudeAboutEntry } else { CommandId::AskClaudeAboutThis }) { return self.notice(why); }
        let place = self.claude_place(entry);
        self.ask_about(place)
    }

    fn ask_about(&mut self, place: Result<Note, &'static str>) -> Effect {
        match place {
            Ok(place) if self.companion.agreed => self.point_claude(place),
            Ok(place) => self.ask_for_claude(move |s| s.point_claude(place)),
            Err(why) => self.notice(why),
        }
    }

    /// Puts a place into the prompt of the Claude used last, and the user where that prompt is.
    fn point_claude(&mut self, place: Note) -> Effect {
        let Some((id, tab)) = self.companion.connected.last().map(|c| (c.id, c.tab)) else { return self.notice(NOT_CONNECTED) };
        self.tell_claude(Some(id), place);
        match tab {
            Some(tab) => self.terminal_command(crate::terminal::Command::Activate(tab)),
            None => self.notice("Claude Code has it in its prompt"),
        }
    }

    /// What Claude is told with a prompt: the files whose text on the disk is not what the user sees.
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
