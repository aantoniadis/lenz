use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use crate::config::Feature;

/// A computer with `claude` on PATH, given environment variables and an in-memory secret store.
#[derive(Default)]
struct Fake {
    programs: Vec<&'static str>,
    env: HashMap<&'static str, &'static str>,
    keys: RefCell<HashMap<String, String>>,
    refuse_forget: bool,
}

impl Host for Fake {
    fn program(&self, name: &str) -> Option<PathBuf> { self.programs.contains(&name).then(|| PathBuf::from("/usr/bin").join(name)) }
    fn env(&self, name: &str) -> Option<String> { self.env.get(name).map(|v| (*v).to_owned()) }
    fn read_key(&self, agent: &Agent) -> Result<Option<String>, String> {
        Ok(match &agent.key { Key::Env(name) => self.env(name), Key::None => None, _ => self.keys.borrow().get(&agent.id).cloned() })
    }
    fn write_key(&self, agent: &Agent, key: &str) -> Result<(), String> { self.keys.borrow_mut().insert(agent.id.clone(), key.into()); Ok(()) }
    fn forget_key(&self, agent: &Agent) -> Result<(), String> {
        if self.refuse_forget { return Err("the keyring is locked".into()); }
        self.keys.borrow_mut().remove(&agent.id);
        Ok(())
    }
}

fn paths(dir: &tempfile::TempDir) -> Paths { Paths { agents: dir.path().join("agents.toml"), secrets: dir.path().join("secrets.toml") } }

fn run(setup: &mut Setup, host: &Fake, commands: impl IntoIterator<Item = Command>) {
    for command in commands {
        let effect = setup.command(command.clone(), host);
        assert!(matches!(effect, Effect::None), "{command:?} gave {effect:?}");
    }
}

fn focus(setup: &mut Setup, host: &Fake, id: FieldId) {
    let Page::Form(form) = setup.page() else { panic!("not a form: {:?}", setup.page()) };
    let i = form.fields.iter().position(|f| f.id == id).unwrap_or_else(|| panic!("no {id:?} field"));
    run(setup, host, [Command::Focus(i)]);
}

fn type_in(setup: &mut Setup, host: &Fake, id: FieldId, text: &str) {
    focus(setup, host, id);
    run(setup, host, [Command::SetText(text.into())]);
}

fn form(setup: &Setup) -> &Form { match setup.page() { Page::Form(form) => form, other => panic!("not a form: {other:?}") } }

fn files(dir: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn first_use_offers_what_lenz_detects_and_saving_one_makes_it_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let host = Fake { programs: vec!["claude"], env: HashMap::from([("ANTHROPIC_API_KEY", "sk-ant-secret")]), ..Fake::default() };
    let mut setup = Setup::open(paths(&dir), Place::default(), &host);
    assert_eq!(setup.title(), "Choose an Agent");
    let Page::Choose(choose) = setup.page() else { panic!() };
    assert_eq!(choose.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), ["Claude Code", "Anthropic API"]);
    assert!(files(&dir).is_empty(), "opening writes nothing");

    run(&mut setup, &host, [Command::Down, Command::Pick]);
    assert_eq!(setup.title(), "Add Agent");
    assert_eq!(form(&setup).value(FieldId::KeyStore), "Environment variable");
    assert_eq!(form(&setup).value(FieldId::KeyEnv), "ANTHROPIC_API_KEY");
    run(&mut setup, &host, [Command::Save]);
    assert_eq!(setup.page(), &Page::List);
    assert_eq!(setup.notice().unwrap().text, "Saved anthropic; it is the default Agent");
    assert_eq!(setup.rows().len(), 1);
    assert_eq!((setup.rows()[0].status.clone(), setup.rows()[0].default), (Status::Ready, true));
    let text = std::fs::read_to_string(&paths(&dir).agents).unwrap();
    assert!(text.contains("api_key_env = \"ANTHROPIC_API_KEY\"") && !text.contains("sk-ant"), "{text}");
    assert_eq!(files(&dir), ["agents.toml"], "only agents.toml changes");
    assert!(host.keys.borrow().is_empty());
}

