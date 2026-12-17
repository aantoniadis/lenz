//! The AI Agents dialog through the session: opened only by a command, its work off the UI thread, results of a
//! closed dialog dropped, the status bar's Agent, and Reload Agents. Every test uses a temporary folder and an
//! in-memory keyring.
use super::*;
use crate::actions::{CatalogAction, InterfaceAction};
use crate::session::{AgentsPaths, TestAgentsHost};
use lenz_agent::setup::{self, FieldId, Page};

fn agents_session(d: &Path, host: TestAgentsHost) -> (Session, AgentsPaths) {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(host));
    (s, paths)
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

/// Steps the form's choice `id` until it reads `value`.
fn choose(s: &mut Session, id: FieldId, value: &str) {
    let Page::Form(form) = dialog(s).page() else { panic!("{:?}", dialog(s).page()) };
    let at = form.fields.iter().position(|f| f.id == id).unwrap_or_else(|| panic!("no {id:?}"));
    s.dispatch(Command::Agents(setup::Command::Focus(at)));
    for _ in 0..12 {
        if matches!(dialog(s).page(), Page::Form(f) if f.value(id) == value) { return; }
        s.dispatch(Command::Agents(setup::Command::Cycle(1)));
    }
    panic!("{id:?} never reads {value}");
}

fn dialog(s: &Session) -> &setup::Setup { s.state().agents().expect("the AI Agents dialog is open") }

const LOCAL: &str = r#"default = "local"
[agents.local]
kind = "openai-compatible"
base_url = "http://127.0.0.1:9/v1"
model = "qwen"
"#;

#[test]
fn ai_agents_is_offered_in_the_menu_and_first_use_chooses_from_what_lenz_detects() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost { programs: vec!["claude"], ..Default::default() });
    let menu = s.command_menu();
    for id in [CommandId::AiAgents, CommandId::ReloadAgents] {
        let row = menu.iter().find(|a| a.id == id).unwrap_or_else(|| panic!("{id:?} is in the command menu"));
        assert_eq!(row.disabled, None);
        assert_eq!(id.group(), crate::actions::CommandGroup::Application);
    }
    assert_eq!(CommandId::AiAgents.label(), "AI Agents…");
    assert_eq!(s.action(CommandId::AiAgents), CatalogAction::Interface(InterfaceAction::AiAgents));
    assert_eq!(s.action(CommandId::ReloadAgents), CatalogAction::Command(Command::ReloadAgents));

    s.dispatch(Command::OpenAgents);
    assert_eq!(dialog(&s).title(), "Choose an Agent");
    let Page::Choose(choose) = dialog(&s).page() else { panic!("{:?}", dialog(&s).page()) };
    assert_eq!(choose.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), ["Claude Code"]);
    assert_eq!(s.state().active_agent(), None, "no Agent is set up");
    s.dispatch(Command::Agents(setup::Command::Manually));
    assert_eq!(dialog(&s).title(), "Add Agent");
    s.dispatch(Command::Agents(setup::Command::Back));
    assert_eq!(dialog(&s).title(), "Choose an Agent", "Cancel returns to the choice");
    s.dispatch(Command::Agents(setup::Command::Back));
    assert!(s.state().agents().is_none(), "with no Agent set up, Escape from the choice closes the dialog");
    assert!(files(paths.agents.parent().unwrap()).is_empty(), "looking writes nothing");
}

#[test]
fn nothing_is_read_before_an_ai_command_and_then_the_status_bar_names_the_agent() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let root = d.path().join("project");
    tree(&root, &["main.rs"]);
    s.dispatch(Command::OpenRoot(root));
    settle(&mut s, |s| s.state().project.is_some());
    assert!(s.state().agents().is_none() && s.state().active_agent().is_none(), "Lenz reads agents.toml only for an AI command");

    s.dispatch(Command::ReloadAgents);
    let active = s.state().active_agent().expect("the default Agent");
    assert_eq!((active.id.as_str(), active.local, active.label()), ("local", true, "local · local".to_string()));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Reloaded agents.toml: 1 Agent"));
    assert!(s.state().agents().is_none(), "Reload Agents does not open the dialog");
}

