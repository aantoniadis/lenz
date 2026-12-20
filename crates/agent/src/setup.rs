//! The AI Agents dialog without a frontend: its pages, fields, commands, which commands are available and why
//! not, and every change it makes to `agents.toml` and the secret store. Adapters present [`Setup`] and translate
//! input into [`Command`]s; work that waits on a program or the network comes back as an [`Effect`] the adapter
//! runs on a worker, whose result returns through [`Setup::finished`] (stale results are ignored).
//!
//! Pages:
//! - **List**: each Agent with its status, the default marked; Add, Edit, Test, Set Default, Delete, Reload Agents.
//! - **Choose an Agent** (first use, or Add): what Lenz detects, and Look for Local Servers.
//! - **Form**: pick a kind, then its fields, as Lenz SQL's Add Connection does; Test shows a capability card.
//! - **Delete**: a confirmation that names what goes with the Agent.
//!
//! A key typed in a form goes only to the secret store; it is never shown again, put in a notice or kept in the
//! dialog after Save.
use std::path::{Path, PathBuf};

use crate::config::{self, Agent, Config, DEFAULT_QUESTION_TOKENS, Key, Kind, Mode, Project};
use crate::status::{self, Probe, Status};
use crate::trial::{self, Card, Detected};
use crate::{secrets, store};
use crate::policy::Place;

/// Where the dialog reads and writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub agents: PathBuf,
    pub secrets: PathBuf,
}

impl Paths {
    /// The user's: `$XDG_CONFIG_HOME/lenz/agents.toml` and `secrets.toml`.
    pub fn user() -> Option<Paths> { Some(Paths { agents: config::path()?, secrets: secrets::path()? }) }
}

/// What the dialog asks of the computer, injected so tests never touch the real `PATH`, environment or keyring.
pub trait Host {
    fn program(&self, name: &str) -> Option<PathBuf>;
    fn env(&self, name: &str) -> Option<String>;
    fn read_key(&self, agent: &Agent) -> Result<Option<String>, String>;
    fn write_key(&self, agent: &Agent, key: &str) -> Result<(), String>;
    fn forget_key(&self, agent: &Agent) -> Result<(), String>;
}

/// This computer: `PATH`, the environment, the OS keyring and `secrets.toml`.
pub struct Machine {
    pub secrets: PathBuf,
}

impl Host for Machine {
    fn program(&self, name: &str) -> Option<PathBuf> { status::on_path(name) }
    fn env(&self, name: &str) -> Option<String> { std::env::var(name).ok() }
    fn read_key(&self, agent: &Agent) -> Result<Option<String>, String> { secrets::read(agent, &self.secrets, &|n| std::env::var(n).ok()) }
    fn write_key(&self, agent: &Agent, key: &str) -> Result<(), String> { secrets::write(agent, &self.secrets, key) }
    fn forget_key(&self, agent: &Agent) -> Result<(), String> { secrets::remove(agent, &self.secrets) }
}

/// One Agent as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub kind: Kind,
    pub model: Option<String>,
    pub status: Status,
    pub default: bool,
    /// [`Agent::locality`].
    pub locality: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    List,
    Choose(Choose),
    Form(Form),
    /// Confirming the deletion of this Agent.
    Delete(String),
}

/// **Choose an Agent**.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choose {
    pub options: Vec<Detected>,
    pub selected: usize,
    /// Looking for local servers now.
    pub looking: bool,
    /// Looked already: no need to offer it again.
    pub looked: bool,
}

/// An Agent's form.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    /// The Agent being edited; none when adding.
    pub editing: Option<String>,
    pub fields: Vec<Field>,
    pub focus: usize,
    /// The last Test's card, or why it failed.
    pub card: Option<Result<Card, String>>,
    pub busy: Option<Busy>,
    /// Why Save did not save, when it is not one field's fault.
    pub error: Option<String>,
    /// The models the endpoint listed, which the model field cycles through.
    pub models: Vec<String>,
    /// Back returns to Choose an Agent rather than the list.
    from_choose: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Testing,
    Listing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub id: FieldId,
    pub label: &'static str,
    pub value: String,
    pub input: Input,
    /// What to enter, or what the value means: shown under the field.
    pub hint: Option<String>,
    /// Why Save refused the value.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Text,
    /// Shown masked; empty keeps a stored key.
    Secret,
    Number,
    /// One of these, changed with [`Command::Cycle`].
    Choice(Vec<&'static str>),
    /// Shown, not changed.
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldId {
    Kind,
    Name,
    Preset,
    Command,
    BaseUrl,
    Model,
    Context,
    Mode,
    KeyStore,
    Key,
    KeyEnv,
    Tokens,
}

/// A line under the dialog's title: what happened, or why it did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

/// A user's intent, from a button, a key or a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Up,
    Down,
    /// A row of the list, or an option of Choose an Agent.
    Select(usize),
    Add,
    Edit,
    Test,
    SetDefault,
    Delete,
    ConfirmDelete,
    Reload,
    /// The list: switch this project between local Agents only and any Agent.
    LocalOnly,
    /// The list: forget where this project agreed to send code, so the next send asks again.
    ForgetConsent,
    /// Choose an Agent: open the selected option in the form.
    Pick,
    /// Choose an Agent: an empty form, to pick any kind.
    Manually,
    /// Choose an Agent: look for servers on this computer's usual ports.
    LookLocal,
    Focus(usize),
    FocusNext,
    FocusPrev,
    /// The focused field's new text.
    SetText(String),
    /// The focused choice's next (1) or previous (-1) option; the model field's next listed model.
    Cycle(i32),
    ListModels,
    Save,
    /// Escape: the page before, or close from the list.
    Back,
}