#[test]
fn an_endpoint_form_picks_a_kind_then_its_fields_and_refuses_what_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let host = Fake::default();
    let mut setup = Setup::open(paths(&dir), Place::default(), &host);
    run(&mut setup, &host, [Command::Manually]);
    assert_eq!(form(&setup).fields.iter().map(|f| f.id).collect::<Vec<_>>(),
        [FieldId::Kind, FieldId::Name, FieldId::Command, FieldId::Model, FieldId::Tokens]);
    focus(&mut setup, &host, FieldId::Kind);
    run(&mut setup, &host, [Command::Cycle(1), Command::Cycle(1), Command::Cycle(1)]);
    assert_eq!(form(&setup).kind(), Kind::OpenAiCompatible);
    assert_eq!(form(&setup).fields.iter().map(|f| f.id).collect::<Vec<_>>(), [FieldId::Kind, FieldId::Name, FieldId::Preset, FieldId::BaseUrl,
        FieldId::Model, FieldId::Context, FieldId::Mode, FieldId::KeyStore, FieldId::Tokens]);
    // A typed field cannot be cycled, and a refused command only says why.
    focus(&mut setup, &host, FieldId::Name);
    let before = form(&setup).clone();
    run(&mut setup, &host, [Command::Cycle(1)]);
    assert_eq!(form(&setup), &before);
    assert_eq!(setup.notice().unwrap().text, "This field is typed, not chosen");

    type_in(&mut setup, &host, FieldId::Name, "local qwen");
    type_in(&mut setup, &host, FieldId::Tokens, "500");
    run(&mut setup, &host, [Command::Save]);
    let errors: Vec<(FieldId, String)> = form(&setup).fields.iter().filter_map(|f| Some((f.id, f.error.clone()?))).collect();
    assert_eq!(errors, [
        (FieldId::Name, "Use letters, digits, - and _ (at most 64)".into()),
        (FieldId::BaseUrl, "Give the endpoint's address, like http://127.0.0.1:11434/v1".into()),
        (FieldId::Model, "Name the model, or List Models".into()),
        (FieldId::Tokens, "A number of tokens, at least 1,000".into()),
    ]);
    assert_eq!(form(&setup).focused().unwrap().id, FieldId::Name, "focus goes to the first problem");
    assert!(files(&dir).is_empty(), "nothing is written");

    focus(&mut setup, &host, FieldId::Preset);
    run(&mut setup, &host, [Command::Cycle(1)]);
    assert_eq!(form(&setup).value(FieldId::Preset), "OpenRouter");
    assert_eq!(form(&setup).value(FieldId::BaseUrl), "https://openrouter.ai/api/v1");
    assert_eq!(form(&setup).value(FieldId::KeyStore), "OS keyring", "a hosted preset takes a key");
    assert!(form(&setup).fields.iter().any(|f| f.id == FieldId::Key && f.input == Input::Secret));
    type_in(&mut setup, &host, FieldId::Name, "router");
    type_in(&mut setup, &host, FieldId::Model, "qwen/qwen3-coder");
    type_in(&mut setup, &host, FieldId::Tokens, "150,000");
    type_in(&mut setup, &host, FieldId::Key, "sk-or-secret");
    run(&mut setup, &host, [Command::Save]);
    assert_eq!(setup.notice().unwrap().text, "Saved router; it is the default Agent");
    assert_eq!(host.keys.borrow().get("router").map(String::as_str), Some("sk-or-secret"));
    let text = std::fs::read_to_string(&paths(&dir).agents).unwrap();
    assert!(text.contains("max_question_tokens = 150000") && !text.contains("sk-or"), "{text}");
    assert_eq!(setup.rows()[0].status, Status::Ready);
    assert_eq!(setup.rows()[0].locality, Some("remote"));

    // Editing shows no key and keeps the stored one when left empty.
    run(&mut setup, &host, [Command::Edit]);
    assert_eq!(form(&setup).value(FieldId::Key), "");
    assert_eq!(form(&setup).fields.iter().find(|f| f.id == FieldId::Key).unwrap().hint.as_deref(), Some("Leave empty to keep the stored key"));
    assert_eq!(form(&setup).fields[0].input, Input::Fixed, "an Agent's kind is fixed once saved");
    run(&mut setup, &host, [Command::Save]);
    assert_eq!(host.keys.borrow().get("router").map(String::as_str), Some("sk-or-secret"));
}

