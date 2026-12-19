//! What the AI Agents dialog finds out on request, each on a background worker the caller owns:
//! - [`test`]: an Agent's capability card. An endpoint is probed with a few dozen tokens; a command-line agent's
//!   version is checked and it answers one small real question through Lenz's tools.
//! - [`detect`]: the first-use **Choose an Agent** options: `claude` and `codex` on `PATH` and API keys in the
//!   environment, offered and never used silently.
//! - [`local_servers`]: OpenAI-compatible servers on this computer's usual ports, looked for only when asked.
//! - [`models`]: the models an endpoint lists, for its form.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::cli::{self, Cli};
use crate::config::{Agent, Key, Kind, Mode};
use crate::endpoint::{Endpoint, Model};
use crate::result::Snapshot;
use crate::run::{Ask, Ending, Limits};
use crate::tools::{self, Answer, Backend, Cancel, Request, Task, Toolbox};

/// How long a command-line agent's Test may take.
const CLI_TEST: Duration = Duration::from_secs(120);
/// How long a local server may take to answer.
const LOCAL_WAIT: Duration = Duration::from_millis(800);
/// The file a command-line agent's Test reads through Lenz's tools, and the word in it.
const TEST_FILE: &str = "lenz-test.txt";
const TEST_WORD: &str = "lantern";

/// What Test found: a line per capability, and whether the Agent can be asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub ok: bool,
    /// `(what, found)`: `("Tool calls", "yes")`.
    pub lines: Vec<(String, String)>,
    /// What the Test spent or did that the user should know: `Test made one small real request…`.
    pub note: Option<String>,
    /// How the Agent will work, for an endpoint.
    pub mode: Option<Mode>,
    /// The endpoint's context window for the model, when it says.
    pub context: Option<u64>,
}

/// Tests `agent` (as entered in its form) with `key`, when it has one. `relay` is Lenz's own executable, which a
/// command-line agent starts to reach Lenz's tools.
pub fn test(agent: &Agent, key: Option<String>, relay: &Path, cancel: &Cancel) -> Result<Card, String> {
    match Cli::of(agent.kind) {
        Some(cli) => test_cli(cli, agent, key, relay, cancel),
        None => test_endpoint(agent, key, cancel),
    }
}

fn test_endpoint(agent: &Agent, key: Option<String>, cancel: &Cancel) -> Result<Card, String> {
    let endpoint = Endpoint::new(agent, key).ok_or("Give the endpoint's base URL and model")?;
    let found = endpoint.probe(cancel).map_err(|e| e.message)?;
    let yes = |b: bool| if b { "yes" } else { "no" }.to_owned();
    let mut lines = vec![];
    lines.push(("Model".to_owned(), match found.model_listed {
        Some(true) => format!("{} (listed)", endpoint.model()),
        Some(false) => format!("{} is not among the {} models it lists", endpoint.model(), found.models.len()),
        None => format!("{} (the endpoint lists no models)", endpoint.model()),
    }));
    lines.push(("Tool calls".to_owned(), yes(found.tools)));
    lines.push(("Structured answers".to_owned(), yes(found.structured)));
    let context = found.context.or(agent.context);
    lines.push(("Context window".to_owned(), context.map_or_else(|| "not reported".to_owned(), |c| format!("{} tokens", thousands(c)))));
    lines.push(("Works as".to_owned(), match found.mode {
        Mode::Explore => "Explore: it reads the code through Lenz's tools".to_owned(),
        Mode::Guided => "Guided: Lenz gathers the code and it answers in one or two calls".to_owned(),
    }));
    Ok(Card { ok: found.model_listed != Some(false), lines, note: Some("Test made three small requests to the endpoint.".into()),
        mode: Some(found.mode), context: found.context })
}

