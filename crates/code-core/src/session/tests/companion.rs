//! Claude Code in Lenz's terminal, through the session: when there is a connection, and what each side hears of the other. A
//! stand-in speaks over the real port; every folder is the test's own.
use super::*;
use crate::agent::canvas::{CanvasId, CanvasView, Here, Step};
use crate::session::{CanvasCommand, ClaudeStatus};
use crate::workspace::Explorer;
use crate::terminal::{Command as T, Panel};
use lenz_agent::companion::{Folders, stand_in::{self, Claude}};
use serde_json::{Value, json};

/// Longer than a note waits after a Claude connected, and shorter.
const SOON: Duration = Duration::from_secs(5);
const NOTHING: Duration = Duration::from_millis(700);

pub(super) struct F { pub d: tempfile::TempDir, pub s: Session, pub folders: Folders }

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
        let before: Vec<u64> = self.s.claudes_for_test().iter().map(|c| c.0).collect();
        let claude = Claude::start(&self.s.claude_env_for_test(), pid).unwrap();
        until(&mut self.s, |s| s.claudes_for_test().iter().any(|c| !before.contains(&c.0)));
        claude
    }

    /// Opens a file of `shop`, written with this text.
    pub fn opens(&mut self, name: &str, text: &str) -> PathBuf {
        let path = self.root("shop").join(name);
        std::fs::write(&path, text).unwrap();
        open(&mut self.s, Command::OpenRetained(path.clone()), name);
        path
    }

    pub fn select(&mut self, anchor: usize, head: usize) { self.s.dispatch(Command::Select(Selection { anchor, head })); }
}

/// AI Features on, and the projects `shop` and `other`; none is open.
pub(super) fn fixture() -> F {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().canonicalize().unwrap();
    let mut s = session(&real.join("session"));
    let folders = Folders { claude: Some(real.join("claude")), runtime: real.join("run") };
    for dir in ["claude", "run"] { std::fs::create_dir_all(real.join(dir)).unwrap(); }
    s.set_claude_folders(folders.clone());
    for name in ["shop", "other"] {
        tree(&real.join(name), &["cart.py"]);
        std::fs::write(real.join(name).join("cart.py"), "def total(cart):\n    return sum(cart)\n").unwrap();
    }
    F { d, s, folders }
}

/// A fixture with `shop` open.
pub(super) fn shop() -> F {
    let mut f = fixture();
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

#[test]
fn with_ai_off_there_is_no_listener_file_variable_command_or_status() {
    let mut f = fixture();
    f.s.dispatch(Command::SetAiFeatures(false));
    let root = f.root("shop");
    f.s.dispatch(Command::OpenRoot(root));
    settle(&mut f.s, scanned);
    assert_eq!(typed(&mut f, "printf '%s' \"$LENZ_TOKEN\""), "");
    assert_eq!(f.left(), (vec![], vec![]));
    assert_eq!(f.s.claude_status(), None);
    assert!(!f.s.command_menu().iter().any(|a| a.id == CommandId::StartClaudeCode));
    f.s.dispatch(Command::StartClaudeCode);
    assert_eq!(f.s.state().terminal().tabs().len(), 1);

    f.s.dispatch(Command::SetAiFeatures(true));
    until(&mut f.s, |_| f.folders.claude.as_ref().unwrap().join("ide").exists());
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::NotConnected));
    assert!(f.s.command_menu().iter().any(|a| a.id == CommandId::StartClaudeCode));
}

/// AI Features on is the permission: nobody is asked anything.
#[test]
fn a_claude_that_connects_hears_the_selection_at_once() {
    let mut f = shop();
    f.opens("tune.py", "play()\n");
    f.select(0, 4);
    assert_eq!((f.s.claude_status(), f.s.claude_click()), (Some(ClaudeStatus::NotConnected), Some(CommandId::FocusAgent)));
    let mut claude = f.claude(7);
    assert_eq!((f.s.claude_status(), f.s.claude_click()), (Some(ClaudeStatus::Ready("Claude")), Some(CommandId::FocusAgent)));
    assert_eq!(selected(claude.told(SOON)).1, "play");
    assert!(f.s.state.messages.is_empty(), "{:?}", f.s.state.messages);
}

#[test]
fn a_claude_stays_connected_in_another_project_and_is_told_which() {
    let mut f = shop();
    let _claude = f.claude(7);
    for name in ["other", "shop"] {
        let root = f.root(name);
        f.s.dispatch(Command::OpenRoot(root.clone()));
        assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Ready("Claude")), "{name}");
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while f.named().as_ref() != Some(&root) {
            assert!(std::time::Instant::now() < end, "a claude is told which folder is open");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn turning_ai_off_ends_the_connection_and_takes_the_files_away() {
    let mut f = shop();
    let mut claude = f.claude(7);
    assert!(f.listens());
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!((f.left(), f.s.claude_status()), ((vec![], vec![]), None));
    assert!(claude.read().is_err(), "the connection has ended");

    // On again is a new connection; a late word about the old one changes nothing.
    f.s.dispatch(Command::SetAiFeatures(true));
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    let _claude = f.claude(8);
    assert!(f.listens());
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Ready("Claude")));
    let F { d: _d, s, folders, .. } = f;
    drop(s);
    assert_eq!(folders.runtime.read_dir().unwrap().count(), 0, "they go with the window, too");
}

#[test]
fn a_killed_claude_does_not_stay_working() {
    let mut f = shop();
    let claude = f.claude(7);
    let claude = meanwhile(&mut f.s, move || { claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap(); claude });
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working("Claude")));
    drop(claude);
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    let claude = f.claude(8);
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Ready("Claude")));
    let claude = meanwhile(&mut f.s, move || { claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap(); claude });
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working("Claude")));
    meanwhile(&mut f.s, move || { claude.report("Stop", json!({})).unwrap(); claude });
}