/// Work for the adapter's worker; run it with [`Job::run`] and hand the result to [`Setup::finished`].
#[derive(Debug)]
pub enum Effect {
    None,
    Close,
    Job(Job),
}

/// Background work, numbered so a result that arrives after the user moved on is dropped.
pub struct Job {
    pub work: u64,
    pub what: JobKind,
}

pub enum JobKind {
    Test { agent: Agent, key: Option<String> },
    Models { agent: Agent, key: Option<String> },
    Look { taken: Vec<String> },
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match &self.what { JobKind::Test { agent, .. } => format!("Test {}", agent.id), JobKind::Models { agent, .. } => format!("Models {}", agent.id),
            JobKind::Look { .. } => "Look".into() };
        f.debug_struct("Job").field("work", &self.work).field("what", &what).finish()
    }
}

/// A finished [`Job`].
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Test(u64, Result<Card, String>),
    Models(u64, Result<Vec<String>, String>),
    Look(u64, Vec<Detected>),
}

impl Job {
    /// Runs the work: `relay` is Lenz's own executable, for a command-line agent's Test.
    pub fn run(self, relay: &Path, cancel: &crate::tools::Cancel) -> Done {
        match self.what {
            JobKind::Test { agent, key } => Done::Test(self.work, trial::test(&agent, key, relay, cancel)),
            JobKind::Models { agent, key } => Done::Models(self.work, trial::models(&agent, key).map(|m| m.into_iter().map(|m| m.id).collect())),
            JobKind::Look { taken } => Done::Look(self.work, trial::local_servers(&taken, cancel)),
        }
    }
}

/// A command as a button or menu item: its label and whether it can run, or why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub command: Command,
    pub label: &'static str,
    pub enabled: Result<(), String>,
}