fn test_cli(cli: Cli, agent: &Agent, key: Option<String>, relay: &Path, cancel: &Cancel) -> Result<Card, String> {
    let program = agent.program().unwrap_or_default();
    let version = cli::check_version(cli, program).map_err(|e| e.message)?;
    let folder = tempdir().map_err(|e| format!("Lenz could not make a folder for the Test: {e}"))?;
    let snapshot = TestFiles;
    let backend = TestFiles;
    let task = Task::Sketch { unit: crate::result::Anchor { file: TEST_FILE.into(), start: 1, end: 1, symbol: None }, case: None, last_attempt: true };
    let mut toolbox = Toolbox::new(task, &backend, &snapshot, &crate::result::lineage::NoEvidence);
    let launch = cli::Launch { cli, program, relay, root: folder.path(), model: agent.model.as_deref(), key: key.as_deref(), timeout: CLI_TEST };
    let ask = Ask {
        system: "You are being tested by Lenz. Use only the tools you are given.",
        question: &format!("Read lines 1 to 1 of the file {TEST_FILE} with the read tool, then reply with the word written there and stop. Do not submit anything."),
        limits: Limits::new(agent.max_question_tokens),
    };
    let outcome = cli::ask(&launch, &mut toolbox, ask, cancel, &mut |_| {});
    if let Ending::Failed(e) = &outcome.ending { return Err(e.message.clone()); }
    if outcome.ending == Ending::Cancelled { return Err("Cancelled".into()); }
    let read = toolbox.log().0.iter().any(|e| e.tool == "read" && matches!(e.outcome, tools::Outcome::Answered { .. }));
    let mut spent = format!("{} tokens", thousands(outcome.usage.total()));
    if let Some(cost) = outcome.usage.cost { spent.push_str(&format!(", {cost:.4} (as reported)")); }
    let lines = vec![
        ("Version".to_owned(), version.to_string()),
        ("Lenz's tools".to_owned(), if read { "it read a file through them".into() } else { "it did not call them".into() }),
        ("Its own tools".to_owned(), if cli == Cli::Pi { "none: its model gets Lenz's tools only. Your own pi extensions still load".into() }
            else { "none: it runs read-only, with Lenz's tools only".into() }),
        ("The Test used".to_owned(), spent),
    ];
    let to = if cli == Cli::Pi { format!("sent to {}", agent.model.as_deref().unwrap_or_default()) } else { "billed to its own account".into() };
    Ok(Card { ok: read, lines, note: Some(format!("Test asked {} one small real question, {to}.", cli.name())),
        mode: None, context: None })
}

/// The one file a command-line agent's Test can read.
struct TestFiles;

impl Snapshot for TestFiles {
    fn text(&self, file: &str) -> Option<Arc<str>> { (file == TEST_FILE).then(|| Arc::from(format!("{TEST_WORD}\n"))) }
}

impl Backend for TestFiles {
    fn answer(&self, request: &Request, _: &Cancel) -> Result<Answer, String> {
        match request {
            Request::Read { file, .. } if file == TEST_FILE => Ok(Answer::Text { file: file.clone(), start: 1, lines: vec![TEST_WORD.into()] }),
            _ => Err(format!("This Test project has one file, {TEST_FILE}")),
        }
    }
}

/// A private, empty folder for a command-line agent's Test, removed when dropped.
struct TestFolder(PathBuf);

impl TestFolder {
    fn path(&self) -> &Path { &self.0 }
}

impl Drop for TestFolder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn tempdir() -> std::io::Result<TestFolder> {
    let mut bytes = [0u8; 8];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| std::io::Error::other("no randomness"))?;
    let name: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let path = std::env::temp_dir().join(format!("lenz-test-{name}"));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&path)?;
    Ok(TestFolder(path))
}

/// `1234567` as `1,234,567`.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) { out.push(','); }
        out.push(c);
    }
    out
}

/// An option of **Choose an Agent**: an Agent to open in the Add form, prefilled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    pub label: String,
    /// Where Lenz found it: `claude on PATH`, `the ANTHROPIC_API_KEY environment variable`.
    pub detail: String,
    pub agent: Agent,
}