#[test]
fn a_terminal_started_at_once_has_the_variables() {
    let mut f = fixture();
    let root = f.root("shop");
    f.s.dispatch(Command::OpenRoot(root.clone()));
    let said = typed(&mut f, "printf '%s %s' \"$CLAUDE_CODE_SSE_PORT\" \"$LENZ_TOKEN\"");
    let (port, token) = said.split_once(' ').unwrap();
    assert_eq!(stand_in::address(&f.s.claude_env_for_test()), Some((port.parse().unwrap(), token.to_owned())));
    assert_eq!(f.named(), Some(root));
    Claude::open(port.parse().unwrap(), token).unwrap();
}

/// Runs `id` as a menu or a click does.
fn run(s: &mut Session, id: CommandId) {
    let crate::actions::CatalogAction::Command(command) = s.action(id) else { panic!("{id:?}") };
    s.dispatch(command);
}

#[test]
fn start_claude_code_runs_the_users_program_in_a_tab_of_its_own() {
    let mut f = shop();
    let program = f.root("my-claude");
    let agents = |s: &Session| s.state().terminal().view(Panel::Agents).tabs().map(|t| t.label().to_owned()).collect::<Vec<_>>();
    assert_eq!(f.s.disabled(CommandId::StartClaudeCode), Some("Claude Code was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json"));
    f.s.dispatch(Command::StartClaudeCode);
    assert_eq!(f.s.status_message(), "Claude Code was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json");
    assert_eq!(f.s.state().terminal().tabs().len(), 0);

    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s' \"$LENZ_TOKEN\" > '{0}.new'; mv '{0}.new' '{0}'\nexec sleep 1000\n", f.root("token").display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.s.set_claude_program(program);
    f.s.dispatch(Command::StartClaudeCode);
    assert_eq!(agents(&f.s), ["Claude Code"]);
    let token = f.root("token");
    until(&mut f.s, |_| token.exists());
    assert_eq!(std::fs::read_to_string(&token).unwrap(), stand_in::address(&f.s.claude_env_for_test()).unwrap().1);

    // Again starts a second one beside it, and a shell stays out of their panel.
    f.s.dispatch(Command::StartClaudeCode);
    f.s.dispatch(Command::Terminal(T::New));
    assert_eq!(agents(&f.s), ["Claude Code", "Claude Code 2"]);
    until(&mut f.s, |s| s.state().terminal().tabs().iter().all(|t| t.running()));

    // One that has ended makes room for the next, under its name.
    let first = f.s.state().terminal().tabs()[0].id();
    f.s.dispatch(Command::Terminal(T::Activate(first)));
    f.s.dispatch(Command::Terminal(T::Stop));
    let ticket = f.s.state().terminal().prompt().unwrap().ticket;
    f.s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
    until(&mut f.s, |s| s.state().terminal().tabs()[0].exit().is_some());
    f.s.dispatch(Command::Terminal(T::Show(Panel::Shells)));
    f.s.dispatch(Command::StartClaudeCode);
    assert_eq!(agents(&f.s), ["Claude Code", "Claude Code 2"]);
    let terminal = f.s.state().terminal();
    assert!(terminal.focused() && terminal.active().unwrap().id() == first && terminal.active().unwrap().starting());
}

#[test]
fn the_status_item_goes_to_the_agent_used_last_wherever_it_runs() {
    let mut f = shop();
    assert_eq!(f.s.claude_click(), Some(CommandId::FocusAgent));
    run(&mut f.s, CommandId::FocusAgent);
    assert!(f.s.state().terminal().view(Panel::Agents).shown(), "with none it opens the panel, where one is started");

    // A `claude` typed in a shell connects and stays there.
    let pid = typed(&mut f, "sleep 1000 & printf '%s' $!").parse().unwrap();
    let shell = f.s.state().terminal().active().unwrap().id();
    let _claude = Claude::start(&f.s.claude_env_for_test(), pid).unwrap();
    until(&mut f.s, |s| s.claudes_for_test().iter().any(|c| c.1 == Some(shell)));
    f.s.dispatch(Command::Terminal(T::Hide(Panel::Shells)));
    run(&mut f.s, CommandId::FocusAgent);
    let terminal = f.s.state().terminal();
    assert!(terminal.focused() && terminal.active().unwrap().id() == shell && terminal.active().unwrap().panel() == Panel::Shells);
}

#[test]
fn an_agent_started_in_its_panel_connects_and_is_found_there() {
    let mut f = shop();
    let (program, pid) = (f.root("my-claude"), f.root("pid"));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s' $$ > '{0}.new'; mv '{0}.new' '{0}'\nexec sleep 1000\n", pid.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.s.set_claude_program(program);
    f.s.dispatch(Command::StartClaudeCode);
    let agent = f.s.state().terminal().active().unwrap().id();
    until(&mut f.s, |s| pid.exists() && s.state().terminal().tabs()[0].running());
    let _claude = Claude::start(&f.s.claude_env_for_test(), std::fs::read_to_string(&pid).unwrap().parse().unwrap()).unwrap();
    until(&mut f.s, |s| s.claudes_for_test().iter().any(|c| c.1 == Some(agent)));

    // A second one in front and a shell with the keys: the item still goes to the one that is connected.
    f.s.dispatch(Command::StartClaudeCode);
    f.s.dispatch(Command::Terminal(T::New));
    assert_eq!(f.s.claude_click(), Some(CommandId::FocusAgent));
    run(&mut f.s, CommandId::FocusAgent);
    let terminal = f.s.state().terminal();
    assert!(terminal.view(Panel::Agents).focused() && terminal.active().unwrap().id() == agent);
}

/// A program that stands for an agent: it writes its process, Lenz's token and its arguments into `out`, a line each.
fn stands_for_an_agent(f: &F, name: &str) -> (PathBuf, PathBuf) {
    let (program, out) = (f.root(name), f.root(&format!("{name}.out")));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' $$ \"$LENZ_TOKEN\" \"$@\" > '{0}.new'; mv '{0}.new' '{0}'\nexec sleep 1000\n", out.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    (program, out)
}

/// What it wrote; the file goes, for the next one.
fn wrote(s: &mut Session, out: &Path) -> Vec<String> {
    until(s, |s| out.exists() && s.state().terminal().active().unwrap().running());
    let said = std::fs::read_to_string(out).unwrap();
    std::fs::remove_file(out).unwrap();
    said.lines().map(str::to_owned).collect()
}