#[test]
fn renaming_moves_the_key_and_every_choice_and_deleting_forgets_the_key_first() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(&dir);
    let project = dir.path().join("shop");
    std::fs::create_dir(&project).unwrap();
    let project = crate::policy::real_folder(&project);
    std::fs::write(&p.agents, format!("default = \"api\"\n\n[routing]\nsketch = \"api\"\n\n[agents.api]\nkind = \"anthropic\"\n\n[agents.claude]\nkind = \"claude-code\"\n\n[projects.\"{}\"]\ndefault = \"api\"\n", project.display())).unwrap();
    let host = Fake { programs: vec!["claude"], ..Fake::default() };
    host.keys.borrow_mut().insert("api".into(), "sk-ant-secret".into());
    let mut setup = Setup::open(p.clone(), Place { folder: Some(&project), trusted: true }, &host);
    assert_eq!(setup.rows().iter().map(|r| (r.id.as_str(), r.default)).collect::<Vec<_>>(), [("api", true), ("claude", false)]);

    run(&mut setup, &host, [Command::Edit]);
    type_in(&mut setup, &host, FieldId::Name, "claude");
    run(&mut setup, &host, [Command::Save]);
    assert_eq!(form(&setup).fields[1].error.as_deref(), Some("claude is taken by another Agent"));
    type_in(&mut setup, &host, FieldId::Name, "anthropic");
    run(&mut setup, &host, [Command::Save]);
    let (config, _) = load(&p.agents);
    assert_eq!(config.agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["anthropic", "claude"]);
    assert_eq!(config.default.as_deref(), Some("anthropic"));
    assert_eq!(config.routing, [(Feature::Sketch, "anthropic".to_owned())]);
    assert_eq!(config.projects[0].default.as_deref(), Some("anthropic"));
    assert_eq!(host.keys.borrow().clone(), HashMap::from([("anthropic".to_owned(), "sk-ant-secret".to_owned())]));
    assert_eq!(setup.rows()[setup.selected()].id, "anthropic");

    // A key that cannot be removed keeps the Agent.
    let stuck = Fake { refuse_forget: true, programs: vec!["claude"], ..Fake::default() };
    run(&mut setup, &stuck, [Command::Delete]);
    assert_eq!(setup.title(), "Delete Agent");
    run(&mut setup, &stuck, [Command::ConfirmDelete]);
    assert!(setup.notice().unwrap().text.starts_with("anthropic was not deleted: its key could not be removed"));
    assert_eq!(setup.rows().len(), 2);

    run(&mut setup, &host, [Command::Delete, Command::ConfirmDelete]);
    assert_eq!(setup.notice().unwrap().text, "Deleted anthropic");
    assert!(host.keys.borrow().is_empty());
    let (config, _) = load(&p.agents);
    assert_eq!((config.agents.len(), config.default, config.routing.len()), (1, None, 0));
}

#[test]
fn commands_say_why_they_are_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(&dir);
    std::fs::write(&p.agents, "default = \"claude\"\n[agents.claude]\nkind = \"claude-code\"\n").unwrap();
    let host = Fake::default();
    let mut setup = Setup::open(p.clone(), Place::default(), &host);
    assert_eq!(setup.rows()[0].status.label(), "Not found");
    let enabled: Vec<(&str, Option<String>)> = setup.actions().into_iter().map(|a| (a.label, a.enabled.err())).collect();
    assert_eq!(enabled, [("Add…", None), ("Edit…", None), ("Test", None), ("Set Default", Some("claude is the default already".into())),
        ("Delete…", None), ("Local Agents Only", Some("Open a project folder first".into())), ("Forget Consent", Some("Open a project folder first".into())),
        ("Reload Agents", None), ("Close", None)]);
    assert_eq!(setup.available(&Command::Save).unwrap_err(), "Not on this page");

    std::fs::write(&p.agents, "[agents.x]\nkind = \"mystery\"\n").unwrap();
    run(&mut setup, &host, [Command::Reload]);
    assert!(setup.rows().is_empty());
    assert!(setup.notice().unwrap().error && setup.notice().unwrap().text.starts_with("agents.toml has 1 problem(s), skipped:"));
    assert_eq!(setup.available(&Command::Edit).unwrap_err(), "Select an Agent first");
    assert!(matches!(setup.command(Command::Back, &host), Effect::Close));
}