/// What first use offers: command-line agents on `PATH` (`program` looks one up) and keys in the environment
/// (`env` reads a variable; only whether it is set is used). Ids avoid `taken`.
pub fn detect(program: &dyn Fn(&str) -> Option<PathBuf>, env: &dyn Fn(&str) -> Option<String>, taken: &[String]) -> Vec<Detected> {
    let mut found = vec![];
    for kind in [Kind::ClaudeCode, Kind::Codex, Kind::Pi] {
        let name = kind.default_command().unwrap_or_default();
        if program(name).is_some() {
            let next = if kind == Kind::Pi { "choose one of its models" } else { "it signs in on its own" };
            found.push(Detected { label: kind.label().into(), detail: format!("{name} on PATH; {next}"), agent: Agent::new(&free(name, taken), kind) });
        }
    }
    let set = |name: &str| env(name).is_some_and(|v| !v.trim().is_empty());
    if set("ANTHROPIC_API_KEY") {
        let mut agent = Agent::new(&free("anthropic", taken), Kind::Anthropic);
        agent.key = Key::Env("ANTHROPIC_API_KEY".into());
        found.push(Detected { label: Kind::Anthropic.label().into(), detail: "a key in the ANTHROPIC_API_KEY environment variable".into(), agent });
    }
    for (variable, id, label, url) in [
        ("OPENROUTER_API_KEY", "openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
        ("OPENAI_API_KEY", "openai", "OpenAI", "https://api.openai.com/v1"),
    ] {
        if !set(variable) { continue; }
        let mut agent = Agent::new(&free(id, taken), Kind::OpenAiCompatible);
        agent.base_url = Some(url.into());
        agent.key = Key::Env(variable.into());
        found.push(Detected { label: label.into(), detail: format!("a key in the {variable} environment variable; choose a model"), agent });
    }
    found
}

/// `id`, or `id-2`, `id-3`… when taken.
fn free(id: &str, taken: &[String]) -> String {
    (1..).map(|n| if n == 1 { id.to_owned() } else { format!("{id}-{n}") }).find(|c| !taken.contains(c)).unwrap_or_else(|| id.to_owned())
}

/// The usual ports of OpenAI-compatible servers on this computer.
pub const LOCAL_SERVERS: [(&str, &str, u16); 4] = [("Ollama", "ollama", 11434), ("LM Studio", "lmstudio", 1234), ("vLLM", "vllm", 8000), ("llama.cpp server", "llamacpp", 8080)];

/// The servers on [`LOCAL_SERVERS`]' ports that list models, each offered with its first model; asked only when
/// the user looks for them.
pub fn local_servers(taken: &[String], cancel: &Cancel) -> Vec<Detected> { servers_at(&LOCAL_SERVERS, taken, cancel) }

fn servers_at(servers: &[(&str, &str, u16)], taken: &[String], cancel: &Cancel) -> Vec<Detected> {
    let http = ureq::Agent::config_builder().timeout_global(Some(LOCAL_WAIT)).http_status_as_error(false).build().new_agent();
    let mut found = vec![];
    for &(label, id, port) in servers {
        if cancel.is_cancelled() { break; }
        let url = format!("http://127.0.0.1:{port}/v1");
        let Ok(response) = http.get(&format!("{url}/models")).call() else { continue };
        if response.status().as_u16() >= 400 { continue; }
        let mut body = String::new();
        if std::io::Read::read_to_string(&mut std::io::Read::take(response.into_body().into_reader(), 1 << 20), &mut body).is_err() { continue; }
        let models = crate::endpoint::model_list(&body);
        let mut agent = Agent::new(&free(id, taken), Kind::OpenAiCompatible);
        agent.base_url = Some(url.clone());
        agent.model = models.first().map(|m| m.id.clone());
        let detail = match models.len() {
            0 => format!("{url}, listing no models"),
            n => format!("{url}, {n} model(s)"),
        };
        found.push(Detected { label: label.into(), detail, agent });
    }
    found
}

/// The models `agent`'s endpoint or pi lists, for its form's model field.
pub fn models(agent: &Agent, key: Option<String>) -> Result<Vec<Model>, String> {
    if agent.kind == Kind::Pi {
        let printed = cli::printed(Cli::Pi, agent.program().unwrap_or_default(), &cli::pi::LIST).map_err(|e| e.message)?;
        return Ok(cli::pi::models(&printed).into_iter().map(|id| Model { id, context: None }).collect());
    }
    let mut agent = agent.clone();
    if agent.model.is_none() { agent.model = Some(String::new()); }
    Endpoint::new(&agent, key).ok_or("Give the endpoint's base URL first")?.models().map_err(|e| e.message)
}

#[cfg(test)]
mod tests;
