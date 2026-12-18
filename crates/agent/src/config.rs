//! `agents.toml`: the Agents Lenz can ask, which one each feature uses, and per-project choices. Read when an AI
//! command or the AI Agents dialog needs it, never at startup. Every problem is reported per entry and that entry
//! (or setting) is skipped; only a file that is not TOML at all fails as a whole. A key's value is never here: an
//! Agent names where its key lives ([`Key`]).
//!
//! ```toml
//! default = "claude"
//!
//! [agents.claude]
//! kind = "claude-code"           # claude-code | codex | pi | openai-compatible | anthropic
//! model = "opus"                 # optional for Claude Code and Codex
//!
//! [agents.pi]
//! kind = "pi"
//! model = "ollama/qwen3:8b:low"  # provider/model as `pi --list-models` shows them; a thinking level may follow
//!
//! [agents.local]
//! kind = "openai-compatible"
//! base_url = "http://localhost:11434/v1"
//! model = "qwen3-coder"
//! context = 32768                # optional: the model's context window in tokens
//! mode = "guided"                # optional: explore (tool calls) or guided (one structured answer); Test decides
//! key = "none"                   # keyring | plaintext | none; or api_key_env = "VARIABLE"
//! max_question_tokens = 100000   # optional; the default is DEFAULT_QUESTION_TOKENS
//!
//! [routing]                      # optional: a feature's Agent (lineage, sketch, chat) instead of the default
//! sketch = "local"
//!
//! [projects."/home/me/work/shop"] # the project folder's real path; the nearest one holding a folder applies
//! default = "local"
//! local_only = true
//! send_to = ["openrouter.ai"]     # where code may go, agreed in the first send's confirmation (Agent::destination)
//! ```
use std::path::{Path, PathBuf};

/// The settings file's name in Lenz's shared config folder.
pub const FILE: &str = "agents.toml";

/// The new tokens ([`crate::endpoint::Usage::total`]) one question may use, across all its turns, when an Agent sets no `max_question_tokens`.
pub const DEFAULT_QUESTION_TOKENS: u64 = 200_000;

/// Lenz's shared config folder, `$XDG_CONFIG_HOME/lenz`, beside `settings.toml`; none without a home folder.
/// Relative values are ignored, as for the other Lenz folders.
pub fn dir() -> Option<PathBuf> {
    let base = lenz_content::dirs::xdg("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).map(|h| h.join(".config")))?;
    Some(base.join("lenz"))
}

/// `$XDG_CONFIG_HOME/lenz/agents.toml`.
pub fn path() -> Option<PathBuf> { dir().map(|d| d.join(FILE)) }

/// How Lenz talks to an Agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The `claude` command-line agent, run headless with Lenz's tools only.
    ClaudeCode,
    /// The `codex` command-line agent, run headless with Lenz's tools only.
    Codex,
    /// The `pi` command-line agent, run headless with Lenz's tools only: any model pi is set up with, one on this
    /// computer too.
    Pi,
    /// Any endpoint speaking OpenAI's chat completions with tool calls: OpenRouter, Ollama, LM Studio, vLLM, …
    OpenAiCompatible,
    /// Anthropic's Messages API.
    Anthropic,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::ClaudeCode, Kind::Codex, Kind::Pi, Kind::OpenAiCompatible, Kind::Anthropic];

    /// The `kind` value in `agents.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "claude-code",
            Kind::Codex => "codex",
            Kind::Pi => "pi",
            Kind::OpenAiCompatible => "openai-compatible",
            Kind::Anthropic => "anthropic",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> { Kind::ALL.into_iter().find(|k| k.key() == key) }

    pub fn label(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "Claude Code",
            Kind::Codex => "Codex",
            Kind::Pi => "Pi",
            Kind::OpenAiCompatible => "OpenAI-compatible endpoint",
            Kind::Anthropic => "Anthropic API",
        }
    }

    /// A command-line agent that signs in on its own; the others are endpoints Lenz calls with a key.
    pub fn is_cli(self) -> bool { matches!(self, Kind::ClaudeCode | Kind::Codex | Kind::Pi) }

    /// The program a command-line agent runs when its `command` is unset.
    pub fn default_command(self) -> Option<&'static str> {
        match self {
            Kind::ClaudeCode => Some("claude"),
            Kind::Codex => Some("codex"),
            Kind::Pi => Some("pi"),
            Kind::OpenAiCompatible | Kind::Anthropic => None,
        }
    }

    /// The settings an Agent of this kind takes, besides `kind`.
    fn settings(self) -> &'static [&'static str] {
        if self.is_cli() { &["command", "model", "max_question_tokens"] }
        else { &["base_url", "model", "context", "mode", "key", "api_key_env", "max_question_tokens"] }
    }
}