#[test]
fn tests_and_model_lists_run_as_jobs_and_late_results_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(&dir);
    std::fs::write(&p.agents, "[agents.api]\nkind = \"anthropic\"\n").unwrap();
    let host = Fake::default();
    host.keys.borrow_mut().insert("api".into(), "sk-ant-secret".into());
    let mut setup = Setup::open(p, Place::default(), &host);
    let Effect::Job(job) = setup.command(Command::Test, &host) else { panic!() };
    assert!(matches!(&job.what, JobKind::Test { key: Some(k), .. } if k == "sk-ant-secret"));
    assert!(!format!("{job:?}").contains("sk-ant"), "a job's key is not printed");
    assert_eq!(setup.available(&Command::Test).unwrap_err(), "A Test is running");
    let card = Card { ok: true, lines: vec![("Tool calls".into(), "yes".into())], note: None, mode: Some(Mode::Explore), context: None };
    setup.finished(Done::Test(job.work + 1, Ok(card.clone())));
    assert_eq!(setup.tested(), None, "another job's result is dropped");
    setup.finished(Done::Test(job.work, Ok(card.clone())));
    assert_eq!((setup.tested(), setup.testing()), (Some(&("api".to_owned(), Ok(card.clone()))), None));

    // In a form: Test is busy until its card arrives; Cancel drops it.
    run(&mut setup, &host, [Command::Edit]);
    let Effect::Job(job) = setup.command(Command::Test, &host) else { panic!() };
    assert_eq!(form(&setup).busy, Some(Busy::Testing));
    assert_eq!(setup.available(&Command::Save).unwrap_err(), "A Test is running");
    setup.finished(Done::Test(job.work, Err("The endpoint refused the key (401)".into())));
    assert_eq!(form(&setup).card, Some(Err("The endpoint refused the key (401)".into())));
    let Effect::Job(job) = setup.command(Command::Test, &host) else { panic!() };
    run(&mut setup, &host, [Command::Back]);
    setup.finished(Done::Test(job.work, Ok(card)));
    assert_eq!(setup.page(), &Page::List);

    // Listing models fills the model field and lets it cycle through them.
    run(&mut setup, &host, [Command::Add, Command::Manually]);
    focus(&mut setup, &host, FieldId::Kind);
    run(&mut setup, &host, [Command::Cycle(3)]);
    assert_eq!(setup.available(&Command::ListModels).unwrap_err(), "Give the base URL first");
    type_in(&mut setup, &host, FieldId::BaseUrl, "http://127.0.0.1:11434/v1");
    assert_eq!(form(&setup).value(FieldId::Preset), "Ollama", "a known address names its preset");
    let Effect::Job(job) = setup.command(Command::ListModels, &host) else { panic!() };
    setup.finished(Done::Models(job.work, Ok(vec!["qwen3:8b".into(), "llama3".into()])));
    assert_eq!(form(&setup).value(FieldId::Model), "qwen3:8b");
    focus(&mut setup, &host, FieldId::Model);
    run(&mut setup, &host, [Command::Cycle(1)]);
    assert_eq!(form(&setup).value(FieldId::Model), "llama3");
    type_in(&mut setup, &host, FieldId::Name, "ollama");
    run(&mut setup, &host, [Command::Save]);
    let row = setup.rows().iter().find(|r| r.id == "ollama").unwrap();
    assert!(row.locality == Some("local") && row.status == Status::Ready);
}