#[test]
fn start_pi_runs_it_with_lenzs_extension() {
    let mut f = shop();
    assert_eq!(f.s.disabled(CommandId::StartPi), Some("pi was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json"));
    assert_eq!(f.s.disabled(CommandId::StartAgent), Some("Neither Claude Code nor pi was found. Install one, or quit Lenz and add its folder to \"path\" in settings.json"));
    let (program, out) = stands_for_an_agent(&f, "my-pi");
    f.s.set_pi_program(program);
    assert_eq!((f.s.disabled(CommandId::StartPi), f.s.disabled(CommandId::StartAgent)), (None, None));
    assert_eq!(f.s.agent_menu().iter().map(|e| matches!(e, MenuEntry::Command(id) if f.s.disabled(*id).is_none())).collect::<Vec<_>>(), [false, true]);
    run(&mut f.s, CommandId::StartPi);
    let tab = f.s.state().terminal().active().unwrap();
    assert_eq!((tab.title().as_ref(), tab.panel()), ("pi", Panel::Agents));
    let said = wrote(&mut f.s, &out);
    let private = f.left().1.remove(0);
    assert_eq!(said[1..], [stand_in::address(&f.s.claude_env_for_test()).unwrap().1, "-e".into(), private.join("lenz.js").display().to_string()]);

    // Off and on again there is another file, and the tab is in the Terminal panel: Restart finds it.
    f.s.dispatch(Command::SetAiFeatures(false));
    f.s.dispatch(Command::SetAiFeatures(true));
    f.s.dispatch(Command::Terminal(T::Stop));
    let ticket = f.s.state().terminal().prompt().unwrap().ticket;
    f.s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
    until(&mut f.s, |s| s.disabled(CommandId::RestartTerminal).is_none());
    f.s.dispatch(Command::Terminal(T::Restart));
    let said = wrote(&mut f.s, &out);
    assert_eq!(said[1..], [stand_in::address(&f.s.claude_env_for_test()).unwrap().1, "-e".into(), f.left().1.remove(0).join("lenz.js").display().to_string()]);
    assert!(!private.exists());
}

#[test]
fn pi_names_its_model_on_its_tab() {
    let mut f = shop();
    let (program, out) = stands_for_an_agent(&f, "my-pi");
    f.s.set_pi_program(program);
    run(&mut f.s, CommandId::StartPi);
    let pid = wrote(&mut f.s, &out)[0].parse().unwrap();
    let title = |s: &Session| s.state().terminal().active().unwrap().title().into_owned();
    let mut pi = Claude::start_pi(&f.s.claude_env_for_test(), pid, ("inkling", "127.0.0.1")).unwrap();
    until(&mut f.s, |s| title(s) == "pi · inkling");
    assert_eq!(f.s.status_message(), "pi uses inkling on this machine");
    assert_eq!(f.s.claude_status().unwrap().label(), "pi: ready");
    // Another model, with a name nobody should trust; the tab's own name stays as it is.
    pi.model("big\u{202e}\none/of-a-name-that-goes-on-and-on", "api.example.com").unwrap();
    until(&mut f.s, |s| title(s).starts_with("pi · big\u{fffd} one/of-a"));
    assert!(title(&f.s).chars().count() <= 35 && title(&f.s).ends_with('…'), "{}", title(&f.s));
    assert!(f.s.status_message().starts_with("pi uses big\u{fffd} one/of-a") && f.s.status_message().ends_with("… from somewhere"), "{}", f.s.status_message());
    assert_eq!(f.s.state().terminal().active().unwrap().label(), "pi");
    drop(pi);
    until(&mut f.s, |s| title(s) == "pi");
    // With AI Features off nobody tells Lenz of another model, so it names none.
    let _pi = Claude::start_pi(&f.s.claude_env_for_test(), pid, ("inkling", "127.0.0.1")).unwrap();
    until(&mut f.s, |s| title(s) == "pi · inkling");
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!(title(&f.s), "pi");
}

#[test]
fn each_agent_is_named_and_works_for_itself() {
    let mut f = shop();
    let mut pi = Claude::start_pi(&f.s.claude_env_for_test(), 1, ("inkling", "localhost")).unwrap();
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::Ready("pi")));
    assert_eq!(f.s.walk_ask(), Some((true, "Ask pi About This")));
    let claude = f.claude(2);
    assert_eq!((f.s.claude_status(), f.s.walk_ask()), (Some(ClaudeStatus::Ready("Claude")), Some((true, "Ask Claude About This"))));
    let _claude = meanwhile(&mut f.s, move || { claude.report("UserPromptSubmit", json!({ "prompt": "go" })).unwrap(); claude });
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working("Claude")));
    // What pi says of its own work changes nothing about Claude's, and neither does its end.
    for working in [true, false] { pi.send(&json!({ "jsonrpc": "2.0", "method": "lenz/report", "params": { "working": working } })).unwrap(); }
    pi.model("another", "localhost").unwrap();
    until(&mut f.s, |s| s.status_message() == "pi uses another on this machine");
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working("Claude")));
    drop(pi);
    until(&mut f.s, |s| s.claudes_for_test().len() == 1);
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::Working("Claude")));
}

#[test]
fn what_pi_shows_says_pi() {
    let mut f = paid();
    let mut pi = Claude::start_pi(&f.s.claude_env_for_test(), 1, ("inkling", "localhost")).unwrap();
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::Ready("pi")));
    // Claude came later, and so is the one used last.
    let _claude = f.claude(2);
    let shown = std::thread::spawn(move || pi.call("show", steps("paid", "How a cart is paid", &FLOW)).unwrap());
    until(&mut f.s, |_| shown.is_finished());
    assert_eq!(shown.join().unwrap()["result"]["isError"], false);
    assert_eq!(f.s.status_message(), "pi shows \"How a cart is paid\": 3 steps");
    assert_eq!(f.s.claude_status(), Some(ClaudeStatus::NewWalkthrough("pi")));
}