/// Where an endpoint Agent's key lives. Never the key itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// No key: a local server, or a command-line agent, which signs in on its own.
    None,
    /// The OS keyring, under [`crate::secrets::SERVICE`] and the Agent's id.
    Keyring,
    /// `secrets.toml` beside `agents.toml`, readable by the user alone.
    Plaintext,
    /// The named environment variable.
    Env(String),
}

impl Key {
    /// The `key` value in `agents.toml`; none for [`Key::Env`], written as `api_key_env`.
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Key::None => Some("none"),
            Key::Keyring => Some("keyring"),
            Key::Plaintext => Some("plaintext"),
            Key::Env(_) => None,
        }
    }

    fn from_key(key: &str) -> Option<Key> {
        match key {
            "none" => Some(Key::None),
            "keyring" => Some(Key::Keyring),
            "plaintext" => Some(Key::Plaintext),
            _ => None,
        }
    }

    /// Where a key lives when the file says nothing: Anthropic's API always needs one, in the keyring.
    pub fn default_for(kind: Kind) -> Key { if kind == Kind::Anthropic { Key::Keyring } else { Key::None } }
}

/// One Agent Lenz can ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    /// Its name in `agents.toml`: letters, digits, `-` and `_`.
    pub id: String,
    pub kind: Kind,
    /// A command-line agent's program, a name on `PATH` or a path; none runs [`Kind::default_command`].
    pub command: Option<String>,
    /// An endpoint's base URL; required for [`Kind::OpenAiCompatible`]. Anthropic's defaults to [`ANTHROPIC_URL`].
    pub base_url: Option<String>,
    /// The model; required for [`Kind::OpenAiCompatible`] and [`Kind::Pi`], the agent's own default otherwise.
    pub model: Option<String>,
    /// An endpoint model's context window in tokens, when the endpoint does not say.
    pub context: Option<u64>,
    /// An endpoint's way of working, when the user chose one; otherwise what its Test found.
    pub mode: Option<Mode>,
    pub key: Key,
    /// The most tokens one question may use, across its turns.
    pub max_question_tokens: u64,
}

/// How an endpoint Agent works through a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// It calls Lenz's tools over several turns, reading what it needs.
    Explore,
    /// It is given what Lenz gathered (a Context Pack) and answers in one or two structured calls: for models
    /// without dependable tool calling.
    Guided,
}

impl Mode {
    pub fn key(self) -> &'static str { match self { Mode::Explore => "explore", Mode::Guided => "guided" } }
    pub fn from_key(key: &str) -> Option<Mode> { [Mode::Explore, Mode::Guided].into_iter().find(|m| m.key() == key) }
}

/// Anthropic's API when an Anthropic Agent sets no `base_url`.
pub const ANTHROPIC_URL: &str = "https://api.anthropic.com";

impl Agent {
    /// An Agent of `kind` with every optional setting unset.
    pub fn new(id: &str, kind: Kind) -> Agent {
        Agent { id: id.to_owned(), kind, command: None, base_url: None, model: None, context: None, mode: None, key: Key::default_for(kind),
            max_question_tokens: DEFAULT_QUESTION_TOKENS }
    }

    /// The program a command-line agent runs; none for an endpoint.
    pub fn program(&self) -> Option<&str> { self.command.as_deref().or(self.kind.default_command()) }