#[test]
fn reload_agents_reports_the_problems_it_skipped_in_the_dialog_and_outside_it() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, format!("{LOCAL}[agents.typo]\nkind = \"openai-compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\nmode = \"guide\"\n")).unwrap();
    s.dispatch(Command::ReloadAgents);
    let said = s.state().messages.last().cloned().unwrap();
    assert!(said.starts_with("agents.toml has 1 problem(s), skipped: typo: mode"), "{said}");

    s.dispatch(Command::OpenAgents);
    assert_eq!(dialog(&s).rows().len(), 1);
    std::fs::write(&paths.agents, LOCAL.replace("model = \"qwen\"", "model = \"qwen\"\nmode = \"bogus\"")).unwrap();
    s.dispatch(Command::ReloadAgents);
    let notice = dialog(&s).notice().expect("the dialog shows the problem");
    assert!(notice.error && notice.text.contains("local"), "{notice:?}");
}

#[test]
fn a_refused_dialog_command_changes_nothing_but_the_notice() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    s.dispatch(Command::OpenAgents);
    assert_eq!(dialog(&s).page(), &Page::List);
    s.dispatch(Command::Agents(setup::Command::SetDefault));
    assert_eq!(dialog(&s).page(), &Page::List);
    assert_eq!(dialog(&s).notice().map(|n| (n.text.as_str(), n.error)), Some(("local is the default already", true)));
    assert_eq!(std::fs::read_to_string(&paths.agents).unwrap(), LOCAL);
    assert_eq!(files(paths.agents.parent().unwrap()), ["agents.toml"]);
}

#[test]
fn adding_an_agent_writes_only_agents_toml_and_the_secret_store_and_sets_the_status_bar() {
    let d = tempfile::tempdir().unwrap();
    let host = Arc::new(TestAgentsHost::default());
    let mut s = session(&d.path().join("session"));
    let paths = AgentsPaths { agents: d.path().join("config/lenz/agents.toml"), secrets: d.path().join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), host.clone());
    s.dispatch(Command::OpenAgents);
    s.dispatch(Command::Agents(setup::Command::Manually));
    let Page::Form(form) = dialog(&s).page() else { panic!("{:?}", dialog(&s).page()) };
    let field = |id: FieldId| form.fields.iter().position(|f| f.id == id).unwrap();
    let (kind, name) = (field(FieldId::Kind), field(FieldId::Name));
    // OpenAI-compatible, then the OpenRouter preset with its key in the keyring.
    let _ = kind;
    choose(&mut s, FieldId::Kind, "OpenAI-compatible endpoint");
    choose(&mut s, FieldId::Preset, "OpenRouter");
    for (id, text) in [(FieldId::Name, "router"), (FieldId::Model, "qwen/qwen3-coder"), (FieldId::Key, "sk-or-secret")] {
        let Page::Form(form) = dialog(&s).page() else { panic!() };
        let at = form.fields.iter().position(|f| f.id == id).unwrap_or_else(|| panic!("no {id:?} in {:?}", form.fields));
        s.dispatch(Command::Agents(setup::Command::Focus(at)));
        s.dispatch(Command::Agents(setup::Command::SetText(text.into())));
    }
    let _ = name;
    s.dispatch(Command::Agents(setup::Command::Save));
    assert_eq!(dialog(&s).page(), &Page::List, "{:?}", dialog(&s).notice());
    assert_eq!(dialog(&s).notice().unwrap().text, "Saved router; it is the default Agent");
    let active = s.state().active_agent().unwrap();
    assert_eq!((active.id.as_str(), active.local), ("router", false));
    assert_eq!(files(paths.agents.parent().unwrap()), ["agents.toml"], "the key is in the keyring, not in a file");
    assert!(!std::fs::read_to_string(&paths.agents).unwrap().contains("sk-or"));
    assert_eq!(host.keys.lock().unwrap().get("router").map(String::as_str), Some("sk-or-secret"));
    assert!(files(&d.path().join("project")).is_empty());
}

