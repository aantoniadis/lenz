//! Claude Code in Lenz's terminal, through the session: when there is a connection, what the user is asked, and that
//! nothing goes out before the answer. A stand-in speaks over the real port; every folder is the test's own.
use super::*;
use crate::session::{AgentsPaths, ClaudeStatus, ConsentChoice, TestAgentsHost};
use crate::terminal::Command as T;
use lenz_agent::companion::{Folders, stand_in::{self, Claude}};
use lenz_agent::setup;
use serde_json::json;

const NOT_YET: &str = "The user has not let Lenz and Claude Code work together in this project yet. Tell them to choose \"Claude\" in Lenz's status bar, then try again.";

pub(super) struct F { pub d: tempfile::TempDir, pub s: Session, pub paths: AgentsPaths, pub folders: Folders }

impl F {
    pub fn root(&self, name: &str) -> PathBuf { self.d.path().join(name) }

    /// The files Lenz has where Claude Code looks for editors, and its private folders.
    fn left(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let of = |dir: &Path| dir.read_dir().into_iter().flatten().map(|e| e.unwrap().path()).collect();
        (of(&self.folders.claude.as_ref().unwrap().join("ide")), of(&self.folders.runtime))
    }

    fn listens(&self) -> bool { let (locks, private) = self.left(); locks.len() == 1 && private.len() == 1 }

    /// The folder the lock file names.
    fn named(&self) -> Option<PathBuf> {
        let lock: serde_json::Value = serde_json::from_slice(&std::fs::read(self.left().0.first()?).ok()?).ok()?;
        lock["workspaceFolders"][0].as_str().map(PathBuf::from)
    }

    pub fn claude(&mut self, pid: u32) -> Claude {
        let claude = Claude::start(&self.s.claude_env_for_test(), pid).unwrap();
        until(&mut self.s, |s| !matches!(s.claude_status(), None | Some(ClaudeStatus::NotConnected)));
        claude
    }

    pub fn answer(&mut self, choice: ConsentChoice) {
        self.s.dispatch(Command::ConnectClaudeCode);
        assert!(self.s.consent_text().is_some(), "the command asks");
        self.s.dispatch(Command::ConsentChoice(choice));
    }
}

/// AI Features on, `config` as `agents.toml` (ROOT stands for the test's folder), and the projects `shop` and `other`; none is open.
pub(super) fn fixture(config: &str, host: TestAgentsHost) -> F {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().canonicalize().unwrap();
    let mut s = session(&real.join("session"));
    let paths = AgentsPaths { agents: real.join("config/lenz/agents.toml"), secrets: real.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(host));
    if !config.is_empty() {
        std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
        std::fs::write(&paths.agents, config.replace("ROOT", real.to_str().unwrap())).unwrap();
    }
    let folders = Folders { claude: Some(real.join("claude")), runtime: real.join("run") };
    for dir in ["claude", "run"] { std::fs::create_dir_all(real.join(dir)).unwrap(); }
    s.set_claude_folders(folders.clone());
    for name in ["shop", "other"] {
        tree(&real.join(name), &["cart.py"]);
        std::fs::write(real.join(name).join("cart.py"), "def total(cart):\n    return sum(cart)\n").unwrap();
    }
    F { d, s, paths, folders }
}

/// A fixture with `shop` open.
pub(super) fn shop(config: &str) -> F {
    let mut f = fixture(config, TestAgentsHost::default());
    let root = f.root("shop");
    f.s.dispatch(Command::OpenRoot(root));
    settle(&mut f.s, scanned);
    f
}

