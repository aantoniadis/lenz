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
    assert_eq!((active.id.as_str(), active.locality, active.label()), ("local", Some("local"), "local · local".to_string()));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Reloaded agents.toml: 1 Agent"));
    assert!(s.state().agents().is_none(), "Reload Agents does not open the dialog");
}

#[test]
fn ai_features_off_hides_and_refuses_every_ai_command_and_reads_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let root = d.path().join("project");
    tree(&root, &["main.rs"]);
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    open(&mut s, Command::Open(root.join("main.rs")), "main.rs");
    assert!(s.state().ai_on(), "this fixture's Agents turn the setting on");
    s.dispatch(Command::SetAiFeatures(false));
    assert!(!s.state().ai_on());
    assert_eq!(s.action(CommandId::AiFeatures), CatalogAction::Command(Command::SetAiFeatures(true)));
    assert!(!CommandId::AiFeatures.is_ai(), "the setting itself shows while AI is off");
    assert_eq!((s.state().hidden(CommandId::AiFeatures), s.disabled(CommandId::AiFeatures), s.state().setting(CommandId::AiFeatures)), (false, None, Some(false)));

    let listed: Vec<CommandId> = s.actions().iter().chain(&s.command_menu()).map(|a| a.id).collect();
    for id in CommandId::ALL.into_iter().filter(|id| id.is_ai()) {
        assert!(s.state().hidden(id) && !listed.contains(&id), "{id:?} is in no menu");
        assert_eq!(s.disabled(id), Some(crate::session::AI_OFF), "{id:?}");
    }
    for group in [crate::actions::CommandGroup::Lineage, crate::actions::CommandGroup::Sketch] {
        assert!(!s.group_shown(group), "{group:?} leaves no empty submenu");
    }
    // However a command is reached, nothing opens and agents.toml is not read.
    let before = s.state().messages.len();
    for command in [Command::OpenAgents, Command::ReloadAgents,
        Command::Lineage(crate::session::LineageCommand::Ask { direction: lenz_agent::result::lineage::Direction::CameFrom, filter: None }),
        Command::Sketch(crate::session::SketchCommand::Open { compare: false }), Command::Sketch(crate::session::SketchCommand::OpenClass),
        Command::Recording(crate::session::RecordingCommand::Start)] {
        s.dispatch(command);
    }
    assert!(s.state().agents().is_none() && s.state().active_agent().is_none() && s.agent_status().is_none());
    assert!(s.state().lineage().is_none() && s.state().sketch().is_none() && s.state().case_picker().is_none());
    assert_eq!(s.state().messages.len(), before, "a refused command says nothing");
    assert_eq!(files(paths.agents.parent().unwrap()), ["agents.toml"], "nothing was written");

    // On again, the same commands are back.
    s.dispatch(Command::SetAiFeatures(true));
    assert_eq!(s.disabled(CommandId::AiAgents), None);
    assert!(s.command_menu().iter().any(|a| a.id == CommandId::AiAgents));
    s.dispatch(Command::ReloadAgents);
    assert_eq!(s.agent_status(), Some(("AI: local · local".to_string(), false)));
}

#[test]
fn ai_features_are_off_in_a_new_session_and_the_setting_is_remembered() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("session");
    let mut s = session(&dir);
    assert!(!s.state().ai_on(), "off until the user turns it on");
    assert!(s.state().agents().is_none() && s.agent_status().is_none());
    assert!(s.command_menu().iter().all(|a| !a.id.is_ai()));
    s.dispatch(Command::SetAiFeatures(true));
    assert!(s.state().ai_on());
    assert!(saved(&dir, |s| s.state().ai_on()), "the next session starts with AI Features on");
    s.dispatch(Command::SetAiFeatures(false));
    assert!(saved(&dir, |s| !s.state().ai_on()), "and off again once turned off");
}

#[test]
fn turning_ai_features_off_closes_the_dialog_and_forgets_the_status_bars_agent() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths) = agents_session(d.path(), TestAgentsHost::default());
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    s.dispatch(Command::OpenAgents);
    assert!(s.state().agents().is_some() && s.agent_status().is_some());
    s.dispatch(Command::SetAiFeatures(false));
    assert!(s.state().agents().is_none(), "AI Agents… closes");
    assert!(s.state().active_agent().is_none() && s.agent_status().is_none(), "the status bar's Agent goes");
    s.dispatch(Command::Agents(setup::Command::Back));
    s.dispatch(Command::SetAiFeatures(true));
    assert!(s.state().agents().is_none() && s.agent_status().is_none(), "turning it on again reads nothing by itself");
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
    assert_eq!((active.id.as_str(), active.locality), ("router", Some("remote")));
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

const REMOTE: &str = r#"default = "router"
[agents.router]
kind = "openai-compatible"
base_url = "https://openrouter.ai/api/v1"
model = "qwen/qwen3-coder"
api_key_env = "OPENROUTER_API_KEY"
[agents.local]
kind = "openai-compatible"
base_url = "http://127.0.0.1:9/v1"
model = "qwen"
"#;

/// A session with `config` as `agents.toml` and an open project folder; returns the session, its paths and the folder.
fn project_session(d: &Path, config: &str, host: TestAgentsHost) -> (Session, AgentsPaths, PathBuf) {
    let (mut s, paths) = agents_session(d, host);
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, config).unwrap();
    let root = d.join("project");
    tree(&root, &["main.rs"]);
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    (s, paths, lenz_agent::policy::real_folder(&root))
}