#[test]
fn a_test_runs_off_the_ui_thread_and_a_closed_dialogs_result_is_dropped() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    s.dispatch(Command::OpenAgents);
    s.dispatch(Command::Agents(setup::Command::Test));
    assert_eq!(dialog(&s).testing(), Some("local"), "the dialog shows the Test running");
    settle(&mut s, |s| s.state().agents().is_some_and(|d| d.tested().is_some()));
    let (agent, card) = dialog(&s).tested().unwrap();
    assert_eq!(agent, "local");
    assert!(card.as_ref().is_ok_and(|c| !c.ok) || card.is_err(), "nothing answers on port 9: {card:?}");

    // A Test whose dialog closed: its result never reaches the next dialog, which numbers its work afresh.
    s.dispatch(Command::Agents(setup::Command::Test));
    s.dispatch(Command::CloseAgents);
    assert!(s.state().agents().is_none());
    s.dispatch(Command::OpenAgents);
    let late = setup::Done::Test(1, Err("late".into()));
    s.dispatch(Completion::Agents { dialog: 1, done: late });
    assert!(dialog(&s).tested().is_none(), "a closed dialog's Test is dropped");
}

#[test]
fn keys_type_into_the_focused_field_through_the_shared_key_map_and_a_key_is_never_copied() {
    use lenz_content::field_edit::{Command as E, Key};
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = agents_session(d.path(), TestAgentsHost::default());
    s.dispatch(Command::OpenAgents);
    s.dispatch(Command::Agents(setup::Command::Manually));
    let Page::Form(form) = dialog(&s).page() else { panic!() };
    let name = form.fields.iter().position(|f| f.id == FieldId::Name).unwrap();
    s.dispatch(Command::Agents(setup::Command::Focus(name)));
    let press = |s: &mut Session, key: Key| { let command = s.agents_key(&key).expect("the dialog takes the key"); s.dispatch(command) };
    press(&mut s, Key { name: "a", control: true, ..Default::default() });
    for c in ["m", "y"] { press(&mut s, Key { name: c, text: Some(c), ..Default::default() }); }
    press(&mut s, Key { name: "left", ..Default::default() });
    press(&mut s, Key { name: "-", text: Some("-"), ..Default::default() });
    let Page::Form(form) = dialog(&s).page() else { panic!() };
    assert_eq!(form.value(FieldId::Name), "m-y");
    assert_eq!(s.state().agents_cursor().caret, Some(2));
    assert_eq!(s.agents_key(&Key { name: "escape", ..Default::default() }), Some(Command::Agents(setup::Command::Back)));

    choose(&mut s, FieldId::Kind, "Anthropic API");
    choose(&mut s, FieldId::KeyStore, "OS keyring");
    let Page::Form(form) = dialog(&s).page() else { panic!() };
    let key = form.fields.iter().position(|f| f.id == FieldId::Key).unwrap();
    s.dispatch(Command::Agents(setup::Command::Focus(key)));
    s.dispatch(Command::AgentsEdit(E::Insert("sk-ant-secret".into())));
    s.dispatch(Command::AgentsEdit(E::SelectAll));
    let effect = s.dispatch(Command::AgentsEdit(E::Copy));
    assert_eq!(effect.copy, None, "a key is never copied");
    s.dispatch(Command::AgentsEdit(E::Cut));
    let Page::Form(form) = dialog(&s).page() else { panic!() };
    assert_eq!(form.value(FieldId::Key), "sk-ant-secret", "nor cut");
    assert_eq!(form.value(FieldId::Name), "m-y", "typed values carry over when the kind changes");
}