/// Waits for something that other threads do, too.
pub(super) fn until(s: &mut Session, done: impl Fn(&Session) -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !done(s) {
        assert!(std::time::Instant::now() < end, "timed out");
        while let Ok(c) = s.completions().try_recv() { s.dispatch(c); }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Runs what Claude does while the session goes on answering.
pub(super) fn meanwhile<R: Send + 'static>(s: &mut Session, work: impl FnOnce() -> R + Send + 'static) -> R {
    let working = std::thread::spawn(work);
    until(s, |_| working.is_finished());
    working.join().unwrap()
}

/// What a command typed into a new terminal writes to a file.
fn typed(f: &mut F, command: &str) -> String {
    let out = f.root("typed");
    f.s.dispatch(Command::Terminal(T::New));
    until(&mut f.s, |s| s.state().terminal().active().is_some_and(|t| t.running() && t.frame().is_some()));
    f.s.dispatch(Command::Terminal(T::Text(format!("{{ {command}; }} > '{0}.new'; mv '{0}.new' '{0}'\n", out.display()))));
    until(&mut f.s, |_| out.exists());
    std::fs::read_to_string(&out).unwrap()
}

fn offered(s: &Session) -> Vec<CommandId> {
    s.command_menu().iter().filter(|a| a.disabled.is_none()).map(|a| a.id).filter(|id| matches!(id, CommandId::StartClaudeCode | CommandId::ConnectClaudeCode)).collect()
}

#[test]
fn with_ai_off_there_is_no_listener_file_variable_command_or_status() {
    let mut f = fixture("", TestAgentsHost::default());
    f.s.dispatch(Command::SetAiFeatures(false));
    let root = f.root("shop");
    f.s.dispatch(Command::OpenRoot(root));
    settle(&mut f.s, scanned);
    assert_eq!(typed(&mut f, "printf '%s' \"$LENZ_TOKEN\""), "");
    assert_eq!(f.left(), (vec![], vec![]));
    assert_eq!(f.s.claude_status(), None);
    assert!(!f.s.command_menu().iter().any(|a| matches!(a.id, CommandId::StartClaudeCode | CommandId::ConnectClaudeCode)));
    f.s.dispatch(Command::StartClaudeCode);
    assert!(f.s.consent_text().is_none() && f.s.state().terminal().tabs().len() == 1);

    f.s.dispatch(Command::SetAiFeatures(true));
    until(&mut f.s, |_| f.folders.claude.as_ref().unwrap().join("ide").exists());
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::NotConnected));
    assert_eq!(offered(&f.s), [CommandId::StartClaudeCode]);
}

#[test]
fn local_agents_only_offers_no_connection_and_says_why() {
    let mut f = shop("[projects.\"ROOT/shop\"]\nlocal_only = true\n");
    assert_eq!(typed(&mut f, "printf '%s' \"$LENZ_TOKEN\""), "");
    assert_eq!((f.left(), f.s.claude_status()), ((vec![], vec![]), None));
    for id in [CommandId::StartClaudeCode, CommandId::ConnectClaudeCode] { assert_eq!(f.s.disabled(id), Some(lenz_agent::policy::LOCAL_ONLY)); }

    // The dialog's button takes effect at once, both ways.
    f.s.dispatch(Command::OpenAgents);
    f.s.dispatch(Command::Agents(setup::Command::LocalOnly));
    let ide = f.folders.claude.clone().unwrap().join("ide");
    until(&mut f.s, |_| ide.read_dir().is_ok_and(|d| d.count() == 1));
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::NotConnected));
    f.s.dispatch(Command::Agents(setup::Command::LocalOnly));
    assert_eq!((f.left(), f.s.claude_status()), ((vec![], vec![]), None));
}

#[test]
fn a_typed_claude_does_not_open_a_dialog() {
    let mut f = shop("");
    assert_eq!(f.s.disabled(CommandId::ConnectClaudeCode), Some("Claude Code is not connected: start it first"));
    let _claude = f.claude(7);
    let asks = |s: &Session| (s.claude_status(), s.consent_text()) == (Some(ClaudeStatus::Asks), None);
    assert!(asks(&f.s));
    assert_eq!(f.s.status_message(), "Claude Code wants to connect: choose it in the status bar");
    assert_eq!(f.s.claude_click(), Some(CommandId::ConnectClaudeCode));
    assert_eq!(offered(&f.s), [CommandId::StartClaudeCode, CommandId::ConnectClaudeCode]);

    // What the user goes on typing is for the program, whatever it would answer in a dialog.
    f.s.dispatch(Command::Terminal(T::New));
    until(&mut f.s, |s| s.state().terminal().active().is_some_and(|t| t.running() && t.frame().is_some()));
    f.s.dispatch(Command::Terminal(T::Text("s".into())));
    f.s.dispatch(Command::Terminal(T::Key(crate::keymap::KeyPress::new("enter", false, false, false).unwrap())));
    assert!(asks(&f.s) && !f.paths.agents.exists());

    // Cancel is an answer too: no second word about it, and the command asks again.
    let said = |s: &Session| s.state().activity_log().iter().filter(|l| l.contains("Claude Code wants to connect")).count();
    let before = said(&f.s);
    f.answer(ConsentChoice::Cancel);
    let _other = f.claude(8);
    assert!(asks(&f.s) && !f.paths.agents.exists());
    assert_eq!(said(&f.s), before);
}

