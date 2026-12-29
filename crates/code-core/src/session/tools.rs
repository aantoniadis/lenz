//! The Language Tools page ([`crate::tools`]) and the installs behind it. They run one after the other, each on a thread of
//! its own, and go on when the page closes, or another file or folder opens: only Cancel and quitting stop one.

use super::*;
use std::{collections::{BTreeMap, VecDeque}, sync::atomic::AtomicBool};
use crate::{project::Entry, tools::{self, Ask, Row, Tool, ToolButton, ToolId, ToolState}};
use semantics::{installer, provider::Settings as Providers, runtime::Kind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolsCommand {
    /// On this tool's row, else where the page was.
    Open(Option<ToolId>),
    Close,
    Select(usize),
    /// All languages, or this project's.
    All(bool),
    /// What the row's button does.
    Press,
    /// Stops the row's install.
    Cancel,
    /// Chooses what the row's server runs on.
    Runtime,
    /// Whether what is said about the row is read, in place of the rows.
    Read(bool),
}

#[derive(Debug, Default)]
pub struct ToolsPage {
    pub rows: Vec<Row>,
    pub at: usize,
    pub all: bool,
    /// The rows are being looked for.
    pub looking: bool,
    pub reading: bool,
    /// About the row in use.
    pub detail: String,
    /// The rows as found, without this session's installs.
    found: Vec<Row>,
    /// The tool to go to when its row is there.
    wanted: Option<ToolId>,
}

/// An install in line. Dropping it stops it, and waits until it has stopped.
pub(super) struct Job {
    id: u64,
    tool: &'static Tool,
    root: Option<PathBuf>,
    cancel: Arc<AtomicBool>,
    /// `None`: it waits.
    worker: Option<std::thread::JoinHandle<()>>,
    bytes: u64,
    output: String,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

/// What the last install of a tool in this session left to say.
#[derive(Default)]
pub(super) struct Last { failed: Option<String>, output: String, note: Option<String> }

#[derive(Default)]
pub(super) struct Installs {
    jobs: VecDeque<Job>,
    last: BTreeMap<ToolId, Last>,
    job: u64,
    /// The rows last asked for: others that come are not taken.
    ask: u64,
}

impl Installs {
    pub(super) fn stop(&self) { for job in &self.jobs { job.cancel.store(true, Ordering::Relaxed) } }

    /// Whose settings the running install changes.
    pub(super) fn provider(&self) -> Option<&'static str> { self.jobs.front().map(|job| installer::settings_of(job.tool.id).0) }

    /// `row` with what this session does and did about its tool, and why its server is `broken`. A folder whose own version
    /// brings the server, or has to get it, has nothing of an install.
    fn lay(&self, row: &Row, broken: Option<&str>) -> Row {
        let mut row = row.clone();
        if row.folder.is_some() && (row.how.is_some() || matches!(row.state, ToolState::Chosen(_))) { return row }
        let last = self.last.get(row.tool.id);
        match self.jobs.iter().find(|job| job.tool == row.tool) {
            Some(job) => row.state = if job.worker.is_some() { ToolState::Installing(job.bytes) } else { ToolState::Waiting },
            None if matches!(row.state, ToolState::Missing | ToolState::Update | ToolState::Own(_)) => row.failed = last.and_then(|last| last.failed.clone()),
            None if row.state == ToolState::Installed && row.note.is_none() => row.note = last.and_then(|last| last.note.clone()),
            None => {}
        }
        if let Some(why) = broken && row.folder.is_none() && matches!(row.state, ToolState::Own(_) | ToolState::Installed | ToolState::Found(_)) {
            row.note.get_or_insert_with(|| "It does not run".into());
            row.failed = last.and_then(|last| last.failed.clone()).or_else(|| Some(why.to_owned()));
        }
        row
    }

    fn output(&self, row: &Row) -> &str {
        let running = || self.jobs.iter().find(|job| job.tool == row.tool).map(|job| job.output.as_str());
        if row.failed.is_some() { self.last.get(row.tool.id).map_or("", |last| &last.output) } else { running().unwrap_or_default() }
    }
}

/// The status bar's item for the file's language server, or for what is more urgent about tools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerControl { pub label: String, pub action: CommandId, pub attention: bool }

/// The tool without which Debug did not start.
#[derive(Debug)]
pub(super) struct Offer { tool: ToolId, label: String, why: String }

impl State {
    pub fn tools(&self) -> Option<&ToolsPage> { self.tools.as_ref() }

    /// The server, or the debugger, of the open file's language.
    pub(crate) fn tool_of_file(&self, role: tools::Role) -> Option<ToolId> {
        let language = self.current_source().filter(|_| !self.plain())?.language()?;
        let group = tools::GROUPS.iter().find(|group| group.languages.contains(&language))?;
        group.tools.iter().copied().find(|id| tools::tool(id).is_some_and(|tool| tool.role == role))
    }

    /// The tool that Debug just missed, and what the button beside its message says: as long as that is the last message.
    pub fn tool_offer(&self) -> Option<(ToolId, &str)> {
        let offer = self.offer.as_ref().filter(|offer| !self.plain() && self.messages.last().is_some_and(|said| said.contains(&offer.why)))?;
        Some((offer.tool, &offer.label))
    }
}

impl ToolsPage {
    fn chosen(&self) -> Option<&Row> { self.rows.get(self.at) }

    /// What the server of the row in use runs on, for one that the user may choose.
    pub(super) fn runtime(&self) -> Option<Kind> {
        let id = self.chosen()?.tool.id;
        if id == "jdtls" { Some(Kind::Java) } else { installer::node_package(id).map(|_| Kind::Node(id)) }
    }
}

impl Session {
    /// The tool that is being installed.
    pub fn installing(&self) -> Option<&'static str> { self.installs.jobs.front().map(|job| job.tool.name) }

    /// An install, else what Debug just missed, else the language server: a missing one opens its setup, where a missing
    /// workspace still opens status. Empty under a plain host, which runs no language server of Lenz Code's.
    pub fn language_server_control(&self) -> ServerControl {
        let control = |label, action, attention| ServerControl { label, action, attention };
        if self.state.plain() { return control(String::new(), CommandId::LanguageServer, false) }
        if let Some(name) = self.installing() { return control(format!("Installing {name}…"), CommandId::LanguageTools, false) }
        if let Some((_, label)) = self.state.tool_offer() { return control(label.to_owned(), CommandId::InstallMissing, true) }
        let Some(view) = self.state.provider() else { return control(self.state.language_server_label(), CommandId::LanguageServer, false) };
        let missing = matches!(view.status, semantics::Status::Missing(_));
        if missing && view.root.is_some() { return control(format!("Install {}…", view.name), CommandId::InstallServer, true) }
        control(view.status_label(), CommandId::LanguageServer, missing || matches!(view.status, semantics::Status::Failed(_)))
    }

    /// The row of the server's menu that a click on the status bar starts on.
    pub fn language_server_initial_action(&self) -> usize {
        let action = self.language_server_control().action;
        let action = if action == CommandId::LanguageServer { CommandId::ServerDetails } else { action };
        self.language_server_rows().iter().position(|(_, id)| *id == Some(action)).unwrap_or(0)
    }

    pub(super) fn install_provider(&self) -> Option<&'static semantics::provider::Provider> {
        self.state.provider().and_then(|view| semantics::provider::PROVIDERS.iter().find(|p| p.name == view.name))
            .or_else(|| self.state.current_source()?.language().and_then(semantics::provider::for_language).map(|(_, p)| p))
    }

    /// `with` did not start, as `why` says: when a tool is missing, it is offered beside that message.
    pub(super) fn offer_tool(&mut self, with: &'static crate::run_config::Debugger, why: &str) {
        let ask = Ask { settings: self.state.semantics.settings().clone(), home: self.servers(), root: self.state.project.as_ref().map(|p| p.root().to_owned()), languages: None, folders: Vec::new() };
        self.state.offer = tools::lacking(with, why, ask).map(|row| {
            let label = if row.button() == Some(ToolButton::Install) { format!("Install {}…", row.tool.name) } else { format!("How to install {}…", row.tool.name) };
            Offer { tool: row.tool.id, label, why: why.to_owned() }
        });
    }

    pub(super) fn tools(&mut self, command: ToolsCommand) -> Effect {
        let repaint = Effect { repaint: true, ..Effect::default() };
        match command {
            ToolsCommand::Open(wanted) => {
                if self.state.plain() { return Effect::default(); }
                self.state.semantics.reload();
                // Opened anew, it is on the tool that is being installed.
                let wanted = wanted.or_else(|| self.installs.jobs.front().filter(|_| self.state.tools.is_none()).map(|job| job.tool.id));
                let page = self.state.tools.get_or_insert_default();
                page.wanted = wanted;
                page.reading = false;
                self.ask_tools();
            }
            ToolsCommand::Close => {
                self.state.tools = None;
                self.installs.ask += 1;
            }
            ToolsCommand::Select(at) => if let Some(page) = &mut self.state.tools {
                page.at = at.min(page.rows.len().saturating_sub(1));
                page.wanted = None;
                self.lay_tools();
            },
            ToolsCommand::All(all) => if let Some(page) = &mut self.state.tools && page.all != all {
                page.all = all;
                self.ask_tools();
            },
            ToolsCommand::Read(on) => if let Some(page) = &mut self.state.tools { page.reading = on },
            ToolsCommand::Press => {
                let Some(row) = self.state.tools.as_ref().and_then(ToolsPage::chosen) else { return Effect::default() };
                match row.button() {
                    Some(ToolButton::Install | ToolButton::Update | ToolButton::Retry) => { let tool = row.tool; self.install(tool) }
                    Some(ToolButton::Cancel) => return self.tools(ToolsCommand::Cancel),
                    Some(ToolButton::Runtime) => return self.tools(ToolsCommand::Runtime),
                    Some(ToolButton::HowTo) | None => return self.tools(ToolsCommand::Read(true)),
                }
            }
            ToolsCommand::Cancel => {
                let Some(tool) = self.state.tools.as_ref().and_then(ToolsPage::chosen).map(|row| row.tool) else { return Effect::default() };
                // One that runs is gone when it has stopped.
                self.installs.jobs.retain(|job| job.tool != tool || job.worker.is_some());
                for job in self.installs.jobs.iter().filter(|job| job.tool == tool) { job.cancel.store(true, Ordering::Relaxed) }
                self.lay_tools();
            }
            ToolsCommand::Runtime => return self.command(Command::OpenServerRuntime),
        }
        repaint
    }

    /// Looks for the rows in the background: of the project, else for the open file.
    pub(super) fn ask_tools(&mut self) {
        let file = self.state.current_source().and_then(|doc| doc.language());
        let Some(page) = &mut self.state.tools else { return };
        let project = self.state.project.as_ref();
        if project.is_none() && file.is_none() { page.all = true }
        page.looking = true;
        self.installs.ask += 1;
        let (ask, all, tx) = (self.installs.ask, page.all, self.tx.clone());
        let (root, entries): (_, Vec<Arc<[Entry]>>) = project.map_or_else(Default::default, |p| (Some(p.root().to_owned()), p.entries()));
        let (settings, home) = (self.state.semantics.settings().clone(), self.servers());
        self.jobs.submit(Priority::Visible, move || {
            let languages = (!all).then(|| {
                let mut languages = tools::languages(entries.iter().flat_map(|batch| batch.iter()).map(|entry| &*entry.path));
                languages.extend(file);
                languages
            });
            let folders = root.as_deref().map(|root| tools::folders(&settings, root)).unwrap_or_default();
            let rows = tools::rows(&Ask { settings, home, root, languages, folders });
            let _ = tx.send_blocking(Completion::ToolRows { ask, rows });
        });
    }

    /// Where Lenz keeps what it installs.
    fn servers(&self) -> PathBuf { self.state.semantics.settings_file().with_file_name("servers") }

    pub(super) fn tool_rows(&mut self, ask: u64, rows: Vec<Row>) -> Effect {
        let Some(page) = self.state.tools.as_mut().filter(|_| ask == self.installs.ask) else { return Effect::default() };
        page.looking = false;
        let at = match page.wanted {
            Some(id) => {
                // TypeScript's row may be that of its own server.
                let at = rows.iter().position(|row| row.tool.id == id).or_else(|| rows.iter().position(|row| row.group.tools.contains(&id)));
                if at.is_none() && !page.all {
                    page.all = true;
                    self.ask_tools();
                    return Effect::default();
                }
                at
            }
            None => page.chosen().and_then(|was| rows.iter().position(|row| (row.tool, row.group, &row.folder) == (was.tool, was.group, &was.folder))),
        };
        (page.wanted, page.found) = (None, rows);
        page.at = at.unwrap_or_else(|| page.at.min(page.found.len().saturating_sub(1)));
        self.lay_tools();
        Effect { repaint: true, ..Effect::default() }
    }

    /// The rows as they are now, and what is said about the one in use.
    fn lay_tools(&mut self) {
        let (Some(page), semantics) = (&mut self.state.tools, &self.state.semantics) else { return };
        page.rows = page.found.iter().map(|row| self.installs.lay(row, semantics.broken(row.tool.id))).collect();
        page.detail = page.chosen().map(|row| row.detail(self.installs.output(row))).unwrap_or_default();
    }

    fn install(&mut self, tool: &'static Tool) {
        let installs = &mut self.installs;
        if installs.jobs.iter().any(|job| job.tool == tool) { return }
        installs.last.remove(tool.id);
        installs.job += 1;
        let root = self.state.project.as_ref().map(|p| p.root().to_owned());
        installs.jobs.push_back(Job { id: installs.job, tool, root, cancel: Arc::default(), worker: None, bytes: 0, output: String::new() });
        self.next_install();
    }

    /// Starts the first in line, if it does not run yet.
    fn next_install(&mut self) {
        let (tx, file, home) = (self.tx.clone(), self.state.semantics.settings_file().to_owned(), self.servers());
        let Some(job) = self.installs.jobs.front_mut().filter(|job| job.worker.is_none()) else { return self.lay_tools() };
        let (id, tool, root, cancel) = (job.id, job.tool.id, job.root.take(), job.cancel.clone());
        let worker = std::thread::Builder::new().name("install".into()).spawn(move || {
            let result = perform(tool, &file, &home, root.as_deref(), &cancel, &mut installer::Progress {
                // Neither may keep the installer from seeing that it is cancelled.
                text: &mut |text| { let _ = tx.try_send(Completion::ToolOutput { job: id, text: text.to_owned() }); },
                bytes: &mut |bytes| { let _ = tx.try_send(Completion::ToolBytes { job: id, bytes }); },
            });
            let _ = tx.send_blocking(Completion::ToolDone { job: id, result });
        });
        match worker {
            Ok(worker) => { job.worker = Some(worker); self.lay_tools() }
            Err(why) => { self.tool_done(id, Err(format!("Cannot start the installer: {why}"))); }
        }
    }

    pub(super) fn tool_output(&mut self, job: u64, text: &str) -> Effect {
        let Some(job) = self.installs.jobs.front_mut().filter(|j| j.id == job) else { return Effect::default() };
        let mut end = text.len().min(installer::OUTPUT_LIMIT.saturating_sub(job.output.len()));
        while !text.is_char_boundary(end) { end -= 1 }
        job.output.push_str(text.get(..end).unwrap_or_default());
        self.lay_tools();
        Effect { repaint: self.state.tools.is_some(), ..Effect::default() }
    }

    pub(super) fn tool_bytes(&mut self, job: u64, bytes: u64) -> Effect {
        let Some(job) = self.installs.jobs.front_mut().filter(|j| j.id == job) else { return Effect::default() };
        job.bytes = bytes;
        self.lay_tools();
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn tool_done(&mut self, job: u64, result: Result<Option<String>, String>) -> Effect {
        if self.installs.jobs.front().is_none_or(|j| j.id != job) { return Effect::default() }
        let Some(mut job) = self.installs.jobs.pop_front() else { return Effect::default() };
        let tool = job.tool;
        let last = match result {
            Ok(note) => {
                let (provider, debugger) = installer::settings_of(tool.id);
                self.state.offer = None;
                // Java's debugger is loaded by its server, which starts again as a new one does.
                if debugger && provider != "jdtls" { self.state.semantics.reload() } else { self.state.semantics.reload_runtime(provider); self.synced = 0 }
                Last { note, ..Last::default() }
            }
            Err(_) if job.cancel.load(Ordering::Relaxed) => Last::default(),
            Err(why) => Last { failed: Some(why), output: std::mem::take(&mut job.output), note: None },
        };
        if self.state.tools.is_none() && !job.cancel.load(Ordering::Relaxed) {
            let version = installer::recipes::recipe(tool.id).map_or("", installer::recipes::Recipe::version);
            let note = last.note.as_ref().map(|note| format!(". {note}")).unwrap_or_default();
            self.state.messages.push(match &last.failed { Some(why) => format!("{} was not installed: {why}", tool.name), None => format!("{} {version} is installed{note}", tool.name) });
        }
        self.installs.last.insert(tool.id, last);
        drop(job);
        self.next_install();
        self.ask_tools();
        Effect { repaint: true, ..Effect::default() }
    }

    /// What a server runs on was chosen: what its install found no longer counts.
    pub(super) fn tool_runtime_chosen(&mut self, provider: &str) {
        self.installs.last.remove(provider);
        self.ask_tools();
    }
}

/// Installs `tool` as this Lenz knows it, with the settings as they are now.
fn perform(tool: ToolId, file: &Path, home: &Path, root: Option<&Path>, cancel: &AtomicBool, progress: &mut installer::Progress) -> Result<Option<String>, String> {
    let settings = Providers::read(file);
    let offer = installer::offer(tool, &settings, home, root);
    let plan = match (offer.disabled, offer.plan) {
        (None, Some(plan)) => plan,
        (why, _) => return Err(why.unwrap_or_else(|| "Lenz cannot install it here".into())),
    };
    // Its lock is held until the settings name it.
    let done = installer::run(&plan, cancel, progress)?;
    installer::persist(&plan, file, &settings, cancel)?;
    Ok(done.note)
}