#[test]
fn turning_ai_off_keeps_running_agents_in_the_terminal_panel() {
    let mut f = shop();
    let program = f.root("my-claude");
    std::fs::write(&program, "#!/bin/sh\nexec sleep 1000\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.s.set_claude_program(program);
    f.s.dispatch(Command::Terminal(T::New));
    f.s.dispatch(Command::StartClaudeCode);
    let agent = f.s.state().terminal().active().unwrap().id();
    until(&mut f.s, |s| s.state().terminal().tabs().iter().all(|t| t.running()));
    f.s.dispatch(Command::SetAiFeatures(false));
    let terminal = f.s.state().terminal();
    assert!(!terminal.view(Panel::Agents).shown() && terminal.view(Panel::Agents).tabs().next().is_none());
    assert_eq!(terminal.view(Panel::Shells).tabs().count(), 2);
    assert!(terminal.focused() && terminal.active().unwrap().id() == agent && terminal.active().unwrap().running(), "the user goes on there");
    assert!(!f.s.command_menu().iter().any(|a| matches!(a.id, CommandId::ShowAgentPanel | CommandId::FocusAgent)));
}

/// What a note of a selection says: its file, the text, the start and the end.
fn selected(note: Option<Value>) -> (String, String, [u64; 4]) {
    let note = note.expect("a note");
    assert_eq!(note["method"], "selection_changed");
    let (of, at) = (&note["params"], &note["params"]["selection"]);
    let [start, end] = [&at["start"], &at["end"]];
    assert_eq!(at["isEmpty"], start == end);
    let name = Path::new(of["filePath"].as_str().unwrap()).file_name().unwrap().to_str().unwrap().to_owned();
    (name, of["text"].as_str().unwrap().into(), [&start["line"], &start["character"], &end["line"], &end["character"]].map(|n| n.as_u64().unwrap()))
}

pub(super) fn mentioned(note: Option<Value>) -> (PathBuf, Option<(u64, u64)>) {
    let note = note.expect("a note");
    assert_eq!(note["method"], "at_mentioned");
    let of = &note["params"];
    (of["filePath"].as_str().unwrap().into(), of["lineStart"].as_u64().zip(of["lineEnd"].as_u64()))
}

/// Types over a range of the file in front.
pub(super) fn type_over(s: &mut Session, range: std::ops::Range<usize>, text: &str) {
    let (tab, expected) = (s.state().active().unwrap().id(), s.state().current_source().unwrap().key());
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range, text: text.into() }], kind: crate::text::EditKind::Replace });
}

#[test]
fn a_selection_goes_out_once() {
    let mut f = shop();
    f.opens("tune.py", "# \u{1d11e} tune\nplay()\n");
    let mut claude = f.claude(7);
    f.select(2, 11);
    assert_eq!(selected(claude.told(SOON)), ("tune.py".into(), "\u{1d11e} tune".into(), [0, 2, 0, 9]), "columns count as Claude Code counts them");
    f.select(2, 11);
    f.s.dispatch(Command::Notice("something else".into()));
    assert_eq!(claude.told(NOTHING), None, "nothing moved");

    // Nothing selected is said once; where the caret goes then stays here, and so does which file is open.
    f.select(14, 14);
    assert_eq!(selected(claude.told(SOON)).1, "");
    f.select(15, 15);
    f.opens("other.py", "pass\n");
    assert_eq!(claude.told(NOTHING), None);

    // Typed text is another selection of another text; one who comes later hears what is selected now.
    f.select(0, 4);
    assert_eq!(selected(claude.told(SOON)), ("other.py".into(), "pass".into(), [0, 0, 0, 4]));
    type_over(&mut f.s, 4..4, " # x");
    f.select(0, 8);
    let mut other = f.claude(8);
    for claude in [&mut claude, &mut other] { assert_eq!(selected(claude.told(SOON)).1, "pass # x"); }
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_whose_name_is_not_text_opens_and_is_told() {
    use std::os::unix::ffi::OsStrExt;
    let mut f = shop();
    let path = f.root("shop").join(std::ffi::OsStr::from_bytes(b"caf\xe9.py"));
    std::fs::write(&path, "pay()\n").unwrap();
    f.s.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut f.s, |s| s.state().current_source().is_some_and(|d| d.source() == path));
    let mut claude = f.claude(7);
    f.select(0, 3);
    assert_eq!(selected(claude.told(SOON)), ("caf\u{fffd}.py".into(), "pay".into(), [0, 0, 0, 3]));
}

#[test]
fn a_file_outside_the_project_stays_here() {
    let mut f = shop();
    let file = f.opens("tune.py", "play()\n");
    let outside = f.root("other/cart.py");
    let mut claude = f.claude(7);
    f.select(0, 4);
    assert_eq!(selected(claude.told(SOON)).1, "play");
    open(&mut f.s, Command::OpenRetained(outside.clone()), "cart.py");
    f.select(0, 9);
    assert_eq!(selected(claude.told(SOON)), ("tune.py".into(), String::new(), [0, 0, 0, 0]), "what was selected before is not meant any more");
    assert_eq!(f.s.disabled(CommandId::AskClaudeAboutThis), Some("Open a file of the project"));
    f.s.dispatch(Command::AskClaude { entry: false });
    let (mut claude, found) = meanwhile(&mut f.s, move || { let found = claude.problems(outside.to_str()).unwrap(); (claude, found) });
    assert_eq!((found, claude.told(NOTHING)), (json!([]), None));
    f.s.dispatch(Command::Open(file));
}

#[test]
fn a_huge_selection_sends_its_lines_only() {
    let mut f = shop();
    let text = "a line\n".repeat(10_000);
    f.opens("long.txt", &text);
    let mut claude = f.claude(7);
    f.select(0, 64 * 1024);
    assert_eq!(selected(claude.told(SOON)).1.len(), 64 * 1024);
    f.select(0, text.len());
    assert_eq!(selected(claude.told(SOON)), ("long.txt".into(), String::new(), [0, 0, 10_000, 0]));
}