    /// The endpoint Lenz calls; none for a command-line agent.
    pub fn url(&self) -> Option<&str> {
        match self.kind {
            Kind::OpenAiCompatible => self.base_url.as_deref(),
            Kind::Anthropic => Some(self.base_url.as_deref().unwrap_or(ANTHROPIC_URL)),
            Kind::ClaudeCode | Kind::Codex | Kind::Pi => None,
        }
    }

    /// Code sent to this Agent stays on this computer: an endpoint on a loopback address. A command-line agent
    /// and Anthropic's API send it to a provider, whatever their settings.
    pub fn is_local(&self) -> bool { self.kind == Kind::OpenAiCompatible && self.url().is_some_and(loopback) }

    /// Where it runs, for the user; none for Pi, whose model may be on this computer or anywhere else. It counts as
    /// remote then.
    pub fn locality(&self) -> Option<&'static str> {
        if self.kind == Kind::Pi { None } else if self.is_local() { Some("local") } else { Some("remote") }
    }

    /// Where code sent to this Agent goes, as a project's `send_to` names it: the command-line agent (it decides
    /// its provider), with Pi's model, or the endpoint's host, lowercased. A renamed Agent keeps it; a changed endpoint
    /// or Pi model does not.
    pub fn destination(&self) -> String {
        match self.kind {
            Kind::ClaudeCode | Kind::Codex => self.kind.key().to_owned(),
            Kind::Pi => format!("pi {}", self.pi_model()),
            Kind::OpenAiCompatible | Kind::Anthropic => self.url().map(host).unwrap_or_default().to_ascii_lowercase(),
        }
    }

    /// The destination in a sentence: "Claude Code, which sends it to Anthropic", "the endpoint at openrouter.ai".
    pub fn destination_text(&self) -> String {
        match self.kind {
            Kind::ClaudeCode => "Claude Code, which sends it to Anthropic".into(),
            Kind::Codex => "Codex, which sends it to OpenAI".into(),
            Kind::Pi => format!("Pi, which sends it to {} (Lenz cannot tell whether that model runs on this computer)", self.pi_model()),
            Kind::Anthropic => format!("Anthropic's API at {}", self.destination()),
            Kind::OpenAiCompatible => format!("the endpoint at {}", self.destination()),
        }
    }
}

impl Agent {
    fn pi_model(&self) -> &str { crate::cli::pi::model(self.model.as_deref().unwrap_or_default()) }

    /// Whether a Pi Agent names the model it asks. Pi's own default, or its best match for a part of a name, may run
    /// anywhere.
    pub(crate) fn lacks_pi_model(&self) -> bool { self.kind == Kind::Pi && !self.model.as_deref().is_some_and(crate::cli::pi::names_a_model) }
}

/// `url`'s host (no user, port or brackets).
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    }
}

/// Whether `url`'s host is this computer: `localhost`, `127.0.0.0/8` or `::1`.
fn loopback(url: &str) -> bool {
    if !url.contains("://") { return false; }
    let host = host(url);
    if host.eq_ignore_ascii_case("localhost") { return true; }
    host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// A feature that asks an Agent, and can be routed to its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    Lineage,
    Sketch,
    Chat,
}

impl Feature {
    pub const ALL: [Feature; 3] = [Feature::Lineage, Feature::Sketch, Feature::Chat];

    /// Its key under `[routing]`.
    pub fn key(self) -> &'static str {
        match self {
            Feature::Lineage => "lineage",
            Feature::Sketch => "sketch",
            Feature::Chat => "chat",
        }
    }

    pub fn from_key(key: &str) -> Option<Feature> { Feature::ALL.into_iter().find(|f| f.key() == key) }

    pub fn label(self) -> &'static str {
        match self {
            Feature::Lineage => "Lineage",
            Feature::Sketch => "Sketch",
            Feature::Chat => "Chat",
        }
    }
}