#[test]
fn code_goes_to_a_remote_agent_only_after_the_user_agrees_once_for_the_project() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, paths, root) = project_session(d.path(), REMOTE, TestAgentsHost::default());
    assert_eq!(s.consent_text(), None);
    assert!(s.consent_choices().is_empty());

    s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method and the code it calls").unwrap();
    let text = s.consent_text().expect("a first send to a remote Agent asks");
    assert!(text.contains("this method and the code it calls"), "{text}");
    assert!(text.contains("router") && text.contains("openrouter.ai"), "{text}");
    assert!(text.contains(&root.display().to_string()), "it names the project it remembers the answer for: {text}");
    assert!(s.agent_sends_for_test().is_empty(), "nothing is sent while it asks");
    assert_eq!(s.consent_choices().iter().map(|c| c.0).collect::<Vec<_>>(), ["Send", "Cancel"]);
    let before = std::fs::read(&paths.agents).unwrap();

    // Cancel sends nothing and remembers nothing.
    s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Cancel));
    assert_eq!(s.consent_text(), None);
    assert!(s.agent_sends_for_test().is_empty());
    assert_eq!(std::fs::read(&paths.agents).unwrap(), before, "Cancel writes nothing");
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Nothing was sent to router"));

    // Send runs the command and remembers the destination: the next command does not ask.
    s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").unwrap();
    s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Send));
    assert_eq!(s.agent_sends_for_test(), ["router"]);
    let written = std::fs::read_to_string(&paths.agents).unwrap();
    assert!(written.contains("send_to = [\"openrouter.ai\"]"), "{written}");
    assert!(written.starts_with(REMOTE), "the rest of the file is kept: {written}");
    s.ask_agent_for_test(crate::session::AiFeature::Sketch, "another method").unwrap();
    assert_eq!(s.consent_text(), None, "the project agreed to this destination");
    assert_eq!(s.agent_sends_for_test(), ["router", "router"]);
    assert_eq!(files(paths.agents.parent().unwrap()), ["agents.toml"], "consent writes only agents.toml");

    // Forget Consent in AI Agents… takes it back.
    s.dispatch(Command::OpenAgents);
    s.dispatch(Command::Agents(setup::Command::ForgetConsent));
    s.dispatch(Command::CloseAgents);
    s.ask_agent_for_test(crate::session::AiFeature::Sketch, "another method").unwrap();
    assert!(s.consent_text().is_some(), "after Forget Consent Lenz asks again");
}

#[test]
fn keys_answer_the_confirmation_alike_in_both_adapters() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _, _) = project_session(d.path(), REMOTE, TestAgentsHost::default());
    let key = |name: &'static str, control: bool| lenz_content::field_edit::Key { name, text: None, control, command: false, alt: false, shift: false };
    assert_eq!(s.consent_key(&key("enter", false)), None, "no confirmation, no answer");
    s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").unwrap();
    use crate::session::ConsentChoice::{Cancel, Send};
    for (name, control, choice) in [("enter", false, Some(Send)), ("s", false, Some(Send)), ("escape", false, Some(Cancel)), ("c", false, Some(Cancel)), ("c", true, None), ("x", false, None)] {
        assert_eq!(s.consent_key(&key(name, control)), choice, "{name} control={control}");
    }
}

#[test]
fn a_local_agent_never_asks_and_local_agents_only_holds_back_remote_ones() {
    let d = tempfile::tempdir().unwrap();
    let local_first = REMOTE.replace("default = \"router\"", "default = \"local\"");
    let (mut s, paths, root) = project_session(d.path(), &local_first, TestAgentsHost::default());
    s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").unwrap();
    assert_eq!(s.consent_text(), None, "code that stays on this computer needs no confirmation");
    assert_eq!(s.agent_sends_for_test(), ["local"]);

    // The project keeps code on this computer: a remote default cannot run, and nothing asks.
    let project = format!("{REMOTE}\n[projects.\"{}\"]\nlocal_only = true\n", root.display());
    std::fs::write(&paths.agents, project).unwrap();
    let refused = s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").unwrap_err();
    assert!(refused.starts_with("router: "), "{refused}");
    assert_eq!(s.consent_text(), None);
    assert_eq!(s.agent_sends_for_test(), ["local"]);
    assert_eq!(s.agent_status().map(|(_, unavailable)| unavailable), Some(true), "the status bar shows the Agent cannot run here");
}

#[test]
fn codex_waits_for_trusted_project_tools_and_the_status_bar_follows_the_trust() {
    let d = tempfile::tempdir().unwrap();
    let codex = "default = \"codex\"\n[agents.codex]\nkind = \"codex\"\n";
    let (mut s, _, _) = project_session(d.path(), codex, TestAgentsHost { programs: vec!["codex"], ..Default::default() });
    let refused = s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").unwrap_err();
    assert!(refused.starts_with("codex: "), "{refused}");
    assert_eq!(s.agent_status().map(|(_, unavailable)| unavailable), Some(true));

    s.dispatch(Command::SetProjectToolsTrusted(true));
    settle(&mut s, |s| s.disabled(CommandId::UntrustProjectTools).is_none());
    assert_eq!(s.agent_status(), Some(("AI: codex · remote".into(), false)), "trusted: the status bar's Codex may run");
    s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").unwrap();
    assert!(s.consent_text().expect("Codex sends code to OpenAI: it asks first").contains("OpenAI"));
    s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Send));
    assert_eq!(s.agent_sends_for_test(), ["codex"]);

    s.dispatch(Command::SetProjectToolsTrusted(false));
    settle(&mut s, |s| s.agent_status().is_some_and(|(_, unavailable)| unavailable));
    assert!(s.ask_agent_for_test(crate::session::AiFeature::Lineage, "this method").is_err(), "restricted again: Codex cannot run");
    assert_eq!(s.agent_sends_for_test(), ["codex"]);
}
