//! Writes to `agents.toml` from the AI Agents dialog: one Agent, the default, a feature's route or a project's
//! choices at a time. The rest of the file is kept as written: comments, order, unknown keys and other entries.
//! A change whose result would not read back as asked is refused and nothing is written. A link is written
//! through to its target. A new file is readable by the user alone; an existing one keeps its permissions.
//! No write takes a key's value: [`Agent`] only says where the key lives.
use std::path::Path;

use toml_edit::{DocumentMut, Item, Table, Value};

use crate::config::{self, Agent, Config, DEFAULT_QUESTION_TOKENS, FILE, Feature, Key, Project};

/// A new file's mode: the user alone reads and writes it.
const PRIVATE: u32 = 0o600;

const TEMPLATE: &str = "# Lenz's AI agents: written by AI Agents…, and yours to edit. Keys are never stored here.\n\n";

/// Adds `agent`, or replaces the settings of the Agent with its id, keeping that table's comments and unknown keys.
pub fn put_agent(file: &Path, agent: &Agent) -> Result<(), String> {
    if !config::valid_id(&agent.id) { return Err(format!("{}: a name has only letters, digits, - and _", agent.id)); }
    change(file, |doc| {
        let agents = table(doc.as_table_mut(), "agents", true)?;
        let entry = agents.entry(&agent.id).or_insert(toml_edit::table());
        let table = entry.as_table_mut().ok_or_else(|| hand(&format!("agents.{}", agent.id)))?;
        write_agent(table, agent);
        Ok(())
    }, |config| match config.agent(&agent.id) {
        Some(read) if read == agent => Ok(()),
        _ => Err(format!("{}: the settings would not read back as entered", agent.id)),
    })
}

/// Sets every setting `agent` has and removes the ones it has not, `kind` first for a new table.
fn write_agent(table: &mut Table, agent: &Agent) {
    let text = |t: &Option<String>| t.as_deref().map(Value::from);
    let count = |n: Option<u64>| n.and_then(|n| i64::try_from(n).ok()).map(Value::from);
    let tokens = (agent.max_question_tokens != DEFAULT_QUESTION_TOKENS || table.contains_key("max_question_tokens"))
        .then_some(agent.max_question_tokens);
    let (key, env) = match &agent.key {
        Key::Env(name) => (None, Some(name.clone())),
        // a command-line agent signs in on its own, and an endpoint's default needs no line
        key if agent.kind.is_cli() || (*key == Key::default_for(agent.kind) && !table.contains_key("key")) => (None, None),
        key => (key.key(), None),
    };
    let settings: [(&str, Option<Value>); 9] = [
        ("kind", Some(agent.kind.key().into())),
        ("command", text(&agent.command)),
        ("base_url", text(&agent.base_url)),
        ("model", text(&agent.model)),
        ("context", count(agent.context)),
        ("mode", agent.mode.map(|m| Value::from(m.key()))),
        ("key", key.map(Value::from)),
        ("api_key_env", text(&env)),
        ("max_question_tokens", count(tokens)),
    ];
    for (name, value) in settings {
        match value {
            Some(value) => set(table, name, value),
            None => { table.remove(name); }
        }
    }
}

/// Removes Agent `id` and every choice of it: the default, routes and project defaults. Its stored key is the
/// caller's to forget ([`crate::secrets::remove`]), before this.
pub fn remove_agent(file: &Path, id: &str) -> Result<(), String> {
    change(file, |doc| {
        if let Some(agents) = doc.get_mut("agents").and_then(Item::as_table_like_mut) { agents.remove(id); }
        if doc.get("default").and_then(Item::as_str) == Some(id) { doc.remove("default"); }
        if let Some(routing) = doc.get_mut("routing").and_then(Item::as_table_like_mut) {
            let routed: Vec<String> = routing.iter().filter(|(_, v)| v.as_str() == Some(id)).map(|(k, _)| k.to_owned()).collect();
            for feature in routed { routing.remove(&feature); }
        }
        if let Some(projects) = doc.get_mut("projects").and_then(Item::as_table_like_mut) {
            for (_, project) in projects.iter_mut() {
                if let Some(project) = project.as_table_like_mut() && project.get("default").and_then(Item::as_str) == Some(id) {
                    project.remove("default");
                }
            }
        }
        Ok(())
    }, |config| if config.agent(id).is_none() { Ok(()) } else { Err(format!("{id} would still be listed")) })
}

/// Makes `id` the default Agent; none removes the default.
pub fn set_default(file: &Path, id: Option<&str>) -> Result<(), String> {
    change(file, |doc| {
        let root = doc.as_table_mut();
        match id {
            Some(id) => {
                if !root.contains_key("default") {
                    let header = take_header(root);
                    insert_with_header(root, "default", header);
                }
                set(root, "default", id.into());
            }
            None => { root.remove("default"); }
        }
        Ok(())
    }, |config| if config.default.as_deref() == id { Ok(()) } else { Err(id.map_or(String::new(), |id| format!("default: {}", gone(id)))) })
}