#[test]
fn ask_claude_points_at_the_lines() {
    let mut f = fixture();
    let root = f.root("shop");
    std::fs::write(root.join("basket.py"), "x = 1\n").unwrap();
    f.s.dispatch(Command::OpenRoot(root));
    settle(&mut f.s, scanned);
    let file = f.opens("cart.py", "def total(cart):\n    a = 1\n    b = 2\n    return a + b\n\nend = 0\n");
    assert_eq!(f.s.disabled(CommandId::AskClaudeAboutThis), Some("No agent is connected: choose Start Claude Code or Start pi"));
    let mut claude = f.claude(7);
    let text = f.s.state().current_source().unwrap().copy_range(0..60).unwrap();
    // From the second line to the start of the fifth, which the selection does not hold.
    let (from, to) = (text.find("    a").unwrap(), text.find("\n\n").unwrap() + 1);
    f.select(from, to);
    selected(claude.told(SOON));
    f.s.dispatch(Command::AskClaude { entry: false });
    assert_eq!(mentioned(claude.told(SOON)), (file.clone(), Some((1, 3))));

    // Without a selection it is the caret's line; in the explorer the entry, whatever the editor shows.
    f.select(from + 2, from + 2);
    selected(claude.told(SOON));
    f.s.dispatch(Command::AskClaude { entry: false });
    assert_eq!(mentioned(claude.told(SOON)), (file, Some((1, 1))));
    for (entry, path) in [(Some("cart.py"), f.root("shop/cart.py")), (None, f.root("shop"))] {
        f.s.dispatch(Command::SetExplorer(Explorer { visible: true, selected: entry.map(str::to_owned), top: None }));
        assert_eq!(f.s.disabled(CommandId::AskClaudeAboutEntry), None);
        f.s.dispatch(Command::AskClaude { entry: true });
        assert_eq!(mentioned(claude.told(SOON)), (path, None));
    }
    // Every selected entry, one after the other.
    for path in ["cart.py", "basket.py"] { f.s.dispatch(Command::MarkTreeRow { path: path.into(), selected: None }); }
    f.s.dispatch(Command::AskClaude { entry: true });
    for path in ["cart.py", "basket.py"] { assert_eq!(mentioned(claude.told(SOON)), (f.root("shop").join(path), None)); }
}

#[test]
fn ask_claude_on_a_step_points_where_its_code_is_now() {
    let mut f = paid();
    let (mut claude, root) = (f.claude(7), f.root("shop"));
    f.shows(steps("paid", "How a cart is paid", &FLOW));
    opened(&mut f.s, "paid");
    f.s.dispatch(Command::Canvas(CanvasCommand::Step(Step::Next)));

    let result = f.s.state().tabs().iter().find(|t| t.is_canvas()).unwrap().id();
    let place = |s: &Session| { let v = s.state().canvas().unwrap(); v.place(v.at()).map(|(file, first, last)| (root.join(file), Some((u64::from(first) - 1, u64::from(last) - 1)))).unwrap() };
    open(&mut f.s, Command::Open(root.join("cart.py")), "cart.py");
    f.s.dispatch(Command::ActivateTab(result));
    let before = place(&f.s);
    f.s.dispatch(Command::AskClaude { entry: false });
    assert_eq!(mentioned(claude.told(SOON)), before);

    // Two lines typed above it move it, and the question with it.
    open(&mut f.s, Command::Open(before.0.clone()), before.0.file_name().unwrap().to_str().unwrap());
    type_over(&mut f.s, 0..0, "# one\n# two\n");
    f.s.dispatch(Command::ActivateTab(result));
    f.s.dispatch(Command::AskClaude { entry: false });
    let (file, lines) = before;
    assert_eq!(mentioned(claude.told(SOON)), (file.clone(), lines.map(|(first, last)| (first + 2, last + 2))));
    assert_eq!(place(&f.s), (file.clone(), lines.map(|(first, last)| (first + 2, last + 2))));

    // Its code gone, the command says so.
    open(&mut f.s, Command::Open(file.clone()), file.file_name().unwrap().to_str().unwrap());
    let tab = f.s.state().active().unwrap().id();
    f.s.dispatch(Command::Undo { tab });
    f.s.dispatch(Command::CloseTab(tab));
    std::fs::remove_file(&file).unwrap();
    f.s.dispatch(Command::ActivateTab(result));
    settle(&mut f.s, |s| s.disabled(CommandId::AskClaudeAboutThis) == Some("The code of this stop is gone"));
}

#[test]
fn the_question_goes_to_the_claude_of_the_last_terminal() {
    let mut f = shop();
    f.opens("tune.py", "play()\n");
    // Two shells, and in each a program that stands for its Claude.
    let mut claudes = Vec::new();
    for _ in 0..2 {
        let pid = typed(&mut f, "sleep 1000 & printf '%s' $!").parse().unwrap();
        std::fs::remove_file(f.root("typed")).unwrap();
        let tab = f.s.state().terminal().active().unwrap().id();
        let claude = Claude::start(&f.s.claude_env_for_test(), pid).unwrap();
        until(&mut f.s, |s| s.claudes_for_test().iter().any(|c| c.1 == Some(tab)));
        claudes.push((claude, tab));
    }
    for used in [0, 1, 0] {
        f.s.dispatch(Command::Terminal(T::Activate(claudes[used].1)));
        // A third terminal and one outside Lenz change nothing about it.
        f.s.dispatch(Command::Terminal(T::New));
        f.s.dispatch(Command::Terminal(T::Hide(Panel::Shells)));
        f.s.dispatch(Command::AskClaude { entry: false });
        assert!(mentioned(claudes[used].0.told(SOON)).1.is_some());
        assert_eq!(claudes[1 - used].0.told(NOTHING), None);
        let terminal = f.s.state().terminal();
        assert_eq!((terminal.active().unwrap().id(), terminal.focused()), (claudes[used].1, true), "the user goes on writing there");
        f.s.dispatch(Command::Terminal(T::Focus(false)));
    }

    // One that does not run in Lenz gets the question without a change of focus.
    drop(claudes);
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    let mut outside = f.claude(std::process::id());
    f.s.dispatch(Command::AskClaude { entry: false });
    assert!(mentioned(outside.told(SOON)).1.is_some());
    assert!(!f.s.state().terminal().focused());
}