#[test]
fn nothing_goes_out_before_the_answer() {
    let mut f = shop("");
    let file = f.root("shop").join("cart.py");
    f.s.dispatch(Command::Open(file));
    settle(&mut f.s, |s| s.state().current_source().is_some());
    let mut claude = f.claude(7);
    for round in ["no answer yet", "cancelled"] {
        f.s.dispatch(Command::SelectAll);
        let (claude_again, shown, problems, context, told) = meanwhile(&mut f.s, move || {
            let shown = claude.show(&json!({ "title": "The cart", "steps": [] })).unwrap();
            let problems = claude.problems(None).unwrap();
            let context = claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap();
            let told = claude.told(Duration::from_millis(700));
            (claude, shown, problems, context, told)
        });
        claude = claude_again;
        assert_eq!(shown, (NOT_YET.into(), true), "{round}");
        assert_eq!((problems, context, told), (json!([]), json!({}), None), "{round}");
        f.answer(ConsentChoice::Cancel);
    }
}

#[test]
fn an_answer_is_kept_for_the_project_only() {
    let mut f = shop("");
    let _claude = f.claude(7);
    f.s.dispatch(Command::ConnectClaudeCode);
    let text = f.s.consent_text().unwrap();
    assert!(text.starts_with("Lenz Code sends the lines you select, the places you ask about and the errors it finds to claude, Claude Code, which sends it to Anthropic."), "{text}");
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    assert_eq!((f.s.claude_status(), f.s.claude_click()), (Some(ClaudeStatus::Ready), Some(CommandId::FocusTerminal)));
    let written = std::fs::read_to_string(&f.paths.agents).unwrap();
    assert!(written.contains("/shop\"") && written.contains("send_to = [\"claude-code\"]"), "{written}");

    // Another window on the same project does not ask; one on another project does.
    for (name, status) in [("shop", ClaudeStatus::Ready), ("other", ClaudeStatus::Asks)] {
        let mut other = fixture("", TestAgentsHost::default());
        other.s.set_agents_env(f.paths.clone(), Arc::new(TestAgentsHost::default()));
        let root = f.root(name);
        other.s.dispatch(Command::OpenRoot(root));
        let _claude = other.claude(8);
        assert_eq!(other.s.claude_status(), Some(status), "{name}");
    }
}

#[test]
fn another_project_asks_again() {
    let mut f = shop("");
    let _claude = f.claude(7);
    f.answer(ConsentChoice::Send);
    for (name, status) in [("other", ClaudeStatus::Asks), ("shop", ClaudeStatus::Ready)] {
        let root = f.root(name);
        f.s.dispatch(Command::OpenRoot(root.clone()));
        assert_eq!((f.s.claude_status(), f.s.consent_text()), (Some(status), None), "{name}");
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while f.named().as_ref() != Some(&root) {
            assert!(std::time::Instant::now() < end, "a claude is told which folder is open");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn turning_ai_off_ends_the_connection_and_takes_the_files_away() {
    let mut f = shop("");
    let mut claude = f.claude(7);
    f.answer(ConsentChoice::Send);
    assert!(f.listens());
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!((f.left(), f.s.claude_status()), ((vec![], vec![]), None));
    assert!(claude.read().is_err(), "the connection has ended");

    // On again is a new connection; a late word about the old one changes nothing.
    f.s.dispatch(Command::SetAiFeatures(true));
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    let _claude = f.claude(8);
    assert!(f.listens());
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Ready), "the project agreed before");
    let F { d: _d, s, folders, .. } = f;
    drop(s);
    assert_eq!(folders.runtime.read_dir().unwrap().count(), 0, "they go with the window, too");
}

#[test]
fn forgetting_consent_silences_it() {
    let mut f = shop("");
    let claude = f.claude(7);
    f.answer(ConsentChoice::Send);
    f.s.dispatch(Command::OpenAgents);
    f.s.dispatch(Command::Agents(setup::Command::ForgetConsent));
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Asks));
    assert_eq!(meanwhile(&mut f.s, move || claude.show(&json!({})).unwrap()), (NOT_YET.into(), true));
}