/// Routes `feature` to Agent `id`; none sends it to the default again.
pub fn set_route(file: &Path, feature: Feature, id: Option<&str>) -> Result<(), String> {
    change(file, |doc| {
        match id {
            Some(id) => set(table(doc.as_table_mut(), "routing", true)?, feature.key(), id.into()),
            None => if let Some(routing) = doc.get_mut("routing").and_then(Item::as_table_like_mut) { routing.remove(feature.key()); },
        }
        Ok(())
    }, |config| {
        let routed = config.routing.iter().find(|(f, _)| *f == feature).map(|(_, id)| id.as_str());
        if routed == id { Ok(()) } else { Err(format!("routing.{}: {}", feature.key(), gone(id.unwrap_or_default()))) }
    })
}

/// Sets the choices of the project at `project.path`, a real path ([`crate::policy::real_folder`]). With no
/// default, local-only or destination, its entry is removed, keeping no empty table behind.
pub fn set_project(file: &Path, project: &Project) -> Result<(), String> {
    let path = project.path.to_str().ok_or_else(|| format!("{}: Lenz can only name a folder whose path is UTF-8 text", project.path.display()))?;
    if !project.path.is_absolute() { return Err(format!("{path}: a project is named by its folder's full path")); }
    let empty = project.default.is_none() && !project.local_only && project.send_to.is_empty();
    change(file, |doc| {
        let projects = table(doc.as_table_mut(), "projects", !empty)?;
        if empty {
            projects.remove(path);
            return Ok(());
        }
        let entry = projects.entry(path).or_insert(toml_edit::table());
        let table = entry.as_table_mut().ok_or_else(|| hand(&format!("projects.\"{path}\"")))?;
        match &project.default {
            Some(id) => set(table, "default", id.as_str().into()),
            None => { table.remove("default"); }
        }
        if project.local_only { set(table, "local_only", true.into()); } else { table.remove("local_only"); }
        if project.send_to.is_empty() { table.remove("send_to"); }
        else { set(table, "send_to", Value::Array(project.send_to.iter().map(String::as_str).collect())); }
        Ok(())
    }, |config| {
        let read = config.projects.iter().find(|p| p.path == project.path);
        if read == (!empty).then_some(project) { Ok(()) }
        else { Err(format!("projects.\"{path}\": {}", project.default.as_deref().map_or("the settings would not read back".into(), gone))) }
    })
}

fn gone(id: &str) -> String { format!("no Agent is named {id}") }

fn hand(place: &str) -> String { format!("{FILE} writes {place} in a form Lenz does not edit: change it by hand") }

/// The table `key` of `parent` (dotted or `[key]`), made implicit when `create` and missing, so `[agents.x]`
/// headers need no `[agents]` above them. Missing and not `create`: an empty table that is not stored.
fn table<'a>(parent: &'a mut Table, key: &str, create: bool) -> Result<&'a mut Table, String> {
    if create && !parent.contains_key(key) {
        let mut table = Table::new();
        table.set_implicit(true);
        parent.insert(key, Item::Table(table));
    }
    if !parent.contains_key(key) { parent.insert(key, Item::Table(Table::new())); }
    parent.get_mut(key).and_then(Item::as_table_mut).ok_or_else(|| hand(key))
}

/// The file's header when its top has no settings: the comment lines that open its first table, up to a blank
/// line, taken off that table. A key new at the top then goes under the header, not above it.
fn take_header(root: &mut Table) -> Option<String> {
    if root.iter().any(|(_, item)| item.is_value()) { return None; }
    fn first(table: &mut Table) -> Option<&mut Table> {
        let mut best: Option<&mut Table> = None;
        for (_, item) in table.iter_mut() {
            let Some(sub) = item.as_table_mut() else { continue };
            let candidate = if sub.is_implicit() { first(sub) } else { Some(sub) };
            if let Some(candidate) = candidate && best.as_ref().is_none_or(|b| candidate.position() < b.position()) { best = Some(candidate); }
        }
        best
    }
    let table = first(root)?;
    let prefix = table.decor().prefix().and_then(|p| p.as_str())?.to_owned();
    let (header, rest) = prefix.rsplit_once("\n\n")?;
    let header = format!("{header}\n\n");
    if !header.trim_start().starts_with('#') { return None; }
    table.decor_mut().set_prefix(format!("\n{rest}"));
    Some(header)
}