#[test]
fn errors_after_an_edit_are_those_of_the_new_text() {
    let mut f = shop();
    let file = f.opens("cart.py", "def total(cart:\n    return sum(cart)\n");
    settle(&mut f.s, |s| s.state().diagnostics(s.state().active().unwrap().id()).is_some_and(|d| !d.items.is_empty()));
    let mut claude = f.claude(7);
    let lines = |found: &Value| -> Vec<u64> {
        assert_eq!(found[0]["uri"], format!("file://{}", file.display()));
        found[0]["diagnostics"].as_array().unwrap().iter().map(|d| { assert_eq!(d["severity"], "Error"); d["range"]["start"]["line"].as_u64().unwrap() }).collect()
    };
    // It writes the file and asks at once, before anything told Lenz of it.
    let mut after = |f: &mut F, text: Option<String>| {
        let (mut asking, path) = (std::mem::replace(&mut claude, f.claude(8)), file.clone());
        meanwhile(&mut f.s, move || {
            if let Some(text) = text { std::fs::write(&path, text).unwrap(); }
            (asking.problems(path.to_str()).unwrap(), asking.problems(None).unwrap())
        })
    };
    assert_eq!(lines(&after(&mut f, None).0), [0]);
    for above in 3..8 {
        let (found, all) = after(&mut f, Some(format!("{}def total(cart):\n    return sum(cart\n", "\n".repeat(above))));
        assert!(!lines(&found).is_empty() && lines(&found).iter().all(|line| *line >= above as u64), "{found}");
        assert_eq!(all, found, "without a file it asks for all");
    }
    let (found, all) = after(&mut f, Some("x = 1\n".into()));
    assert_eq!((lines(&found), all), (vec![], json!([])));
}

#[test]
fn errors_after_an_edit_wait_for_the_language_server() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = fake_semantic_session(d.path());
    s.set_claude_folders(Folders { claude: None, runtime: d.path().to_owned() });
    write(d.path(), "Cargo.toml", b"[package]\nname = \"shop\"\nversion = \"0.1.0\"\n");
    let file = write(d.path(), "main.rs", b"fn main() { bad_name(); }\n");
    s.dispatch(Command::OpenRoot(d.path().to_owned()));
    settle(&mut s, scanned);
    open(&mut s, Command::OpenRetained(file.clone()), "main.rs");
    settle(&mut s, |s| s.state().diagnostics(s.state().active().unwrap().id()).is_some_and(|d| !d.items.is_empty()));
    let mut claude = Claude::start(&s.claude_env_for_test(), 7).unwrap();
    until(&mut s, |s| s.claude_status() == Some(ClaudeStatus::Ready("Claude")));
    let found = meanwhile(&mut s, move || { std::fs::write(&file, "fn main() {\n    let unused_x = 1;\n    bad_name();\n}\n").unwrap(); claude.problems(file.to_str()).unwrap() });
    let found: Vec<(&str, u64)> = found[0]["diagnostics"].as_array().unwrap().iter().map(|d| (d["severity"].as_str().unwrap(), d["range"]["start"]["line"].as_u64().unwrap())).collect();
    assert_eq!(found, [("Warning", 1), ("Error", 2)]);
}

#[test]
fn unsaved_files_are_named_with_a_prompt() {
    let mut f = shop();
    let claude = f.claude(7);
    let asked = |f: &mut F, claude: Claude| meanwhile(&mut f.s, move || { let answer = claude.report("UserPromptSubmit", json!({ "prompt": "why?" })).unwrap(); (claude, answer) });
    f.opens("a.py", "x = 1\n");
    let (claude, saved) = asked(&mut f, claude);
    assert_eq!(saved, json!({}));
    type_over(&mut f.s, 0..0, "y = 2\n");
    f.opens("b.py", "x = 1\n");
    type_over(&mut f.s, 0..0, "y = 2\n");
    let outside = f.root("other/cart.py");
    open(&mut f.s, Command::OpenRetained(outside), "cart.py");
    type_over(&mut f.s, 0..0, "y = 2\n");
    let (_, two) = asked(&mut f, claude);
    let said = |answer: &Value| answer["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_owned();
    assert_eq!(said(&two), "These files have unsaved edits in Lenz, so the saved text you read differs from what the user sees: a.py, b.py.");
    let many = crate::session::companion_work::said_unsaved((0..23).map(|n| format!("n{n}.txt")).collect());
    assert!(many.ends_with("n18.txt, n19.txt and 3 more."), "{many}");
}

#[test]
fn nobody_connected_means_no_work() {
    let mut f = shop();
    let file = f.opens("tune.py", "play()\n");
    f.select(0, 4);
    assert!(!f.s.companion_watch());
    f.s.dispatch(Command::AskClaude { entry: false });
    assert_eq!(f.s.status_message(), "No agent is connected: choose Start Claude Code or Start pi");
    assert!(f.s.claudes_for_test().is_empty() && !f.s.claude_told_for_test(), "nothing is kept for one who may come");

    // The one who comes hears only what is selected then.
    f.select(0, 6);
    let mut claude = f.claude(7);
    assert_eq!(selected(claude.told(SOON)).1, "play()");
    assert_eq!(claude.told(NOTHING), None);
    drop(claude);
    until(&mut f.s, |s| s.claude_status() == Some(ClaudeStatus::NotConnected));
    f.s.dispatch(Command::Open(file));
}

impl F {
    /// Shows a drawing as Claude's tool does: what Lenz tells it, and whether that is a refusal.
    pub fn shows(&mut self, drawing: Value) -> (String, bool) {
        let (port, token) = stand_in::address(&self.s.claude_env_for_test()).unwrap();
        meanwhile(&mut self.s, move || stand_in::show(port, &token, &drawing)).unwrap()
    }
}

/// `shop` with a call from one file into another and back.
pub(super) fn paid() -> F {
    let f = shop();
    std::fs::write(f.root("shop").join("checkout.py"), CHECKOUT).unwrap();
    std::fs::write(f.root("shop").join("pricing.py"), "RATE = 2\n\ndef price(items):\n    return len(items) * RATE\n").unwrap();
    f
}

const CHECKOUT: &str = "def checkout(cart):\n    items = cart.items\n    total = price(items)\n    return pay(total)\n\ndef pay(total):\n    return total > 0\n";

/// Steps as `(id, file, line)`, each leading to the next.
pub(super) fn steps(id: &str, title: &str, of: &[(&str, &str, u32)]) -> Value {
    let nodes: Vec<Value> = of.iter().map(|(id, file, line)| json!({ "id": id, "title": format!("Step {id}"), "at": { "file": file, "lines": [line, line] } })).collect();
    let edges: Vec<Value> = of.windows(2).map(|w| json!({ "from": w[0].0, "to": w[1].0 })).collect();
    json!({ "id": id, "canvas": { "shape": "steps", "title": title, "nodes": nodes, "edges": edges } })
}

const FLOW: [(&str, &str, u32); 3] = [("call", "checkout.py", 3), ("price", "pricing.py", 4), ("pay", "checkout.py", 4)];

fn canvas_id(name: &str) -> CanvasId { CanvasId(name.into()) }

/// The canvas of that name as its tab shows it.
fn opened<'a>(s: &'a mut Session, name: &str) -> &'a CanvasView {
    s.dispatch(Command::ShowCanvas(canvas_id(name)));
    let tab = s.state().tabs().iter().find(|t| t.canvas_id() == Some(&canvas_id(name))).unwrap_or_else(|| panic!("no canvas {name}")).id();
    s.state().canvas_of(tab).unwrap()
}