/// OpenAI-compatible presets: a label, the base URL, where the key usually lives.
const PRESETS: [(&str, &str, KeyStore); 7] = [
    ("Custom", "", KeyStore::None),
    ("OpenRouter", "https://openrouter.ai/api/v1", KeyStore::Keyring),
    ("OpenAI", "https://api.openai.com/v1", KeyStore::Keyring),
    ("Ollama", "http://127.0.0.1:11434/v1", KeyStore::None),
    ("LM Studio", "http://127.0.0.1:1234/v1", KeyStore::None),
    ("vLLM", "http://127.0.0.1:8000/v1", KeyStore::None),
    ("llama.cpp server", "http://127.0.0.1:8080/v1", KeyStore::None),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyStore {
    None,
    Keyring,
    Plaintext,
    Env,
}

const KEY_STORES: [(KeyStore, &str); 4] = [
    (KeyStore::None, "No key"),
    (KeyStore::Keyring, "OS keyring"),
    (KeyStore::Plaintext, "secrets.toml (unencrypted)"),
    (KeyStore::Env, "Environment variable"),
];

const MODES: [&str; 3] = ["Automatic (from Test)", "Explore: tool calls", "Guided: Lenz gathers the code"];

/// A list Test's Agent and its card, or why it failed.
pub type Tested = (String, Result<Card, String>);

/// The dialog.
pub struct Setup {
    paths: Paths,
    /// The project folder the dialog was opened for, as a real path.
    folder: Option<PathBuf>,
    /// Whether the user trusts that folder's tools.
    trusted: bool,
    config: Config,
    rows: Vec<Row>,
    selected: usize,
    page: Page,
    notice: Option<Notice>,
    /// The list's last Test: the Agent and its card.
    tested: Option<Tested>,
    /// The list Test running now, for this Agent.
    testing: Option<String>,
    work: u64,
}

impl Setup {
    /// Reads `agents.toml` and opens on the list, or on Choose an Agent when no Agent is set up.
    pub fn open(paths: Paths, place: Place<'_>, host: &dyn Host) -> Setup {
        let mut setup = Setup { paths, folder: place.folder.map(crate::policy::real_folder), trusted: place.trusted, config: Config::default(), rows: vec![], selected: 0,
            page: Page::List, notice: None, tested: None, testing: None, work: 0 };
        setup.reload(host);
        if setup.starts_empty() && setup.notice.as_ref().is_none_or(|n| !n.error) { setup.page = Page::Choose(setup.choose(host)); }
        setup
    }

    /// Whether the list would have nothing to change: no Agent, and nothing the project decided.
    fn starts_empty(&self) -> bool { self.config.agents.is_empty() && self.project_entry().is_none_or(|p| !p.local_only && p.send_to.is_empty()) }

    pub fn page(&self) -> &Page { &self.page }
    pub fn rows(&self) -> &[Row] { &self.rows }
    pub fn selected(&self) -> usize { self.selected }
    pub fn notice(&self) -> Option<&Notice> { self.notice.as_ref() }
    pub fn config(&self) -> &Config { &self.config }
    /// The list's last Test: its Agent and card.
    pub fn tested(&self) -> Option<&Tested> { self.tested.as_ref() }
    /// The Agent whose list Test runs now.
    pub fn testing(&self) -> Option<&str> { self.testing.as_deref() }

    /// Where the dialog's Agents would run: its project folder and whether that folder is trusted.
    pub fn place(&self) -> Place<'_> { Place { folder: self.folder.as_deref(), trusted: self.trusted } }

    /// The project's own settings, in a line: its folder, whether only local Agents run there, and where it agreed
    /// to send code. `None` outside a project.
    pub fn project_line(&self) -> Option<String> {
        let folder = self.folder.as_deref()?;
        let project = self.config.project(folder);
        let agents = if project.is_some_and(|p| p.local_only) { "local Agents only" } else { "any Agent" };
        let sent = match project.map(|p| p.send_to.as_slice()).unwrap_or_default() {
            [] => "asks before sending code anywhere".to_owned(),
            to => format!("code may go to {}", to.join(", ")),
        };
        let trust = if self.trusted { "" } else { " · Restricted" };
        Some(format!("This project ({}){trust}: {agents} · {sent}", folder.display()))
    }

    /// The project entry the dialog changes: the nearest one holding the folder (it is the one that applies), or a
    /// new one for the folder itself.
    fn project_entry(&self) -> Option<Project> {
        let folder = self.folder.as_deref()?;
        Some(self.config.project(folder).cloned().unwrap_or_else(|| Project { path: folder.to_owned(), ..Project::default() }))
    }

    pub fn title(&self) -> &'static str {
        match &self.page {
            Page::List => "AI Agents",
            Page::Choose(_) => "Choose an Agent",
            Page::Form(form) if form.editing.is_some() => "Edit Agent",
            Page::Form(_) => "Add Agent",
            Page::Delete(_) => "Delete Agent",
        }
    }

    /// The commands the page offers as buttons, in order, with whether each can run.
    pub fn actions(&self) -> Vec<Action> {
        let commands: &[(Command, &'static str)] = match &self.page {
            Page::List if self.project_entry().is_some_and(|p| p.local_only) => &[(Command::Add, "Add…"), (Command::Edit, "Edit…"), (Command::Test, "Test"),
                (Command::SetDefault, "Set Default"), (Command::Delete, "Delete…"), (Command::LocalOnly, "Allow Remote Agents"),
                (Command::ForgetConsent, "Forget Consent"), (Command::Reload, "Reload Agents"), (Command::Back, "Close")],
            Page::List => &[(Command::Add, "Add…"), (Command::Edit, "Edit…"), (Command::Test, "Test"), (Command::SetDefault, "Set Default"),
                (Command::Delete, "Delete…"), (Command::LocalOnly, "Local Agents Only"), (Command::ForgetConsent, "Forget Consent"),
                (Command::Reload, "Reload Agents"), (Command::Back, "Close")],
            Page::Choose(_) => &[(Command::Pick, "Set Up…"), (Command::LookLocal, "Look for Local Servers"), (Command::Manually, "Another Kind…"), (Command::Back, "Cancel")],
            Page::Form(form) if form.kind() != Kind::OpenAiCompatible => &[(Command::Test, "Test"), (Command::Save, "Save"), (Command::Back, "Cancel")],
            Page::Form(_) => &[(Command::ListModels, "List Models"), (Command::Test, "Test"), (Command::Save, "Save"), (Command::Back, "Cancel")],
            Page::Delete(_) => &[(Command::ConfirmDelete, "Delete"), (Command::Back, "Cancel")],
        };
        commands.iter().map(|(command, label)| Action { command: command.clone(), label, enabled: self.available(command) }).collect()
    }

    /// Whether `command` can run on this page now, or why not.
    pub fn available(&self, command: &Command) -> Result<(), String> {
        let selected = self.rows.get(self.selected);
        let need_row = || selected.map(|_| ()).ok_or_else(|| "Select an Agent first".to_owned());
        match (&self.page, command) {
            (_, Command::Back | Command::Up | Command::Down | Command::Select(_)) => Ok(()),
            (Page::List, Command::Add | Command::Reload) => Ok(()),
            (Page::List, Command::Edit | Command::Delete) => need_row(),
            (Page::List, Command::Test) => {
                need_row()?;
                if self.testing.is_some() { return Err("A Test is running".into()); }
                Ok(())
            }
            (Page::List, Command::SetDefault) => match selected {
                None => need_row(),
                Some(row) if row.default => Err(format!("{} is the default already", row.id)),
                Some(_) => Ok(()),
            },
            (Page::List, Command::LocalOnly) => self.project_entry().map(|_| ()).ok_or_else(|| "Open a project folder first".into()),
            (Page::List, Command::ForgetConsent) => match self.project_entry() {
                None => Err("Open a project folder first".into()),
                Some(p) if p.send_to.is_empty() => Err("This project has not agreed to send code anywhere".into()),
                Some(_) => Ok(()),
            },
            (Page::Delete(_), Command::ConfirmDelete) => Ok(()),
            (Page::Choose(choose), Command::Pick) => choose.options.get(choose.selected).map(|_| ()).ok_or_else(|| "Nothing was found to set up: add another kind".into()),
            (Page::Choose(choose), Command::LookLocal) => {
                if choose.looking { Err("Looking now".into()) } else if choose.looked { Err("Lenz looked already".into()) } else { Ok(()) }
            }
            (Page::Choose(_), Command::Manually) => Ok(()),
            (Page::Form(form), Command::Focus(i)) => if *i < form.fields.len() { Ok(()) } else { Err("No such field".into()) },
            (Page::Form(_), Command::FocusNext | Command::FocusPrev) => Ok(()),
            (Page::Form(form), Command::SetText(_)) => match form.focused().map(|f| &f.input) {
                Some(Input::Text | Input::Secret | Input::Number) => Ok(()),
                _ => Err("This field is chosen, not typed".into()),
            },
            (Page::Form(form), Command::Cycle(_)) => match form.focused() {
                Some(Field { input: Input::Choice(_), .. }) => Ok(()),
                Some(Field { id: FieldId::Model, .. }) if !form.models.is_empty() => Ok(()),
                _ => Err("This field is typed, not chosen".into()),
            },
            (Page::Form(form), Command::Test | Command::ListModels | Command::Save) => match form.busy {
                Some(Busy::Testing) => Err("A Test is running".into()),
                Some(Busy::Listing) => Err(format!("Lenz is asking {} for its models", if form.kind() == Kind::Pi { "pi" } else { "the endpoint" })),
                None if *command == Command::ListModels && !matches!(form.kind(), Kind::OpenAiCompatible | Kind::Pi) => Err("Only Pi and an OpenAI-compatible endpoint list models here".into()),
                None if *command == Command::ListModels && form.kind() == Kind::OpenAiCompatible && form.value(FieldId::BaseUrl).trim().is_empty() => Err("Give the base URL first".into()),
                None => Ok(()),
            },
            _ => Err("Not on this page".into()),
        }
    }

    /// Runs `command` when it is available; otherwise says why in the notice and changes nothing else.
    pub fn command(&mut self, command: Command, host: &dyn Host) -> Effect {
        if let Err(why) = self.available(&command) {
            self.notice = Some(Notice { text: why, error: true });
            return Effect::None;
        }
        match command {
            Command::Back => return self.back(host),
            Command::Up | Command::Down | Command::Select(_) => self.move_selection(&command),
            Command::Add => {
                self.notice = None;
                self.page = Page::Choose(self.choose(host));
            }
            Command::Edit => if let Some(agent) = self.selected_agent().cloned() { self.page = Page::Form(Form::edit(&agent)); },
            Command::Test => return self.test(host),
            Command::SetDefault => self.set_default(host),
            Command::Delete => if let Some(row) = self.rows.get(self.selected) { self.page = Page::Delete(row.id.clone()); },
            Command::ConfirmDelete => self.delete(host),
            Command::Reload => {
                self.reload(host);
                if self.notice.is_none() { self.notice = Some(Notice { text: format!("Read {} again", config::FILE), error: false }); }
            }
            Command::LocalOnly => if let Some(mut project) = self.project_entry() {
                project.local_only = !project.local_only;
                let said = if project.local_only { "Only local Agents run in this project now" } else { "Any Agent may run in this project now" };
                self.write_project(&project, said, host);
            },
            Command::ForgetConsent => if let Some(mut project) = self.project_entry() {
                project.send_to.clear();
                self.write_project(&project, "Lenz asks again before sending this project's code anywhere", host);
            },
            Command::Pick => if let Page::Choose(choose) = &self.page && let Some(option) = choose.options.get(choose.selected) {
                self.page = Page::Form(Form::add(option.agent.clone(), true));
            },
            Command::Manually => self.page = Page::Form(Form::add(Agent::new(&self.free_id("agent"), Kind::ClaudeCode), true)),
            Command::LookLocal => if let Page::Choose(choose) = &mut self.page {
                choose.looking = true;
                self.work += 1;
                return Effect::Job(Job { work: self.work, what: JobKind::Look { taken: self.config.agents.iter().map(|a| a.id.clone()).collect() } });
            },
            Command::Focus(i) => if let Page::Form(form) = &mut self.page { form.focus = i; },
            Command::FocusNext | Command::FocusPrev => if let Page::Form(form) = &mut self.page && !form.fields.is_empty() {
                let n = form.fields.len();
                form.focus = if command == Command::FocusNext { (form.focus + 1) % n } else { (form.focus + n - 1) % n };
            },
            Command::SetText(text) => if let Page::Form(form) = &mut self.page { form.set_text(text); },
            Command::Cycle(step) => if let Page::Form(form) = &mut self.page { form.cycle(step); },
            Command::ListModels => return self.list_models(host),
            Command::Save => self.save(host),
        }
        Effect::None
    }

    /// A finished job: shown when it is the latest of its kind, dropped otherwise.
    pub fn finished(&mut self, done: Done) {
        match done {
            Done::Test(work, result) if work == self.work => match &mut self.page {
                Page::Form(form) if form.busy == Some(Busy::Testing) => {
                    form.busy = None;
                    form.card = Some(result);
                }
                Page::List => if let Some(id) = self.testing.take() { self.tested = Some((id, result)); },
                _ => {}
            },
            Done::Models(work, result) if work == self.work => if let Page::Form(form) = &mut self.page && form.busy == Some(Busy::Listing) {
                form.busy = None;
                match result {
                    Ok(models) if models.is_empty() => form.error = Some(if form.kind() == Kind::Pi { "pi lists no models: set one up in pi first".into() } else { "The endpoint lists no models: type the model's name".into() }),
                    Ok(models) => {
                        // Pi's first model may run anywhere: the user picks.
                        if form.kind() != Kind::Pi && form.value(FieldId::Model).trim().is_empty() && let Some(first) = models.first() { form.set(FieldId::Model, first.clone()); }
                        let shown: Vec<&str> = models.iter().take(5).map(String::as_str).collect();
                        let more = if models.len() > 5 { format!(" and {} more", models.len() - 5) } else { String::new() };
                        form.hint(FieldId::Model, Some(format!("Listed: {}{more}; Page Up and Page Down change it", shown.join(", "))));
                        form.models = models;
                        form.error = None;
                    }
                    Err(why) => form.error = Some(why),
                }
            },
            Done::Look(work, found) if work == self.work => if let Page::Choose(choose) = &mut self.page {
                choose.looking = false;
                choose.looked = true;
                let none = found.is_empty();
                choose.options.extend(found);
                if none { self.notice = Some(Notice { text: "No server answers on the usual local ports".into(), error: false }); }
            },
            _ => {}
        }
    }

    /// Reads `agents.toml` again; its problems become the notice. The list Test card goes with the old settings.
    pub fn reload(&mut self, host: &dyn Host) {
        let selected = self.rows.get(self.selected).map(|r| r.id.clone());
        let (config, notice) = load(&self.paths.agents);
        self.config = config;
        self.notice = notice;
        self.tested = None;
        self.rows = rows(&self.config, Place { folder: self.folder.as_deref(), trusted: self.trusted }, host);
        self.selected = selected.and_then(|id| self.rows.iter().position(|r| r.id == id)).unwrap_or(0).min(self.rows.len().saturating_sub(1));
    }

    fn back(&mut self, host: &dyn Host) -> Effect {
        self.work += 1; // drops whatever the page was waiting for
        self.testing = None;
        let page = std::mem::replace(&mut self.page, Page::List);
        match page {
            Page::List => return Effect::Close,
            Page::Form(form) if form.from_choose && form.editing.is_none() => self.page = Page::Choose(self.choose(host)),
            Page::Choose(_) if self.starts_empty() => return Effect::Close,
            _ => {}
        }
        self.notice = None;
        Effect::None
    }

    fn choose(&self, host: &dyn Host) -> Choose {
        let taken: Vec<String> = self.config.agents.iter().map(|a| a.id.clone()).collect();
        Choose { options: trial::detect(&|n| host.program(n), &|n| host.env(n), &taken), selected: 0, looking: false, looked: false }
    }

    fn move_selection(&mut self, command: &Command) {
        let (selected, len) = match &mut self.page {
            Page::Choose(choose) => (&mut choose.selected, choose.options.len()),
            _ => (&mut self.selected, self.rows.len()),
        };
        if len == 0 { return; }
        *selected = match command {
            Command::Up => selected.saturating_sub(1),
            Command::Down => (*selected + 1).min(len - 1),
            Command::Select(i) => (*i).min(len - 1),
            _ => *selected,
        };
    }

    fn selected_agent(&self) -> Option<&Agent> { self.rows.get(self.selected).and_then(|r| self.config.agent(&r.id)) }

    fn free_id(&self, base: &str) -> String {
        (1..).map(|n| if n == 1 { base.to_owned() } else { format!("{base}-{n}") }).find(|id| self.config.agent(id).is_none()).unwrap_or_else(|| base.to_owned())
    }

    fn test(&mut self, host: &dyn Host) -> Effect {
        self.work += 1;
        let work = self.work;
        match &mut self.page {
            Page::Form(form) => {
                let stored = form.editing.as_deref().and_then(|id| self.config.agent(id)).cloned();
                match form.agent(&self.config) {
                    Ok(agent) => {
                        let key = form.key_for_test(&agent, stored.as_ref(), host);
                        form.busy = Some(Busy::Testing);
                        form.card = None;
                        Effect::Job(Job { work, what: JobKind::Test { agent, key } })
                    }
                    Err(()) => Effect::None,
                }
            }
            _ => {
                let Some(agent) = self.selected_agent().cloned() else { return Effect::None };
                let key = host.read_key(&agent).ok().flatten();
                self.testing = Some(agent.id.clone());
                self.tested = None;
                Effect::Job(Job { work, what: JobKind::Test { agent, key } })
            }
        }
    }

    fn list_models(&mut self, host: &dyn Host) -> Effect {
        self.work += 1;
        let work = self.work;
        let Page::Form(form) = &mut self.page else { return Effect::None };
        let agent = Agent { id: "models".into(), ..form.agent_loose() };
        let stored = form.editing.as_deref().and_then(|id| self.config.agent(id)).cloned();
        let key = form.key_for_test(&agent, stored.as_ref(), host);
        form.busy = Some(Busy::Listing);
        form.error = None;
        Effect::Job(Job { work, what: JobKind::Models { agent, key } })
    }

    fn set_default(&mut self, host: &dyn Host) {
        let Some(id) = self.rows.get(self.selected).map(|r| r.id.clone()) else { return };
        match store::set_default(&self.paths.agents, Some(&id)) {
            Ok(()) => {
                self.reload(host);
                self.notice = Some(Notice { text: format!("{id} is the default Agent"), error: false });
            }
            Err(why) => self.notice = Some(Notice { text: why, error: true }),
        }
    }

    fn write_project(&mut self, project: &Project, said: &str, host: &dyn Host) {
        match store::set_project(&self.paths.agents, project) {
            Ok(()) => {
                self.reload(host);
                self.notice = Some(Notice { text: said.into(), error: false });
            }
            Err(why) => self.notice = Some(Notice { text: why, error: true }),
        }
    }

    fn delete(&mut self, host: &dyn Host) {
        let Page::Delete(id) = std::mem::replace(&mut self.page, Page::List) else { return };
        let Some(agent) = self.config.agent(&id).cloned() else { return };
        // The key first: once the settings are gone nothing says where it was.
        if let Err(why) = host.forget_key(&agent) {
            self.notice = Some(Notice { text: format!("{id} was not deleted: its key could not be removed ({why})"), error: true });
            return;
        }
        match store::remove_agent(&self.paths.agents, &id) {
            Ok(()) => {
                self.reload(host);
                self.notice = Some(Notice { text: format!("Deleted {id}"), error: false });
            }
            Err(why) => self.notice = Some(Notice { text: why, error: true }),
        }
    }

    fn save(&mut self, host: &dyn Host) {
        let Page::Form(form) = &mut self.page else { return };
        let Ok(agent) = form.agent(&self.config) else { return };
        let old = form.editing.as_deref().and_then(|id| self.config.agent(id)).cloned();
        let typed = form.value(FieldId::Key).to_owned();
        match commit(&self.paths, &self.config, old.as_ref(), &agent, &typed, host) {
            Ok(()) => {
                let first = self.config.default.is_none();
                if first && let Err(why) = store::set_default(&self.paths.agents, Some(&agent.id)) {
                    self.notice = Some(Notice { text: why, error: true });
                }
                self.page = Page::List;
                self.reload(host);
                self.selected = self.rows.iter().position(|r| r.id == agent.id).unwrap_or(0);
                let default = if first { "; it is the default Agent" } else { "" };
                self.notice = Some(Notice { text: format!("Saved {}{default}", agent.id), error: false });
            }
            Err(why) => form.error = Some(why),
        }
    }
}

/// `agents.toml`'s Agents, and a notice for what it could not use. A missing file is no Agents and no notice.
pub fn load(file: &Path) -> (Config, Option<Notice>) {
    match config::load(file) {
        Ok((config, problems)) if problems.is_empty() => (config, None),
        Ok((config, problems)) => {
            let text = format!("{} has {} problem(s), skipped: {}", config::FILE, problems.len(), problems.join("; "));
            (config, Some(Notice { text, error: true }))
        }
        Err(why) => (Config::default(), Some(Notice { text: why, error: true })),
    }
}

/// Each Agent's row: its status at `place`.
pub fn rows(config: &Config, place: Place<'_>, host: &dyn Host) -> Vec<Row> {
    let program = |name: &str| host.program(name);
    let has_key = |agent: &Agent| host.read_key(agent).map(|key| key.is_some());
    let probe = Probe { program: &program, has_key: &has_key };
    config.agents.iter().map(|agent| Row {
        id: agent.id.clone(), kind: agent.kind, model: agent.model.clone(),
        status: status::check(agent, config.unavailable(agent, place), &probe),
        default: config.default.as_deref() == Some(agent.id.as_str()), locality: agent.locality(),
    }).collect()
}

/// Writes `agent`, replacing `old` (renamed when its id changed), and stores `typed` as its key when given.
fn commit(paths: &Paths, config: &Config, old: Option<&Agent>, agent: &Agent, typed: &str, host: &dyn Host) -> Result<(), String> {
    let renamed = old.filter(|o| o.id != agent.id);
    // A key to move: renamed, or kept but stored elsewhere now.
    let moving = match old {
        Some(o) if typed.is_empty() && (o.id != agent.id || o.key != agent.key) && stores(&o.key) && stores(&agent.key) => host.read_key(o)?,
        _ => None,
    };
    store::put_agent(&paths.agents, agent)?;
    let key = if typed.is_empty() { moving.as_deref() } else { Some(typed) };
    if let Some(key) = key && stores(&agent.key) {
        host.write_key(agent, key)?;
    }
    if let Some(old) = old && (old.id != agent.id || (old.key != agent.key && stores(&old.key))) {
        host.forget_key(old)?;
    }
    if let Some(old) = renamed {
        if config.default.as_deref() == Some(old.id.as_str()) { store::set_default(&paths.agents, Some(&agent.id))?; }
        for (feature, id) in &config.routing {
            if *id == old.id { store::set_route(&paths.agents, *feature, Some(&agent.id))?; }
        }
        for project in config.projects.iter().filter(|p| p.default.as_deref() == Some(old.id.as_str())) {
            store::set_project(&paths.agents, &Project { default: Some(agent.id.clone()), ..project.clone() })?;
        }
        store::remove_agent(&paths.agents, &old.id)?;
    }
    Ok(())
}

/// A key the secret store holds for the Agent (the keyring or `secrets.toml`).
fn stores(key: &Key) -> bool { matches!(key, Key::Keyring | Key::Plaintext) }

impl Form {
    fn add(agent: Agent, from_choose: bool) -> Form {
        let mut form = Form { editing: None, fields: vec![], focus: 0, card: None, busy: None, error: None, models: vec![], from_choose };
        form.lay_out(&agent, false);
        form.focus = form.fields.iter().position(|f| f.id == FieldId::Name).unwrap_or(0);
        form
    }

    fn edit(agent: &Agent) -> Form {
        let mut form = Form { editing: Some(agent.id.clone()), fields: vec![], focus: 0, card: None, busy: None, error: None, models: vec![], from_choose: false };
        form.lay_out(agent, true);
        form.focus = form.fields.iter().position(|f| f.id == FieldId::Name).unwrap_or(0);
        if agent.key != Key::None && !matches!(agent.key, Key::Env(_)) {
            form.hint(FieldId::Key, Some("Leave empty to keep the stored key".into()));
        }
        form
    }

    pub fn kind(&self) -> Kind {
        Kind::ALL.into_iter().find(|k| k.label() == self.value(FieldId::Kind)).unwrap_or(Kind::ClaudeCode)
    }

    pub fn focused(&self) -> Option<&Field> { self.fields.get(self.focus) }

    pub fn value(&self, id: FieldId) -> &str { self.fields.iter().find(|f| f.id == id).map_or("", |f| f.value.as_str()) }

    fn set(&mut self, id: FieldId, value: String) { if let Some(f) = self.fields.iter_mut().find(|f| f.id == id) { f.value = value; } }

    fn hint(&mut self, id: FieldId, hint: Option<String>) { if let Some(f) = self.fields.iter_mut().find(|f| f.id == id) { f.hint = hint; } }

    /// The fields `agent`'s kind takes, filled from it; the kind is fixed when editing.
    fn lay_out(&mut self, agent: &Agent, editing: bool) {
        let kind = agent.kind;
        let field = |id, label, value: String, input| Field { id, label, value, input, hint: None, error: None };
        let kinds: Vec<&'static str> = Kind::ALL.iter().map(|k| k.label()).collect();
        let mut fields = vec![
            field(FieldId::Kind, "Kind", kind.label().into(), if editing { Input::Fixed } else { Input::Choice(kinds) }),
            field(FieldId::Name, "Name", agent.id.clone(), Input::Text),
        ];
        let store = match &agent.key { Key::None => KeyStore::None, Key::Keyring => KeyStore::Keyring, Key::Plaintext => KeyStore::Plaintext, Key::Env(_) => KeyStore::Env };
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        match kind {
            Kind::ClaudeCode | Kind::Codex | Kind::Pi => {
                let mut command = field(FieldId::Command, "Command", text(&agent.command), Input::Text);
                command.hint = Some(format!("A program on PATH or a path; empty runs {}", kind.default_command().unwrap_or_default()));
                fields.push(command);
                let mut model = field(FieldId::Model, "Model", text(&agent.model), Input::Text);
                model.hint = Some(if kind == Kind::Pi { "Provider and name, as List Models shows them; add :low for shorter thinking".into() } else { format!("Empty uses {}'s own default", kind.label()) });
                fields.push(model);
            }
            Kind::OpenAiCompatible => {
                let url = text(&agent.base_url);
                let preset = PRESETS.iter().find(|(_, u, _)| !u.is_empty() && *u == url).map_or("Custom", |(label, _, _)| label);
                fields.push(field(FieldId::Preset, "Preset", preset.into(), Input::Choice(PRESETS.iter().map(|(l, _, _)| *l).collect())));
                fields.push(field(FieldId::BaseUrl, "Base URL", url, Input::Text));
                fields.push(field(FieldId::Model, "Model", text(&agent.model), Input::Text));
                let mut context = field(FieldId::Context, "Context window", agent.context.map(|c| c.to_string()).unwrap_or_default(), Input::Number);
                context.hint = Some("Tokens, when the endpoint does not say; may be empty".into());
                fields.push(context);
                let mode = match agent.mode { None => MODES[0], Some(Mode::Explore) => MODES[1], Some(Mode::Guided) => MODES[2] };
                fields.push(field(FieldId::Mode, "Works as", mode.into(), Input::Choice(MODES.to_vec())));
            }
            Kind::Anthropic => {
                let mut url = field(FieldId::BaseUrl, "Base URL", text(&agent.base_url), Input::Text);
                url.hint = Some(format!("Empty uses {}", config::ANTHROPIC_URL));
                fields.push(url);
                let mut model = field(FieldId::Model, "Model", text(&agent.model), Input::Text);
                model.hint = Some("Empty uses Lenz's default model".into());
                fields.push(model);
            }
        }
        if !kind.is_cli() {
            let label = KEY_STORES.iter().find(|(s, _)| *s == store).map_or("No key", |(_, l)| l);
            fields.push(field(FieldId::KeyStore, "API key", label.into(), Input::Choice(KEY_STORES.iter().map(|(_, l)| *l).collect())));
            match store {
                KeyStore::Keyring | KeyStore::Plaintext => fields.push(field(FieldId::Key, "Key", String::new(), Input::Secret)),
                KeyStore::Env => {
                    let name = if let Key::Env(name) = &agent.key { name.clone() } else { String::new() };
                    fields.push(field(FieldId::KeyEnv, "Variable", name, Input::Text));
                }
                KeyStore::None => {}
            }
        }
        let mut tokens = field(FieldId::Tokens, "Token limit per question", agent.max_question_tokens.to_string(), Input::Number);
        tokens.hint = Some(format!("A question stops after this many new tokens, keeping its partial result; default {}", trial::thousands(DEFAULT_QUESTION_TOKENS)));
        fields.push(tokens);
        // Values typed before a re-layout carry over by field.
        for f in &mut fields {
            if let Some(old) = self.fields.iter().find(|o| o.id == f.id && o.input == f.input && !matches!(f.input, Input::Choice(_) | Input::Fixed)) {
                f.value = old.value.clone();
                f.hint = old.hint.clone().or(f.hint.take());
            }
        }
        if store == KeyStore::Plaintext && let Some(f) = fields.iter_mut().find(|f| f.id == FieldId::KeyStore) {
            f.hint = Some(secrets::PLAINTEXT.into());
        }
        let focus = self.fields.get(self.focus).map(|f| f.id);
        self.fields = fields;
        if let Some(focus) = focus && let Some(i) = self.fields.iter().position(|f| f.id == focus) { self.focus = i; }
        self.focus = self.focus.min(self.fields.len().saturating_sub(1));
    }

    fn set_text(&mut self, text: String) {
        let Some(field) = self.fields.get_mut(self.focus) else { return };
        field.value = text;
        field.error = None;
        if field.id == FieldId::BaseUrl {
            let url = field.value.trim().to_owned();
            let preset = PRESETS.iter().find(|(_, u, _)| !u.is_empty() && *u == url).map_or("Custom", |(label, _, _)| label);
            self.set(FieldId::Preset, preset.into());
        }
        self.card = None;
    }

    fn cycle(&mut self, step: i32) {
        let Some(field) = self.fields.get(self.focus) else { return };
        let options: Vec<String> = match &field.input {
            Input::Choice(options) => options.iter().map(|o| (*o).to_owned()).collect(),
            _ if field.id == FieldId::Model => self.models.clone(),
            _ => return,
        };
        if options.is_empty() { return; }
        let at = options.iter().position(|o| *o == field.value).map_or(if step > 0 { -1 } else { 0 }, |i| i as i64);
        let n = options.len() as i64;
        let next = options.get(usize::try_from((at + i64::from(step)).rem_euclid(n)).unwrap_or(0)).cloned().unwrap_or_default();
        let id = field.id;
        self.set(id, next.clone());
        self.card = None;
        match id {
            FieldId::Kind => {
                let mut agent = self.agent_loose();
                agent.kind = self.kind();
                agent.key = Key::default_for(agent.kind);
                agent.mode = None;
                agent.base_url = None;
                self.lay_out(&agent, false);
            }
            FieldId::Preset => if let Some((_, url, store)) = PRESETS.iter().find(|(l, _, _)| *l == next) {
                if !url.is_empty() { self.set(FieldId::BaseUrl, (*url).to_owned()); }
                let mut agent = self.agent_loose();
                agent.key = store_key(*store, "");
                self.lay_out(&agent, self.editing.is_some());
                self.models.clear();
            },
            FieldId::KeyStore => {
                let agent = self.agent_loose();
                self.lay_out(&agent, self.editing.is_some());
                if let Some(i) = self.fields.iter().position(|f| f.id == FieldId::KeyStore) { self.focus = i; }
            }
            _ => {}
        }
    }

    /// Where the form keeps the key, as a setting.
    fn key_store_setting(&self) -> Key {
        let store = KEY_STORES.iter().find(|(_, l)| *l == self.value(FieldId::KeyStore)).map_or(KeyStore::None, |(s, _)| *s);
        store_key(store, self.value(FieldId::KeyEnv).trim())
    }

    /// The form as an Agent, without checks: for re-laying it out.
    fn agent_loose(&self) -> Agent {
        let kind = self.kind();
        let text = |id| Some(self.value(id).trim().to_owned()).filter(|v| !v.is_empty());
        Agent {
            id: self.value(FieldId::Name).trim().to_owned(), kind, command: text(FieldId::Command), base_url: text(FieldId::BaseUrl),
            model: text(FieldId::Model), context: self.value(FieldId::Context).trim().parse().ok(),
            mode: match MODES.iter().position(|m| *m == self.value(FieldId::Mode)) { Some(1) => Some(Mode::Explore), Some(2) => Some(Mode::Guided), _ => None },
            key: if kind.is_cli() { Key::None } else { self.key_store_setting() },
            max_question_tokens: self.value(FieldId::Tokens).trim().replace(',', "").parse().unwrap_or(DEFAULT_QUESTION_TOKENS),
        }
    }

    /// The form as an Agent, each field checked; problems go on their fields.
    fn agent(&mut self, config: &Config) -> Result<Agent, ()> {
        let agent = self.agent_loose();
        let mut errors: Vec<(FieldId, String)> = vec![];
        if !config::valid_id(&agent.id) {
            errors.push((FieldId::Name, "Use letters, digits, - and _ (at most 64)".into()));
        } else if self.editing.as_deref() != Some(agent.id.as_str()) && config.agent(&agent.id).is_some() {
            errors.push((FieldId::Name, format!("{} is taken by another Agent", agent.id)));
        }
        if agent.kind == Kind::OpenAiCompatible {
            match agent.base_url.as_deref() {
                None => errors.push((FieldId::BaseUrl, "Give the endpoint's address, like http://127.0.0.1:11434/v1".into())),
                Some(url) if !url.starts_with("http://") && !url.starts_with("https://") => errors.push((FieldId::BaseUrl, "Start it with http:// or https://".into())),
                Some(_) => {}
            }
            if agent.model.is_none() { errors.push((FieldId::Model, "Name the model, or List Models".into())); }
        }
        if agent.lacks_pi_model() { errors.push((FieldId::Model, "Name the provider and the model, or List Models".into())); }
        if agent.kind == Kind::Anthropic && let Some(url) = agent.base_url.as_deref() && !url.starts_with("https://") && !url.starts_with("http://") {
            errors.push((FieldId::BaseUrl, "Start it with https://".into()));
        }
        if !self.value(FieldId::Context).trim().is_empty() && agent.context.is_none_or(|c| c == 0) {
            errors.push((FieldId::Context, "A number of tokens, or empty".into()));
        }
        match self.value(FieldId::Tokens).trim().replace(',', "").parse::<u64>() {
            Ok(n) if n >= 1000 => {}
            _ => errors.push((FieldId::Tokens, "A number of tokens, at least 1,000".into())),
        }
        if let Key::Env(name) = &agent.key && !config::valid_variable(name) {
            errors.push((FieldId::KeyEnv, "Name an environment variable: letters, digits and _".into()));
        }
        for f in &mut self.fields { f.error = errors.iter().find(|(id, _)| *id == f.id).map(|(_, e)| e.clone()); }
        self.error = None;
        if let Some(first) = self.fields.iter().position(|f| f.error.is_some()) {
            self.focus = first;
            return Err(());
        }
        Ok(agent)
    }

    /// The key a Test or model list uses: the one typed, else the stored one when its place has not changed.
    fn key_for_test(&self, agent: &Agent, stored: Option<&Agent>, host: &dyn Host) -> Option<String> {
        let typed = self.value(FieldId::Key);
        if !typed.is_empty() { return Some(typed.to_owned()); }
        match &agent.key {
            Key::Env(_) => host.read_key(agent).ok().flatten(),
            Key::None => None,
            _ => stored.filter(|s| s.key == agent.key).and_then(|s| host.read_key(s).ok().flatten()),
        }
    }
}

fn store_key(store: KeyStore, env: &str) -> Key {
    match store {
        KeyStore::None => Key::None,
        KeyStore::Keyring => Key::Keyring,
        KeyStore::Plaintext => Key::Plaintext,
        KeyStore::Env => Key::Env(env.to_owned()),
    }
}

/// The Agent a project's AI commands ask by default (the project's, the default, or the only one) and whether it
/// keeps code on this computer: the status bar's item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    pub id: String,
    pub kind: Kind,
    /// [`Agent::locality`].
    pub locality: Option<&'static str>,
    /// Why it cannot run in this project, when it cannot.
    pub unavailable: Option<&'static str>,
}

impl Active {
    pub fn of(config: &Config, place: Place<'_>) -> Option<Active> {
        let project = place.folder.and_then(|f| config.project(f)).and_then(|p| p.default.as_deref());
        let sole = match config.agents.as_slice() { [only] => Some(only.id.as_str()), _ => None };
        let agent = project.or(config.default.as_deref()).or(sole).and_then(|id| config.agent(id))?;
        Some(Active { id: agent.id.clone(), kind: agent.kind, locality: agent.locality(), unavailable: config.unavailable(agent, place) })
    }

    /// `claude · remote`.
    pub fn label(&self) -> String { self.locality.map_or_else(|| self.id.clone(), |locality| format!("{} · {locality}", self.id)) }
}

#[cfg(test)]
mod tests;