/// Inserts an empty `key` at the top with `header` above it, for [`set`] to fill.
fn insert_with_header(root: &mut Table, key: &str, header: Option<String>) {
    let key = toml_edit::Key::new(key).with_leaf_decor(toml_edit::Decor::new(header.unwrap_or_default(), " "));
    root.insert_formatted(&key, toml_edit::value(""));
}

/// Sets `key` to `value`, keeping the comment beside the old value.
fn set(table: &mut Table, key: &str, mut value: Value) {
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        None => { table.insert(key, toml_edit::value(value)); }
    }
}

/// Reads `file` (a new one starts from a short template), applies `edit`, checks the result reads back as
/// `check` expects and writes it. The checks see only entries that load, so a refused change names its reason.
fn change(file: &Path, edit: impl FnOnce(&mut DocumentMut) -> Result<(), String>, check: impl FnOnce(&Config) -> Result<(), String>) -> Result<(), String> {
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let (text, exists) = match std::fs::read_to_string(&target) {
        Ok(text) => (text, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => return Err(format!("{FILE} cannot be read: {e}")),
    };
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| format!("{FILE} has an error; fix it by hand first: {}", e.message()))?;
    edit(&mut doc)?;
    // a table emptied by an edit (the last route, project or Agent) leaves no bare header behind
    for key in ["agents", "routing", "projects"] {
        if doc.get(key).and_then(Item::as_table_like).is_some_and(|t| t.is_empty()) { doc.remove(key); }
    }
    // the header goes first: a comment-only document is trailing text that later tables would follow
    let new = if exists { doc.to_string() } else { format!("{TEMPLATE}{doc}") };
    let (config, _) = config::parse(&new)?;
    check(&config)?;
    if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?; }
    let mode = (!exists).then_some(PRIVATE);
    lenz_content::write::put(&target, &lenz_content::write::Entry::File { bytes: new.into_bytes(), mode }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Kind, load};

    const COMMENTED: &str = "# My agents.\ndefault = \"claude\"  # the usual one\n\n# The CLI.\n[agents.claude]\nkind = \"claude-code\"\nmodel = \"opus\"  # the big one\ncolour = \"blue\"  # not Lenz's\n\n[routing]\nsketch = \"claude\"\n\n[future]\nthing = 1\n";

    fn local() -> Agent {
        Agent { base_url: Some("http://localhost:11434/v1".into()), model: Some("qwen".into()), context: Some(8192), ..Agent::new("local", Kind::OpenAiCompatible) }
    }

    #[test]
    fn writes_keep_comments_order_unknown_keys_and_other_entries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, COMMENTED).unwrap();
        put_agent(&file, &local()).unwrap();
        let claude = Agent { model: Some("sonnet".into()), ..Agent::new("claude", Kind::ClaudeCode) };
        put_agent(&file, &claude).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, "# My agents.\ndefault = \"claude\"  # the usual one\n\n# The CLI.\n[agents.claude]\nkind = \"claude-code\"\nmodel = \"sonnet\"  # the big one\ncolour = \"blue\"  # not Lenz's\n\n[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"qwen\"\ncontext = 8192\n\n[routing]\nsketch = \"claude\"\n\n[future]\nthing = 1\n", "a new Agent joins the others");
        let (config, problems) = load(&file).unwrap();
        assert_eq!(config.agents, [claude, local()]);
        assert_eq!(problems, ["claude: colour is not a setting of a Claude Code Agent; it is ignored", "future: not a setting of agents.toml; it is ignored"]);
    }

    #[test]
    fn a_key_is_never_written_only_where_it_lives() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let mut router = Agent { base_url: Some("https://openrouter.ai/api/v1".into()), model: Some("m".into()), key: Key::Keyring, ..Agent::new("router", Kind::OpenAiCompatible) };
        put_agent(&file, &router).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("key = \"keyring\"\n"));
        router.key = Key::Env("OPENROUTER_API_KEY".into());
        put_agent(&file, &router).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("api_key_env = \"OPENROUTER_API_KEY\"\n") && !text.contains("key = \"keyring\""), "{text}");
        router.key = Key::Plaintext;
        put_agent(&file, &router).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("key = \"plaintext\"\n") && !text.contains("api_key_env"), "{text}");
        // the only fields a write takes say where the key is: the file never holds one (secrets::tests checks the
        // plaintext file's mode)
        assert_eq!(load(&file).unwrap().0.agents, [router]);
        let api = Agent::new("api", Kind::Anthropic);
        put_agent(&file, &api).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.ends_with("[agents.api]\nkind = \"anthropic\"\n"), "the default keyring needs no line: {text}");
    }

    #[test]
    fn a_change_that_would_not_read_back_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, COMMENTED).unwrap();
        let no_model = Agent { base_url: Some("http://localhost/v1".into()), ..Agent::new("x", Kind::OpenAiCompatible) };
        assert_eq!(put_agent(&file, &no_model), Err("x: the settings would not read back as entered".into()));
        assert!(put_agent(&file, &Agent::new("../up", Kind::Codex)).is_err());
        assert_eq!(set_default(&file, Some("nobody")), Err("default: no Agent is named nobody".into()));
        assert_eq!(set_route(&file, Feature::Lineage, Some("nobody")), Err("routing.lineage: no Agent is named nobody".into()));
        let project = Project { path: "/work".into(), default: Some("nobody".into()), local_only: false, send_to: vec![] };
        assert_eq!(set_project(&file, &project), Err("projects.\"/work\": no Agent is named nobody".into()));
        assert!(set_project(&file, &Project { path: "work".into(), local_only: true, ..Project::default() }).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), COMMENTED);
        std::fs::write(&file, "agents = 3\n").unwrap();
        assert_eq!(put_agent(&file, &local()), Err("agents.toml writes agents in a form Lenz does not edit: change it by hand".into()));
        std::fs::write(&file, "[agents\n").unwrap();
        assert!(set_default(&file, None).unwrap_err().starts_with("agents.toml has an error; fix it by hand first"));
    }

    #[test]
    fn removing_an_agent_removes_every_choice_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, COMMENTED).unwrap();
        put_agent(&file, &local()).unwrap();
        set_route(&file, Feature::Lineage, Some("local")).unwrap();
        set_project(&file, &Project { path: "/work/a".into(), default: Some("claude".into()), local_only: true, send_to: vec![] }).unwrap();
        set_project(&file, &Project { path: "/work/b".into(), default: Some("claude".into()), local_only: false, send_to: vec![] }).unwrap();
        remove_agent(&file, "claude").unwrap();
        let (config, _) = load(&file).unwrap();
        assert_eq!(config.agents, [local()]);
        assert_eq!(config.default, None);
        assert_eq!(config.routing, [(Feature::Lineage, "local".to_owned())]);
        assert_eq!(config.projects, [Project { path: "/work/a".into(), default: None, local_only: true, send_to: vec![] }, Project { path: "/work/b".into(), ..Project::default() }]);
        // the empty project entry goes once nothing is chosen for it
        set_project(&file, &Project { path: "/work/b".into(), ..Project::default() }).unwrap();
        set_project(&file, &Project { path: "/work/a".into(), ..Project::default() }).unwrap();
        set_route(&file, Feature::Lineage, None).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("[projects") && !text.contains("[routing") && text.contains("[future]\nthing = 1"), "{text}");
    }

    #[test]
    fn defaults_and_routes_round_trip_from_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("deeper/lenz").join(FILE);
        put_agent(&file, &Agent::new("codex", Kind::Codex)).unwrap();
        put_agent(&file, &local()).unwrap();
        set_default(&file, Some("codex")).unwrap();
        set_route(&file, Feature::Sketch, Some("local")).unwrap();
        set_project(&file, &Project { path: "/work".into(), default: Some("local".into()), local_only: true, send_to: vec![] }).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, format!("{TEMPLATE}default = \"codex\"\n\n[agents.codex]\nkind = \"codex\"\n\n[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"qwen\"\ncontext = 8192\n\n[routing]\nsketch = \"local\"\n\n[projects.\"/work\"]\ndefault = \"local\"\nlocal_only = true\n"));
        let (config, problems) = load(&file).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!((config.default.as_deref(), config.routing.len(), config.projects.len()), (Some("codex"), 1, 1));
        set_default(&file, None).unwrap();
        assert_eq!(load(&file).unwrap().0.default, None);
    }

    #[test]
    fn a_new_default_goes_under_the_files_header_and_a_tables_own_comment_stays_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, "# Mine.\n\n# The CLI.\n[agents.claude]\nkind = \"claude-code\"\n").unwrap();
        set_default(&file, Some("claude")).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Mine.\n\ndefault = \"claude\"\n\n# The CLI.\n[agents.claude]\nkind = \"claude-code\"\n");
        std::fs::write(&file, "# The CLI.\n[agents.claude]\nkind = \"claude-code\"\n").unwrap();
        set_default(&file, Some("claude")).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "default = \"claude\"\n# The CLI.\n[agents.claude]\nkind = \"claude-code\"\n",
            "with no blank line the comment is the table's");
    }

    #[cfg(unix)]
    #[test]
    fn a_new_file_is_private_an_existing_one_keeps_its_mode_and_a_link_is_written_through() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        put_agent(&file, &local()).unwrap();
        assert_eq!(mode(&file), 0o600, "a new file is private");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        set_default(&file, Some("local")).unwrap();
        assert_eq!(mode(&file), 0o640, "the user's choice stays");
        let link = dir.path().join("linked.toml");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        set_default(&link, None).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
        assert_eq!(load(&file).unwrap().0.default, None, "the target changed");
    }
}