fn results(s: &Session) -> Vec<String> { s.state().tabs().iter().filter(|t| t.is_canvas()).map(Tab::title).collect() }

#[test]
fn claudes_drawing_shows_as_a_canvas() {
    let mut f = paid();
    assert!(f.s.disabled(CommandId::GoToCanvas).is_some());
    let (said, refused) = f.shows(steps("paid", "How a cart is paid", &FLOW));
    assert!(!refused && said.starts_with("Shown in Lenz: 3 steps in 2 files. Lenz finds ") && said.ends_with(" Show again under the same id to change it."), "{said}");
    assert_eq!((results(&f.s), f.s.state.messages.last().map(|m| &**m)), (vec![], Some("Claude shows \"How a cart is paid\": 3 steps")), "nothing opens by itself");

    // Go to Canvas opens it, and its commands work.
    f.s.dispatch(Command::GoToCanvas { next: false });
    assert_eq!(results(&f.s), ["How a cart is paid"]);
    f.s.dispatch(Command::Canvas(CanvasCommand::Step(Step::Next)));
    let view = f.s.state().canvas().unwrap();
    assert_eq!((view.counted(), view.place(1)), ("Stop 2 of 3".into(), Some(("pricing.py", 4, 4))));

    // Its tab closed, it is still there; places without a way between them are notes.
    let tab = f.s.state().tabs().iter().find(|t| t.is_canvas()).unwrap().id();
    f.s.dispatch(Command::CloseTab(tab));
    f.s.dispatch(Command::GoToCanvas { next: false });
    assert_eq!((results(&f.s), f.s.state().canvas().unwrap().at()), (vec!["How a cart is paid".to_owned()], 1));
    let mut notes = steps("notes", "Places to look at", &FLOW);
    notes["canvas"]["edges"] = json!([]);
    assert_eq!(f.shows(notes), ("Shown in Lenz: 3 notes in 2 files. Show again under the same id to change it.".into(), false));
    assert_eq!(f.s.state.messages.last().map(|m| &**m), Some("Claude shows \"Places to look at\": 3 notes"));

    // It is about this project.
    let other = f.root("other");
    f.s.dispatch(Command::OpenRoot(other));
    assert_eq!((results(&f.s), f.s.disabled(CommandId::GoToCanvas).is_some()), (vec![], true));
}

#[test]
fn the_answer_names_the_ways_to_look_at_again() {
    let mut f = paid();
    let (said, _) = f.shows(steps("paid", "How a cart is paid", &FLOW));
    assert!(said.contains("Lenz finds the call in the code for 0 of 2 ways; 1 more runs on in one function or goes back to the one that called, as it should. It cannot tell where the other one leads, so it is drawn hollow. Show again"), "a call the steps do not name, and the way back: {said}");
    let wrong = || steps("wrong", "Not how it is paid", &[("items", "checkout.py", 2), ("done", "checkout.py", 7), ("price", "pricing.py", 4)]);
    let named = "Shown in Lenz: 3 steps in 2 files. Lenz finds the call in the code for 0 of 2 ways. It finds no call for these. Look at each line once more, then correct it or leave it: \
Lenz cannot see a call through a variable, an event or a framework.\n\
- edges[0], Step items to Step done: no call of pay on line 2 of checkout.py\n\
- edges[1], Step done to Step price: no call of price on line 7 of checkout.py\n\
Show again under the same id to change it.";
    assert_eq!(f.shows(wrong()), (named.into(), false));
    // The agent knows the lines as they are saved.
    let file = f.root("shop").join("checkout.py");
    open(&mut f.s, Command::OpenRetained(file), "checkout.py");
    type_over(&mut f.s, 0..0, "# one\n# two\n");
    assert_eq!(f.shows(wrong()).0, named);
}

#[test]
fn the_same_id_draws_it_again_in_place() {
    let mut f = paid();
    f.shows(steps("paid", "How a cart is paid", &FLOW));
    f.shows(steps("rate", "The rate", &[("rate", "pricing.py", 1)]));
    opened(&mut f.s, "paid");
    for _ in 0..2 { f.s.dispatch(Command::Canvas(CanvasCommand::Step(Step::Next))); }
    f.s.dispatch(Command::Canvas(CanvasCommand::Toggle));
    let file = f.root("shop").join("cart.py");
    open(&mut f.s, Command::Open(file), "cart.py");
    let (tab, opens) = (f.s.state().active().unwrap().id(), opened_stops(&f.s, "paid"));

    let mut more = FLOW.to_vec();
    more.insert(0, ("start", "checkout.py", 1));
    let said = f.shows(steps("paid", "What paying a cart does", &more));
    assert!(said.0.starts_with("Shown in Lenz: 4 steps in 2 files."), "{said:?}");
    assert_eq!((results(&f.s), f.s.state().active().unwrap().id()), (vec!["What paying a cart does".to_owned()], tab), "its tab, behind the file the user reads");
    assert_eq!(opened_stops(&f.s, "paid"), opens, "the user is on the same step, and it is as open as it was");
    assert_eq!(opened(&mut f.s, "rate").rows(), 1);
}