#[test]
fn a_killed_claude_does_not_stay_working() {
    let mut f = shop("");
    let claude = f.claude(7);
    f.answer(ConsentChoice::Send);
    let claude = meanwhile(&mut f.s, move || { claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap(); claude });
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working));
    drop(claude);
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    let claude = f.claude(8);
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Ready));
    let claude = meanwhile(&mut f.s, move || { claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap(); claude });
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working));
    meanwhile(&mut f.s, move || { claude.report("Stop", json!({})).unwrap(); claude });
}

#[test]
fn a_terminal_started_at_once_has_the_variables() {
    let mut f = fixture("", TestAgentsHost::default());
    let root = f.root("shop");
    f.s.dispatch(Command::OpenRoot(root.clone()));
    let said = typed(&mut f, "printf '%s %s' \"$CLAUDE_CODE_SSE_PORT\" \"$LENZ_TOKEN\"");
    let (port, token) = said.split_once(' ').unwrap();
    assert_eq!(stand_in::address(&f.s.claude_env_for_test()), Some((port.parse().unwrap(), token.to_owned())));
    assert_eq!(f.named(), Some(root));
    Claude::open(port.parse().unwrap(), token).unwrap();
}

#[test]
fn start_claude_code_asks_first_then_runs_the_users_program_once() {
    let mut f = fixture("[agents.mine]\nkind = \"claude-code\"\ncommand = \"ROOT/my-claude\"\n", TestAgentsHost::default());
    let (root, program) = (f.root("shop"), f.root("my-claude"));
    f.s.dispatch(Command::OpenRoot(root));
    settle(&mut f.s, scanned);
    let tabs = |s: &Session| s.state().terminal().tabs().len();
    assert_eq!(f.s.claude_click(), Some(CommandId::StartClaudeCode));
    f.s.dispatch(Command::StartClaudeCode);
    assert!(f.s.consent_text().is_some());
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Cancel));
    assert_eq!(tabs(&f.s), 0, "Cancel starts nothing");

    f.s.dispatch(Command::StartClaudeCode);
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    assert_eq!(f.s.status_message(), "Claude Code was not found. Install it, or start it in a terminal of Lenz");
    assert_eq!(tabs(&f.s), 0);

    let host = TestAgentsHost { programs: vec![program.to_str().unwrap().to_owned().leak()], ..Default::default() };
    f.s.set_agents_env(f.paths.clone(), Arc::new(host));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s' \"$LENZ_TOKEN\" > '{0}.new'; mv '{0}.new' '{0}'\nexec sleep 1000\n", f.root("token").display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.s.dispatch(Command::StartClaudeCode);
    assert_eq!((f.s.consent_text(), tabs(&f.s)), (None, 1), "the project agreed already");
    assert_eq!(f.s.state().terminal().active().unwrap().label(), "Claude Code");
    let token = f.root("token");
    until(&mut f.s, |_| token.exists());
    assert_eq!(std::fs::read_to_string(&token).unwrap(), stand_in::address(&f.s.claude_env_for_test()).unwrap().1);

    // Once it runs the command goes to it, from another terminal too, and so does a click on its item.
    let _claude = f.claude(7);
    f.s.dispatch(Command::Terminal(T::New));
    f.s.dispatch(Command::Terminal(T::Hide));
    assert_eq!(f.s.claude_click(), Some(CommandId::StartClaudeCode));
    f.s.dispatch(Command::StartClaudeCode);
    assert_eq!((tabs(&f.s), f.s.state().terminal().active().unwrap().label()), (2, "Claude Code"));
    assert!(f.s.state().terminal().focused());
}