#[test]
fn a_pi_agent_takes_one_of_the_models_pi_lists() {
    let dir = tempfile::tempdir().unwrap();
    let host = Fake { programs: vec!["pi"], ..Fake::default() };
    let mut setup = Setup::open(paths(&dir), Place::default(), &host);
    run(&mut setup, &host, [Command::Pick]);
    assert_eq!((form(&setup).kind(), form(&setup).value(FieldId::Name)), (Kind::Pi, "pi"));
    let Effect::Job(job) = setup.command(Command::ListModels, &host) else { panic!() };
    setup.finished(Done::Models(job.work, Ok(vec!["cloud/big".into()])));
    assert_eq!(form(&setup).value(FieldId::Model), "", "Lenz picks none: the first may run anywhere");
    focus(&mut setup, &host, FieldId::Model);
    run(&mut setup, &host, [Command::Cycle(1)]);
    assert_eq!(form(&setup).value(FieldId::Model), "cloud/big", "the first step takes the first one");
    for wrong in ["", "qwen"] {
        type_in(&mut setup, &host, FieldId::Model, wrong);
        run(&mut setup, &host, [Command::Save]);
        assert_eq!(form(&setup).focused().unwrap().error.as_deref(), Some("Name the provider and the model, or List Models"), "{wrong:?}");
        assert!(matches!(setup.command(Command::Test, &host), Effect::None), "nothing is sent to a model nobody chose");
    }
    let Effect::Job(job) = setup.command(Command::ListModels, &host) else { panic!() };
    assert!(matches!(&job.what, JobKind::Models { agent, key: None } if agent.kind == Kind::Pi && agent.program() == Some("pi")));
    setup.finished(Done::Models(job.work, Ok(vec!["cloud/big".into(), "home/qwen:8b".into()])));
    focus(&mut setup, &host, FieldId::Model);
    assert_eq!(form(&setup).value(FieldId::Model), "qwen", "what was typed stays");
    type_in(&mut setup, &host, FieldId::Model, "home/qwen:8b:low");
    run(&mut setup, &host, [Command::Save]);
    let row = &setup.rows()[0];
    assert_eq!((row.model.as_deref(), row.locality, row.status.clone()), (Some("home/qwen:8b:low"), None, Status::Ready));
    assert_eq!(Active::of(setup.config(), Place::default()).unwrap().label(), "pi");
}

#[test]
fn back_walks_the_pages_and_choose_offers_local_servers_once() {
    let dir = tempfile::tempdir().unwrap();
    let host = Fake::default();
    let mut setup = Setup::open(paths(&dir), Place::default(), &host);
    assert_eq!(setup.available(&Command::Pick).unwrap_err(), "Nothing was found to set up: add another kind");
    let Effect::Job(job) = setup.command(Command::LookLocal, &host) else { panic!() };
    assert_eq!(setup.available(&Command::LookLocal).unwrap_err(), "Looking now");
    setup.finished(Done::Look(job.work, vec![]));
    assert_eq!(setup.notice().unwrap().text, "No server answers on the usual local ports");
    assert_eq!(setup.available(&Command::LookLocal).unwrap_err(), "Lenz looked already");
    run(&mut setup, &host, [Command::Manually, Command::Back]);
    assert_eq!(setup.title(), "Choose an Agent");
    assert!(matches!(setup.command(Command::Back, &host), Effect::Close), "no Agents: closing from Choose");
}

#[test]
fn the_status_item_names_the_active_agent_and_where_code_goes() {
    let (config, _) = (config::parse("[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"q\"\n").unwrap().0, ());
    assert_eq!(Active::of(&config, Place::default()).unwrap().label(), "local · local");
    let config = config::parse("default = \"c\"\n[agents.c]\nkind = \"claude-code\"\n[agents.d]\nkind = \"codex\"\n").unwrap().0;
    let active = Active::of(&config, Place::default()).unwrap();
    assert_eq!((active.label(), active.unavailable), ("c · remote".to_owned(), None));
    assert_eq!(Active::of(&config::parse("[agents.c]\nkind = \"claude-code\"\n[agents.d]\nkind = \"codex\"\n").unwrap().0, Place::default()), None, "several and no default");
}

