//! Which Agent a feature asks in a project, and whether the project lets it run. The project's own default comes
//! first, then the feature's `[routing]` entry, then the global default (or the only Agent there is). A project that
//! allows local Agents only never falls back silently: its chosen remote Agent is reported unavailable, with why.
//! Codex runs only in a trusted folder: even with Lenz's tools alone it can run sandboxed shell commands there
//! (ticket 02). Claude Code, with its isolation flags, and endpoints run only Lenz's tools, which write no file, so they work in
//! Restricted mode too. Code goes to a remote destination only after the user agreed to it for the project
//! ([`Config::agreed`]); a local Agent never asks.
use std::path::Path;

use crate::config::{Agent, Config, Feature, Kind, Project};

/// Why a remote Agent cannot run in a project that allows local Agents only.
pub const LOCAL_ONLY: &str = "This project allows local agents only";

/// Why Codex cannot run in a folder whose tools are not trusted (Restricted mode).
pub const TRUST_CODEX: &str = "Trust project tools to use Codex here";

/// Where an AI command runs: the project folder (a real path, as [`real_folder`] gives it; none outside a project)
/// and whether the user trusts its tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place<'a> {
    pub folder: Option<&'a Path>,
    pub trusted: bool,
}

/// Why a feature has no Agent.
pub const NO_AGENT: &str = "No AI agent is set up: add one in AI Agents…";

/// The Agent a feature asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice<'a> {
    Ready(&'a Agent),
    /// Chosen, but this project does not let it run.
    Unavailable { agent: &'a Agent, reason: &'static str },
    /// No Agent chosen: none set up, or several and no default.
    Unset,
}

impl Config {
    pub fn agent(&self, id: &str) -> Option<&Agent> { self.agents.iter().find(|a| a.id == id) }

    /// The settings of the project nearest `folder`: the deepest `[projects]` path that is `folder` or holds it.
    /// `folder` is a real path, as [`real_folder`] gives it.
    pub fn project(&self, folder: &Path) -> Option<&Project> {
        self.projects.iter().filter(|p| folder.starts_with(&p.path)).max_by_key(|p| p.path.components().count())
    }

    /// The Agent `feature` asks in `folder` (none: outside any project), before the project's rules.
    pub fn chosen(&self, feature: Feature, folder: Option<&Path>) -> Option<&Agent> {
        let project = folder.and_then(|f| self.project(f)).and_then(|p| p.default.as_deref());
        let routed = self.routing.iter().find(|(f, _)| *f == feature).map(|(_, id)| id.as_str());
        let sole = match self.agents.as_slice() { [only] => Some(only.id.as_str()), _ => None };
        project.or(routed).or(self.default.as_deref()).or(sole).and_then(|id| self.agent(id))
    }