/// A project folder's own choices.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Project {
    /// The folder's real path (symlinks resolved), as Lenz writes it.
    pub path: PathBuf,
    /// Its Agent for every feature, over `[routing]` and the default.
    pub default: Option<String>,
    /// Only Agents whose code stays on this computer may run here ([`Agent::is_local`]).
    pub local_only: bool,
    /// The remote destinations ([`Agent::destination`]) the user agreed to send this project's code to, in order.
    pub send_to: Vec<String>,
}

/// `agents.toml` as read: only its valid entries.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Config {
    pub agents: Vec<Agent>,
    pub default: Option<String>,
    pub routing: Vec<(Feature, String)>,
    pub projects: Vec<Project>,
}

/// Reads `file`; a missing file is an empty setup. Err: the file cannot be read or is not TOML.
pub fn load(file: &Path) -> Result<(Config, Vec<String>), String> {
    match std::fs::read_to_string(file) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Config::default(), vec![])),
        Err(e) => Err(format!("{FILE} cannot be read: {e}")),
    }
}

/// The valid entries of `text` and a problem for each one skipped.
pub fn parse(text: &str) -> Result<(Config, Vec<String>), String> {
    let doc: toml::Table = toml::from_str(text).map_err(|e| format!("{FILE} has an error: {}", e.message()))?;
    let mut problems = vec![];
    let mut config = Config::default();
    if let Some(agents) = doc.get("agents") {
        match agents.as_table() {
            Some(agents) => config.agents = agents.iter().filter_map(|(id, value)| agent(id, value, &mut problems)).collect(),
            None => problems.push("agents: expected tables such as [agents.claude]".into()),
        }
    }
    let known = |id: &str| config.agents.iter().any(|a| a.id == id);
    if let Some(value) = doc.get("default") {
        match value.as_str() {
            Some(id) if known(id) => config.default = Some(id.to_owned()),
            Some(id) => problems.push(format!("default: {}", missing(id))),
            None => problems.push("default: expected an Agent's name".into()),
        }
    }
    if let Some(routing) = doc.get("routing") {
        match routing.as_table() {
            Some(routing) => for (key, value) in routing {
                let place = format!("routing.{key}");
                match (Feature::from_key(key), value.as_str()) {
                    (None, _) => problems.push(format!("{place}: Lenz has no feature named {key}; it is ignored")),
                    (Some(_), None) => problems.push(format!("{place}: expected an Agent's name")),
                    (Some(_), Some(id)) if !known(id) => problems.push(format!("{place}: {}", missing(id))),
                    (Some(feature), Some(id)) => config.routing.push((feature, id.to_owned())),
                }
            },
            None => problems.push("routing: expected a table of features and Agent names".into()),
        }
    }
    if let Some(projects) = doc.get("projects") {
        match projects.as_table() {
            Some(projects) => config.projects = projects.iter().filter_map(|(path, value)| project(path, value, &known, &mut problems)).collect(),
            None => problems.push("projects: expected tables such as [projects.\"/path/to/project\"]".into()),
        }
    }
    for key in doc.keys().filter(|k| !["agents", "default", "routing", "projects"].contains(&k.as_str())) {
        problems.push(format!("{key}: not a setting of {FILE}; it is ignored"));
    }
    Ok((config, problems))
}

fn missing(id: &str) -> String { format!("no Agent is named {id}") }