#[test]
fn a_project_switches_to_local_agents_only_forgets_its_consent_and_restricted_mode_holds_codex_back() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(&dir);
    let project = dir.path().join("shop");
    std::fs::create_dir(&project).unwrap();
    let project = crate::policy::real_folder(&project);
    let agents = "# mine\ndefault = \"codex\"\n\n[agents.codex]\nkind = \"codex\"\n\n[agents.local]\nkind = \"openai-compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n";
    std::fs::write(&p.agents, format!("{agents}\n[projects.\"{}\"]\nsend_to = [\"codex\", \"openrouter.ai\"]\n", project.display())).unwrap();
    let host = Fake { programs: vec!["codex"], ..Fake::default() };
    let restricted = Place { folder: Some(&project), trusted: false };
    let mut setup = Setup::open(p.clone(), restricted, &host);
    let status = |s: &Setup| s.rows().iter().map(|r| (r.id.clone(), r.status.label().to_owned(), r.status.reason().map(str::to_owned))).collect::<Vec<_>>();
    assert_eq!(status(&setup), [("codex".into(), "Unsupported here".into(), Some(crate::policy::TRUST_CODEX.into())), ("local".into(), "Ready".into(), None)]);
    assert_eq!(Active::of(setup.config(), restricted).unwrap().unavailable, Some(crate::policy::TRUST_CODEX));
    let line = setup.project_line().unwrap();
    assert!(line.ends_with("· Restricted: any Agent · code may go to codex, openrouter.ai"), "{line}");

    run(&mut setup, &host, [Command::LocalOnly]);
    assert_eq!(setup.notice().unwrap().text, "Only local Agents run in this project now");
    assert!(setup.project_line().unwrap().contains("local Agents only"));
    assert_eq!(setup.actions().iter().find(|a| a.command == Command::LocalOnly).unwrap().label, "Allow Remote Agents");
    assert_eq!(status(&setup)[0].2.as_deref(), Some(crate::policy::LOCAL_ONLY), "local-only says why first");
    run(&mut setup, &host, [Command::ForgetConsent]);
    assert_eq!(setup.notice().unwrap().text, "Lenz asks again before sending this project's code anywhere");
    assert_eq!(setup.available(&Command::ForgetConsent).unwrap_err(), "This project has not agreed to send code anywhere");
    let written = std::fs::read_to_string(&p.agents).unwrap();
    assert!(written.starts_with(agents) && written.contains("local_only = true") && !written.contains("send_to"), "{written}");
    run(&mut setup, &host, [Command::LocalOnly]);
    assert_eq!(std::fs::read_to_string(&p.agents).unwrap().trim_end(), agents.trim_end(), "an empty project entry goes");
    assert_eq!(files(&dir), ["agents.toml", "shop"], "nothing but agents.toml was written");

    let trusted = Setup::open(p, Place { folder: Some(&project), trusted: true }, &host);
    assert_eq!(status(&trusted)[0].1, "Ready");
}

/// Claude Code in Lenz's terminal needs no Agent, and its answer must be possible to take back all the same.
#[test]
fn what_a_project_decided_can_be_changed_without_any_agent() {
    for (decided, command, after) in [("send_to = [\"claude-code\"]", Command::ForgetConsent, "any Agent · asks before sending code anywhere"),
        ("local_only = true", Command::LocalOnly, "any Agent · asks before sending code anywhere")] {
        let dir = tempfile::tempdir().unwrap();
        let (p, folder, host) = (paths(&dir), crate::policy::real_folder(dir.path()), Fake::default());
        std::fs::write(&p.agents, format!("[projects.\"{}\"]\n{decided}\n", folder.display())).unwrap();
        let mut setup = Setup::open(p, Place { folder: Some(&folder), trusted: true }, &host);
        assert!(matches!(setup.page(), Page::List), "{decided}");
        run(&mut setup, &host, [Command::Add]);
        assert!(matches!(setup.page(), Page::Choose(_)));
        run(&mut setup, &host, [Command::Back, command]);
        assert!(setup.project_line().unwrap().ends_with(after), "{:?}", setup.project_line());
    }
}