    /// Why `agent` cannot run at `place`, if it cannot.
    pub fn unavailable(&self, agent: &Agent, place: Place<'_>) -> Option<&'static str> {
        let local_only = place.folder.and_then(|f| self.project(f)).is_some_and(|p| p.local_only);
        if local_only && !agent.is_local() { return Some(LOCAL_ONLY); }
        (agent.kind == Kind::Codex && !place.trusted).then_some(TRUST_CODEX)
    }

    /// Whether code from `folder` may go to `agent` without asking: it stays on this computer, or the project
    /// agreed to the Agent's destination. Outside a project nothing is remembered, so a remote Agent always asks.
    pub fn agreed(&self, agent: &Agent, folder: Option<&Path>) -> bool {
        agent.is_local() || folder.and_then(|f| self.project(f)).is_some_and(|p| p.send_to.contains(&agent.destination()))
    }

    /// The Agent `feature` asks at `place` and whether it may run there.
    pub fn choose(&self, feature: Feature, place: Place<'_>) -> Choice<'_> {
        match self.chosen(feature, place.folder) {
            None => Choice::Unset,
            Some(agent) => match self.unavailable(agent, place) {
                Some(reason) => Choice::Unavailable { agent, reason },
                None => Choice::Ready(agent),
            },
        }
    }
}

/// The first send's confirmation: what `feature` sends (`what`), where, and how to take the answer back.
pub fn consent_text(feature: Feature, agent: &Agent, folder: Option<&Path>, what: &str) -> String {
    let remembered = match folder {
        Some(folder) => format!("Lenz asks once for {}: Forget Consent in AI Agents… takes it back, and Local Agents Only keeps this project's code on this computer.", folder.display()),
        None => "Outside a project folder Lenz asks each time.".into(),
    };
    format!("{} sends {what} to {}, {}.\n\n{remembered} Cancel sends nothing.", feature.label(), agent.id, agent.destination_text())
}

/// `folder`'s project entry with `destination` agreed to: its own entry, or a new one keeping what it inherited from
/// the nearest project holding it (its default and local-only), so recording the answer changes nothing else. The
/// answer is for this folder alone, never for a parent's other folders.
pub fn with_destination(config: &Config, folder: &Path, destination: &str) -> Project {
    let mut project = config.projects.iter().find(|p| p.path == folder).cloned().unwrap_or_else(|| {
        let inherited = config.project(folder).cloned().unwrap_or_default();
        Project { path: folder.to_owned(), send_to: Vec::new(), ..inherited }
    });
    if !project.send_to.iter().any(|d| d == destination) { project.send_to.push(destination.to_owned()); }
    project
}

/// `folder` with its symlinks resolved, as `[projects]` keys are written; `folder` itself when it cannot be.
pub fn real_folder(folder: &Path) -> std::path::PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;

    const SETUP: &str = r#"
default = "claude"
[agents.claude]
kind = "claude-code"
[agents.local]
kind = "openai-compatible"
base_url = "http://127.0.0.1:11434/v1"
model = "m"
[agents.router]
kind = "openai-compatible"
base_url = "https://openrouter.ai/api/v1"
model = "m"
key = "keyring"
[routing]
sketch = "router"
[projects."/work/shop"]
local_only = true
[projects."/work/shop/tools"]
default = "local"
[projects."/work/open"]
default = "router"
"#;

    fn trusted(folder: Option<&Path>) -> Place<'_> { Place { folder, trusted: true } }

    fn id(choice: Choice<'_>) -> (String, Option<&'static str>) {
        match choice {
            Choice::Ready(a) => (a.id.clone(), None),
            Choice::Unavailable { agent, reason } => (agent.id.clone(), Some(reason)),
            Choice::Unset => (String::new(), Some(NO_AGENT)),
        }
    }

    #[test]
    fn a_project_default_then_routing_then_the_default_choose_the_agent() {
        let (config, problems) = parse(SETUP).unwrap();
        assert_eq!(problems, Vec::<String>::new());
        let at = |p: &str, f| id(config.choose(f, trusted(Some(Path::new(p)))));
        assert_eq!(id(config.choose(Feature::Lineage, Place::default())), ("claude".into(), None), "no routing: the default");
        assert_eq!(id(config.choose(Feature::Sketch, Place::default())), ("router".into(), None), "routed");
        assert_eq!(at("/elsewhere", Feature::Lineage), ("claude".into(), None));
        assert_eq!(at("/work/open/src", Feature::Lineage), ("router".into(), None), "the project's default wins");
        assert_eq!(at("/work/open/src", Feature::Sketch), ("router".into(), None));
        assert_eq!(at("/work/shopping", Feature::Lineage), ("claude".into(), None), "a sibling's name is not a parent");
    }

    #[test]
    fn local_only_makes_every_remote_agent_unavailable_with_its_reason_and_never_falls_back() {
        let (config, _) = parse(SETUP).unwrap();
        let shop = trusted(Some(Path::new("/work/shop/web")));
        assert_eq!(id(config.choose(Feature::Lineage, shop)), ("claude".into(), Some(LOCAL_ONLY)), "not the local Agent instead");
        assert_eq!(id(config.choose(Feature::Sketch, shop)), ("router".into(), Some(LOCAL_ONLY)));
        let unavailable: Vec<_> = config.agents.iter().map(|a| (a.id.as_str(), config.unavailable(a, shop))).collect();
        assert_eq!(unavailable, [("claude", Some(LOCAL_ONLY)), ("local", None), ("router", Some(LOCAL_ONLY))]);
        // the nearest project decides: tools names its own default but not local_only
        assert_eq!(id(config.choose(Feature::Sketch, trusted(Some(Path::new("/work/shop/tools/x"))))), ("local".into(), None));
        assert_eq!(config.unavailable(config.agent("claude").unwrap(), trusted(Some(Path::new("/work/shop/tools")))), None,
            "the nearest decision wins, as for project trust");
    }

    #[test]
    fn without_a_default_the_only_agent_is_chosen_and_several_leave_it_unset() {
        let one = "[agents.only]\nkind = \"codex\"\n";
        let (config, _) = parse(one).unwrap();
        assert_eq!(id(config.choose(Feature::Lineage, trusted(None))), ("only".into(), None));
        let (config, _) = parse(&format!("{one}[agents.other]\nkind = \"claude-code\"\n")).unwrap();
        assert_eq!(config.choose(Feature::Lineage, Place::default()), Choice::Unset);
        assert_eq!(parse("").unwrap().0.choose(Feature::Sketch, Place::default()), Choice::Unset);
    }

    #[test]
    fn codex_needs_trusted_project_tools_and_the_other_agents_work_in_restricted_mode() {
        let (config, _) = parse(&format!("{SETUP}[agents.codex]\nkind = \"codex\"\n[agents.api]\nkind = \"anthropic\"\nkey = \"keyring\"\n")).unwrap();
        let restricted = Place { folder: Some(Path::new("/work/open")), trusted: false };
        let reasons: Vec<_> = config.agents.iter().map(|a| (a.id.as_str(), config.unavailable(a, restricted))).collect();
        assert_eq!(reasons, [("api", None), ("claude", None), ("codex", Some(TRUST_CODEX)), ("local", None), ("router", None)]);
        assert_eq!(config.unavailable(config.agent("codex").unwrap(), trusted(Some(Path::new("/work/open")))), None);
        // Local-only says why first: trusting the folder would not make Codex local.
        assert_eq!(config.unavailable(config.agent("codex").unwrap(), Place { folder: Some(Path::new("/work/shop")), trusted: false }), Some(LOCAL_ONLY));
    }

    #[test]
    fn code_goes_to_a_remote_destination_only_after_the_project_agreed_to_it() {
        let text = format!("{SETUP}[agents.renamed]\nkind = \"openai-compatible\"\nbase_url = \"https://OpenRouter.ai/other/v1\"\nmodel = \"x\"\n[agents.evil]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai.evil.example/v1\"\nmodel = \"x\"\n[projects.\"/work/agreed\"]\nsend_to = [\"openrouter.ai\", \"claude-code\", \"openrouter.ai\"]\n");
        let (config, problems) = parse(&text).unwrap();
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(config.project(Path::new("/work/agreed")).unwrap().send_to, ["openrouter.ai", "claude-code"], "listed once");
        let agreed = |id: &str, folder: Option<&str>| config.agreed(config.agent(id).unwrap(), folder.map(Path::new));
        assert!(agreed("local", None) && agreed("local", Some("/work/open")), "a local Agent never asks");
        assert!(agreed("router", Some("/work/agreed/src")) && agreed("claude", Some("/work/agreed")));
        assert!(agreed("renamed", Some("/work/agreed")), "the same host under another name");
        assert!(!agreed("evil", Some("/work/agreed")), "a host is matched whole");
        assert!(!agreed("router", Some("/work/open")) && !agreed("router", None), "another project, or none, asks");
        let said = consent_text(Feature::Lineage, config.agent("router").unwrap(), Some(Path::new("/work/open")), "the method's code");
        assert!(said.starts_with("Lineage sends the method's code to router, the endpoint at openrouter.ai."), "{said}");
        assert!(said.contains("/work/open") && said.ends_with("Cancel sends nothing."), "{said}");
        assert!(consent_text(Feature::Sketch, config.agent("claude").unwrap(), None, "x").contains("Claude Code, which sends it to Anthropic"));
        // Agreeing in a folder under a project keeps what that folder inherited and agrees for it alone.
        let shop = with_destination(&config, Path::new("/work/shop/tools/x"), "openrouter.ai");
        assert_eq!(shop, Project { path: "/work/shop/tools/x".into(), default: Some("local".into()), local_only: false, send_to: vec!["openrouter.ai".into()] });
        let again = with_destination(&config, Path::new("/work/agreed"), "codex");
        assert_eq!(again.send_to, ["openrouter.ai", "claude-code", "codex"]);
        assert_eq!(with_destination(&config, Path::new("/work/agreed"), "claude-code").send_to, ["openrouter.ai", "claude-code"]);
    }

    #[test]
    fn real_folder_resolves_symlinks_so_a_linked_checkout_finds_its_project() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert_eq!(real_folder(&link), real_folder(&real));
        }
        assert_eq!(real_folder(&dir.path().join("gone")), dir.path().join("gone"));
    }
}