/// Agent `id`, or none with the reason it cannot run in `problems`. A setting another kind takes is only noted.
fn agent(id: &str, value: &toml::Value, problems: &mut Vec<String>) -> Option<Agent> {
    let mut fail = |why: String| { problems.push(format!("{id}: {why}")); None };
    if !valid_id(id) { return fail("a name has only letters, digits, - and _".into()); }
    let Some(table) = value.as_table() else { return fail("expected a table of settings".into()) };
    let kind = match table.get("kind").map(|k| k.as_str().and_then(Kind::from_key)) {
        None => return fail("missing kind (claude-code, codex, pi, openai-compatible or anthropic)".into()),
        Some(None) => return fail("kind is one of claude-code, codex, pi, openai-compatible and anthropic".into()),
        Some(Some(kind)) => kind,
    };
    let mut agent = Agent::new(id, kind);
    let mut notes = vec![];
    for (key, value) in table {
        if key == "kind" { continue; }
        if !kind.settings().contains(&key.as_str()) {
            notes.push(format!("{id}: {key} is not a setting of a {} Agent; it is ignored", kind.label()));
            continue;
        }
        let text = || value.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).ok_or(format!("{key} expects text"));
        let count = || value.as_integer().and_then(|n| u64::try_from(n).ok()).filter(|&n| n > 0).ok_or(format!("{key} expects a positive whole number"));
        let read = match key.as_str() {
            "command" => text().map(|t| agent.command = Some(t)),
            "base_url" => text().and_then(|t| if t.starts_with("http://") || t.starts_with("https://") { agent.base_url = Some(t); Ok(()) }
                else { Err("base_url starts with http:// or https://".into()) }),
            "model" => text().map(|t| agent.model = Some(t)),
            "context" => count().map(|n| agent.context = Some(n)),
            "mode" => match value.as_str().and_then(Mode::from_key) {
                Some(mode) => { agent.mode = Some(mode); Ok(()) }
                None => Err("mode is explore or guided".into()),
            },
            "max_question_tokens" => count().map(|n| agent.max_question_tokens = n),
            "key" => match value.as_str().and_then(Key::from_key) {
                Some(key) if table.contains_key("api_key_env") => Err(format!("key and api_key_env both say where the key is; keep one (key = \"{}\" here)", key.key().unwrap_or_default())),
                Some(key) => { agent.key = key; Ok(()) }
                None => Err("key is one of keyring, plaintext and none".into()),
            },
            "api_key_env" => text().and_then(|t| if valid_variable(&t) { agent.key = Key::Env(t); Ok(()) }
                else { Err("api_key_env names an environment variable: letters, digits and _".into()) }),
            _ => Ok(()),
        };
        if let Err(why) = read { return fail(why); }
    }
    if kind == Kind::OpenAiCompatible && agent.base_url.is_none() { return fail("an OpenAI-compatible Agent needs a base_url".into()); }
    if kind == Kind::OpenAiCompatible && agent.model.is_none() { return fail("an OpenAI-compatible Agent needs a model".into()); }
    if agent.lacks_pi_model() { return fail("a Pi Agent needs a model: its provider and name, as pi --list-models shows them, such as ollama/qwen3:8b".into()); }
    if kind == Kind::Anthropic && agent.key == Key::None { return fail("Anthropic's API needs a key: keyring, plaintext or api_key_env".into()); }
    problems.append(&mut notes);
    Some(agent)
}

fn project(path: &str, value: &toml::Value, known: &dyn Fn(&str) -> bool, problems: &mut Vec<String>) -> Option<Project> {
    let place = format!("projects.\"{path}\"");
    let Some(table) = value.as_table() else { problems.push(format!("{place}: expected a table of settings")); return None };
    if !Path::new(path).is_absolute() { problems.push(format!("{place}: a project is named by its folder's full path")); return None; }
    let mut project = Project { path: PathBuf::from(path), ..Project::default() };
    for (key, value) in table {
        match (key.as_str(), value) {
            ("default", toml::Value::String(id)) if known(id) => project.default = Some(id.clone()),
            ("default", toml::Value::String(id)) => problems.push(format!("{place}: default: {}", missing(id))),
            ("local_only", toml::Value::Boolean(only)) => project.local_only = *only,
            ("send_to", toml::Value::Array(items)) => for item in items {
                match item.as_str() {
                    Some(to) if !to.is_empty() && !project.send_to.iter().any(|t| t == to) => project.send_to.push(to.to_owned()),
                    Some(_) => {}
                    None => problems.push(format!("{place}: send_to lists destinations as text")),
                }
            },
            ("send_to", _) => problems.push(format!("{place}: send_to expects a list such as [\"openrouter.ai\"]")),
            ("default", _) => problems.push(format!("{place}: default expects an Agent's name")),
            ("local_only", _) => problems.push(format!("{place}: local_only expects true or false")),
            _ => problems.push(format!("{place}: {key} is not a project setting; it is ignored")),
        }
    }
    Some(project)
}