/// The step the user is on in a canvas with a tab, and the open ones.
fn opened_stops(s: &Session, name: &str) -> (String, Vec<String>) {
    let tab = s.state().tabs().iter().find(|t| t.canvas_id() == Some(&canvas_id(name))).unwrap().id();
    let view = s.state().canvas_of(tab).unwrap();
    (view.title(view.at()), (0..view.rows()).filter(|row| view.is_open(*row)).map(|row| view.title(row)).collect())
}

#[test]
fn steps_are_read_in_the_saved_text_and_marked_in_the_edited_one() {
    let mut f = paid();
    let file = f.root("shop").join("checkout.py");
    open(&mut f.s, Command::OpenRetained(file), "checkout.py");
    // Two lines more above, and another line 3; Claude reads the file as it is saved.
    type_over(&mut f.s, CHECKOUT.find("price").unwrap()..CHECKOUT.find("price").unwrap() + 5, "priced");
    type_over(&mut f.s, 0..0, "# one\n# two\n");
    let said = f.shows(steps("paid", "How a cart is paid", &FLOW));
    assert!(said.0.starts_with("Shown in Lenz: 3 steps in 2 files."), "{said:?}");
    let places = |view: &CanvasView| (0..view.rows()).map(|row| view.stop(row).unwrap().here).collect::<Vec<_>>();
    assert_eq!(places(opened(&mut f.s, "paid")), [Here::Changed, Here::Same, Here::Moved(6, 6)]);
    // A line only the editor has is not there for Claude.
    let (said, refused) = f.shows(steps("more", "More", &[("end", "checkout.py", 9)]));
    assert!(refused && said.contains("checkout.py has 7 lines"), "{said}");

    // Undone, its step is found again.
    let tab = f.s.state().tabs().iter().find(|t| t.is_file()).unwrap().id();
    f.s.dispatch(Command::ActivateTab(tab));
    for _ in 0..2 { f.s.dispatch(Command::Undo { tab }); }
    assert_eq!(places(opened(&mut f.s, "paid")), [Here::Same; 3]);

    // What another program just saved counts, before the editor has it.
    std::fs::write(f.root("shop").join("checkout.py"), format!("{CHECKOUT}\ndef refund(total):\n    return -total\n")).unwrap();
    assert!(!f.shows(steps("refund", "Refund", &[("refund", "checkout.py", 10)])).1);
}

#[test]
fn a_wrong_place_tells_claude_what_to_fix() {
    let mut f = paid();
    let (said, refused) = f.shows(steps("paid", "How a cart is paid", &[("call", "checkout.py", 30), ("price", "prices.py", 4)]));
    assert!(refused && said.contains("checkout.py has 7 lines") && said.contains("prices.py"), "{said}");
    let (said, refused) = f.shows(json!({ "title": "How a cart is paid" }));
    assert!(refused && !said.is_empty(), "{said}");
    assert!(f.s.disabled(CommandId::GoToCanvas).is_some() && f.s.state.messages.is_empty(), "nothing is shown");

    // Without a folder there is nothing to point at.
    let mut none = fixture();
    none.s.dispatch(Command::Terminal(T::New));
    let _claude = none.claude(7);
    assert_eq!(none.shows(steps("a", "A", &FLOW)), ("No project folder is open in Lenz, so there is nothing to show. Go on in the terminal.".into(), true));
}

#[test]
fn a_drawing_of_a_project_since_closed_is_not_shown() {
    let mut f = paid();
    let (port, token) = stand_in::address(&f.s.claude_env_for_test()).unwrap();
    let asks = std::thread::spawn(move || stand_in::show(port, &token, &steps("paid", "How a cart is paid", &FLOW)).unwrap());
    let end = std::time::Instant::now() + SOON;
    let drawn = loop {
        assert!(std::time::Instant::now() < end, "no drawing");
        match f.s.completions().try_recv() { Ok(c @ crate::session::Completion::Shown { .. }) => break c, Ok(c) => { f.s.dispatch(c); } Err(_) => std::thread::sleep(Duration::from_millis(2)) }
    };
    let other = f.root("other");
    f.s.dispatch(Command::OpenRoot(other));
    f.s.dispatch(drawn);
    assert_eq!(asks.join().unwrap(), ("The user opened another project in Lenz, so this is not shown. Go on in the terminal.".into(), true));
    assert!(f.s.disabled(CommandId::GoToCanvas).is_some());
}

#[test]
fn a_seventeenth_takes_the_place_of_the_oldest() {
    let mut f = paid();
    let one = [("rate", "pricing.py", 1)];
    for n in 0..16 { f.shows(steps(&format!("c{n}"), &format!("Canvas {n}"), &one)); }
    // Looked at, the first one is used later than the second; the third is drawn again.
    opened(&mut f.s, "c0");
    f.shows(steps("c2", "Canvas 2, again", &one));
    for n in 16..18 { assert!(!f.shows(steps(&format!("c{n}"), &format!("Canvas {n}"), &one)).1); }
    let there = |f: &mut F, n: usize| { f.s.dispatch(Command::ShowCanvas(canvas_id(&format!("c{n}")))); f.s.state().canvas().is_some_and(|v| v.canvas().title.starts_with(&format!("Canvas {n}"))) };
    assert_eq!((0..18).filter(|n| !there(&mut f, *n)).collect::<Vec<_>>(), [1, 3]);

    // One that is on the screen stays, however old.
    opened(&mut f.s, "c0");
    for n in 18..40 { f.shows(steps(&format!("c{n}"), "Another", &one)); }
    assert_eq!(f.s.state().active().unwrap().title(), "Canvas 0");
}
