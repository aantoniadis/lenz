//! Whether an Agent can be asked, as the AI Agents dialog and every AI command show it. [`check`] is the quick
//! static part, run on demand only: the program on `PATH`, a stored key and the project's rules. Running a
//! command-line agent's version check, or reaching an endpoint, reports [`Status::NotFound`] and
//! [`Status::Unreachable`] from the connectors (their own tickets), with the same reasons.
use std::path::{Path, PathBuf};

use crate::config::{Agent, Key};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Ready,
    /// The command-line agent's program is not installed, or too old.
    NotFound(String),
    /// The endpoint needs a key and none is stored.
    NeedsKey(String),
    /// The endpoint did not answer, or refused the key.
    Unreachable(String),
    /// It cannot run here: the project allows local Agents only, or does not trust the agent's own tools.
    Unsupported(String),
}

impl Status {
    pub fn label(&self) -> &'static str {
        match self {
            Status::Ready => "Ready",
            Status::NotFound(_) => "Not found",
            Status::NeedsKey(_) => "Needs key",
            Status::Unreachable(_) => "Unreachable",
            Status::Unsupported(_) => "Unsupported here",
        }
    }

    /// Why it is not ready, a sentence the user can act on.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Status::Ready => None,
            Status::NotFound(why) | Status::NeedsKey(why) | Status::Unreachable(why) | Status::Unsupported(why) => Some(why),
        }
    }
}

/// What a check looks up, injected so tests and adapters never depend on the real `PATH`, keyring or files.
pub struct Probe<'a> {
    /// The program's full path, when `PATH` (or the path given) has it.
    pub program: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// Whether the Agent's key is stored; never the key itself.
    pub has_key: &'a dyn Fn(&Agent) -> Result<bool, String>,
}

impl Probe<'_> {
    /// Checks against this computer: [`on_path`], and [`crate::secrets::read`] for `secrets.toml` at `secrets`.
    pub fn with_host<T>(secrets: &Path, run: impl FnOnce(&Probe<'_>) -> T) -> T {
        let env = |name: &str| std::env::var(name).ok();
        let has_key = |agent: &Agent| crate::secrets::read(agent, secrets, &env).map(|key| key.is_some());
        run(&Probe { program: &on_path, has_key: &has_key })
    }
}

/// `agent`'s readiness. `unavailable` is why the project does not let it run
/// ([`crate::Config::unavailable`]), which comes first: no other check helps there.
pub fn check(agent: &Agent, unavailable: Option<&str>, probe: &Probe<'_>) -> Status {
    if let Some(why) = unavailable { return Status::Unsupported(why.to_owned()); }
    if let Some(program) = agent.program() {
        return match (probe.program)(program) {
            Some(_) => Status::Ready,
            None if agent.command.is_some() => Status::NotFound(format!("{program} was not found: check {}'s command in agents.toml", agent.id)),
            None => Status::NotFound(format!("{program} was not found on PATH: install {} or set {}'s command in agents.toml", agent.kind.label(), agent.id)),
        };
    }
    match (&agent.key, (probe.has_key)(agent)) {
        (Key::None, _) | (_, Ok(true)) => Status::Ready,
        (Key::Env(name), Ok(false)) => Status::NeedsKey(format!("The environment variable {name} is not set")),
        (_, Ok(false)) => Status::NeedsKey(format!("No API key is stored for {}: add one in AI Agents…", agent.id)),
        (_, Err(why)) => Status::NeedsKey(why),
    }
}

/// `program`'s full path: itself when it names a path, else the first match on `PATH` (with `PATHEXT` on Windows).
pub fn on_path(program: &str) -> Option<PathBuf> {
    let given = Path::new(program);
    if given.components().count() > 1 || given.is_absolute() { return given.is_file().then(|| given.to_owned()); }
    let path = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let names: Vec<String> = std::iter::once(program.to_owned()).chain(std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';').filter(|e| !e.is_empty()).map(|ext| format!("{program}{ext}"))).collect();
    #[cfg(not(windows))]
    let names = [program.to_owned()];
    std::env::split_paths(&path).flat_map(|dir| names.iter().map(move |n| dir.join(n))).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Kind, parse};
    use crate::policy::LOCAL_ONLY;

    fn status(agent: &Agent, installed: &[&str], keys: &[&str], unavailable: Option<&str>) -> Status {
        let program = |p: &str| installed.contains(&p).then(|| PathBuf::from("/bin").join(p));
        let has_key = |a: &Agent| if a.id == "broken" { Err("The OS keyring: no Secret Service".into()) } else { Ok(keys.contains(&a.id.as_str())) };
        check(agent, unavailable, &Probe { program: &program, has_key: &has_key })
    }

    #[test]
    fn each_status_names_what_to_do() {
        let (config, _) = parse(r#"
[agents.claude]
kind = "claude-code"
[agents.mine]
kind = "codex"
command = "/opt/codex"
[agents.local]
kind = "openai-compatible"
base_url = "http://localhost:1234/v1"
model = "m"
[agents.router]
kind = "openai-compatible"
base_url = "https://openrouter.ai/api/v1"
model = "m"
api_key_env = "OPENROUTER_API_KEY"
[agents.api]
kind = "anthropic"
[agents.broken]
kind = "anthropic"
"#).unwrap();
        let a = |id| config.agent(id).unwrap();
        assert_eq!(status(a("claude"), &["claude"], &[], None), Status::Ready);
        assert_eq!(status(a("claude"), &[], &[], None),
            Status::NotFound("claude was not found on PATH: install Claude Code or set claude's command in agents.toml".into()));
        assert_eq!(status(a("mine"), &["codex"], &[], None).reason(), Some("/opt/codex was not found: check mine's command in agents.toml"));
        assert_eq!(status(a("local"), &[], &[], None), Status::Ready, "a local server takes no key");
        assert_eq!(status(a("router"), &[], &[], None), Status::NeedsKey("The environment variable OPENROUTER_API_KEY is not set".into()));
        assert_eq!(status(a("router"), &[], &["router"], None), Status::Ready);
        assert_eq!(status(a("api"), &[], &[], None).reason(), Some("No API key is stored for api: add one in AI Agents…"));
        assert_eq!(status(a("broken"), &[], &[], None), Status::NeedsKey("The OS keyring: no Secret Service".into()));
        let shop = status(a("claude"), &["claude"], &[], Some(LOCAL_ONLY));
        assert_eq!((shop.label(), shop.reason()), ("Unsupported here", Some(LOCAL_ONLY)));
        assert_eq!(Status::Unreachable("x".into()).label(), "Unreachable");
    }

    #[test]
    fn on_path_finds_a_program_by_name_or_path() {
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("lenz-test-tool");
        std::fs::write(&tool, "").unwrap();
        assert_eq!(on_path(tool.to_str().unwrap()), Some(tool.clone()));
        assert_eq!(on_path(dir.path().join("gone").to_str().unwrap()), None);
        assert_eq!(on_path("lenz-surely-not-installed-anywhere"), None);
    }

    #[test]
    fn with_host_reads_a_plaintext_key_without_returning_it() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = dir.path().join(crate::secrets::FILE);
        let agent = Agent { base_url: Some("https://h/v1".into()), model: Some("m".into()), key: Key::Plaintext, ..Agent::new("p", Kind::OpenAiCompatible) };
        assert_eq!(Probe::with_host(&secrets, |p| check(&agent, None, p)).label(), "Needs key");
        crate::secrets::write(&agent, &secrets, "sk-p").unwrap();
        assert_eq!(Probe::with_host(&secrets, |p| check(&agent, None, p)), Status::Ready);
    }
}