/// An Agent's name: what a keyring account, a TOML bare key and a menu label all take as is.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(crate) fn valid_variable(name: &str) -> bool {
    name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_may_choose_its_mode_and_a_cli_agent_may_not() {
        let (config, problems) = parse(r#"
[agents.small]
kind = "openai-compatible"
base_url = "http://localhost:11434/v1"
model = "qwen"
mode = "guided"
[agents.typo]
kind = "openai-compatible"
base_url = "http://localhost:11434/v1"
model = "qwen"
mode = "guide"
[agents.cli]
kind = "codex"
mode = "explore"
"#).unwrap();
        assert_eq!(config.agent("small").and_then(|a| a.mode), Some(Mode::Guided));
        assert!(config.agent("typo").is_none());
        assert_eq!(config.agent("cli").and_then(|a| a.mode), None);
        assert_eq!(problems, ["cli: mode is not a setting of a Codex Agent; it is ignored", "typo: mode is explore or guided"]);
    }

    #[test]
    fn every_kind_reads_with_its_defaults_and_a_missing_file_is_an_empty_setup() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join(FILE)), Ok((Config::default(), vec![])));
        let (config, problems) = parse(r#"
default = "claude"
[agents.claude]
kind = "claude-code"
model = "opus"
[agents.codex]
kind = "codex"
command = "/opt/codex/bin/codex"
max_question_tokens = 50000
[agents.local]
kind = "openai-compatible"
base_url = "http://localhost:11434/v1"
model = "qwen3-coder"
context = 32768
[agents.router]
kind = "openai-compatible"
base_url = "https://openrouter.ai/api/v1"
model = "anthropic/claude"
api_key_env = "OPENROUTER_API_KEY"
[agents.api]
kind = "anthropic"
"#).unwrap();
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(config.default.as_deref(), Some("claude"));
        let ids: Vec<_> = config.agents.iter().map(|a| (a.id.as_str(), a.kind, a.program(), a.url(), a.key.clone(), a.is_local())).collect();
        assert_eq!(ids, [
            ("api", Kind::Anthropic, None, Some(ANTHROPIC_URL), Key::Keyring, false),
            ("claude", Kind::ClaudeCode, Some("claude"), None, Key::None, false),
            ("codex", Kind::Codex, Some("/opt/codex/bin/codex"), None, Key::None, false),
            ("local", Kind::OpenAiCompatible, None, Some("http://localhost:11434/v1"), Key::None, true),
            ("router", Kind::OpenAiCompatible, None, Some("https://openrouter.ai/api/v1"), Key::Env("OPENROUTER_API_KEY".into()), false),
        ]);
        let tokens: Vec<_> = config.agents.iter().map(|a| a.max_question_tokens).collect();
        assert_eq!(tokens, [DEFAULT_QUESTION_TOKENS, DEFAULT_QUESTION_TOKENS, 50_000, DEFAULT_QUESTION_TOKENS, DEFAULT_QUESTION_TOKENS]);
        assert_eq!(config.agent("local").unwrap().context, Some(32768));
    }

    #[test]
    fn a_wrong_entry_is_skipped_with_its_reason_and_the_rest_still_load() {
        let (config, problems) = parse(r#"
default = "gone"
colour = "red"
[agents.ok]
kind = "codex"
base_url = "http://x"
[agents."bad id"]
kind = "codex"
[agents.nokind]
model = "m"
[agents.what]
kind = "gpt"
[agents.nourl]
kind = "openai-compatible"
model = "m"
[agents.nomodel]
kind = "openai-compatible"
base_url = "http://localhost/v1"
[agents.ftp]
kind = "openai-compatible"
base_url = "ftp://host"
model = "m"
[agents.both]
kind = "openai-compatible"
base_url = "https://h/v1"
model = "m"
key = "keyring"
api_key_env = "K"
[agents.keyless]
kind = "anthropic"
key = "none"
[agents.zero]
kind = "claude-code"
max_question_tokens = 0
[routing]
lineage = "ok"
sketch = "nourl"
explain = "ok"
[projects."relative/path"]
local_only = true
[projects."/abs"]
default = "gone"
local_only = "yes"
"#).unwrap();
        assert_eq!(config.agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["ok"]);
        assert_eq!(config.default, None);
        assert_eq!(config.routing, [(Feature::Lineage, "ok".to_owned())]);
        assert_eq!(config.projects, [Project { path: "/abs".into(), default: None, local_only: false, send_to: vec![] }]);
        assert_eq!(problems, [
            "bad id: a name has only letters, digits, - and _",
            "both: key and api_key_env both say where the key is; keep one (key = \"keyring\" here)",
            "ftp: base_url starts with http:// or https://",
            "keyless: Anthropic's API needs a key: keyring, plaintext or api_key_env",
            "nokind: missing kind (claude-code, codex, pi, openai-compatible or anthropic)",
            "nomodel: an OpenAI-compatible Agent needs a model",
            "nourl: an OpenAI-compatible Agent needs a base_url",
            "ok: base_url is not a setting of a Codex Agent; it is ignored",
            "what: kind is one of claude-code, codex, pi, openai-compatible and anthropic",
            "zero: max_question_tokens expects a positive whole number",
            "default: no Agent is named gone",
            "routing.explain: Lenz has no feature named explain; it is ignored",
            "routing.sketch: no Agent is named nourl",
            "projects.\"/abs\": default: no Agent is named gone",
            "projects.\"/abs\": local_only expects true or false",
            "projects.\"relative/path\": a project is named by its folder's full path",
            "colour: not a setting of agents.toml; it is ignored",
        ]);
        assert!(parse("[agents\n").unwrap_err().starts_with("agents.toml has an error"));
    }

    #[test]
    fn pi_needs_a_named_model_and_code_goes_to_that_model() {
        let (config, problems) = parse("[agents.any]\nkind = \"pi\"\n[agents.fuzzy]\nkind = \"pi\"\nmodel = \"qwen\"\n[agents.home]\nkind = \"pi\"\nmodel = \"home/qwen:8b:low\"\n").unwrap();
        assert_eq!(problems, ["any: a Pi Agent needs a model: its provider and name, as pi --list-models shows them, such as ollama/qwen3:8b",
            "fuzzy: a Pi Agent needs a model: its provider and name, as pi --list-models shows them, such as ollama/qwen3:8b"], "pi's own default, or its best match, may run anywhere");
        let home = config.agent("home").unwrap();
        assert_eq!((home.program(), home.is_local(), home.locality()), (Some("pi"), false, None), "Lenz cannot tell where pi's model runs, so it asks before sending code");
        assert_eq!(home.destination(), "pi home/qwen:8b", "another model is another destination, its thinking level is not");
        assert_eq!(home.destination_text(), "Pi, which sends it to home/qwen:8b (Lenz cannot tell whether that model runs on this computer)");
    }

    #[test]
    fn only_a_loopback_endpoint_is_local() {
        let local = |url: &str| Agent { base_url: Some(url.into()), model: Some("m".into()), ..Agent::new("a", Kind::OpenAiCompatible) }.is_local();
        for url in ["http://localhost:1234/v1", "http://LOCALHOST/v1", "http://127.0.0.1/v1", "http://127.8.9.1:80", "http://[::1]:8080/v1", "http://user@localhost/v1"] {
            assert!(local(url), "{url}");
        }
        for url in ["https://openrouter.ai/api/v1", "http://192.168.1.4:11434/v1", "http://localhost.evil.com/v1", "http://evil.com/localhost", "http://localhost@evil.com/", "http://[::2]/", "localhost"] {
            assert!(!local(url), "{url}");
        }
        assert!(!Agent { base_url: Some("http://localhost".into()), ..Agent::new("a", Kind::Anthropic) }.is_local(), "Anthropic's API is remote");
        assert!(!Agent::new("c", Kind::ClaudeCode).is_local());
    }
}
