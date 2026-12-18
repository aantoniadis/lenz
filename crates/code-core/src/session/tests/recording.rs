//! Recording through the session with a scripted Agent and a shell recipe: the plan's confirmation, the run in a
//! terminal tab, recorded values in the Lineage, the hit scrubber, Cancel at each phase, the throwaway worktree
//! (removed on success, failure and Cancel) and the files a run adds (kept or removed). Every test uses temporary
//! folders, an in-memory keyring and a local Agent.
use super::*;
use crate::agent::lineage::{LineageView, Status};
use crate::agent::recording::{Driver, Observed, Recipe};
use crate::session::recording_demo::{answer as recording, DRIVER, RECIPE};
use crate::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use crate::session::{AgentsPaths, LineageCommand, RecordingChoice, RecordingCommand, ScriptedAgent, TestAgentsHost};
use lenz_agent::result::lineage::Direction;

struct Fixture {
    s: Session,
    root: PathBuf,
    agent: Arc<ScriptedAgent>,
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The Lineage demo, asked and shown, in a trusted Git project; the Agent then answers `driver` with `recipe`.
fn fixture(d: &Path, recipe: Recipe, driver: String) -> Fixture {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "add", "."]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "demo"]);
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    let agent = Arc::new(ScriptedAgent { answers: vec![answer(), driver], ..Default::default() });
    s.set_lineage_env(agent.clone(), None);
    s.set_recording_env(agent.clone(), vec![recipe]);
    open(&mut s, Command::Open(root.join("cart.rb")), "cart.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    settle(&mut s, |s| view(s).status == Status::Done);
    Fixture { s, root, agent }
}

/// The Agent answers the next Recording with `driver`.
fn answer_next(s: &mut Session, recipe: Recipe, driver: String) {
    s.set_recording_env(Arc::new(ScriptedAgent { answers: vec![driver], ..Default::default() }), vec![recipe]);
}

fn trust(s: &mut Session) {
    s.dispatch(Command::SetProjectToolsTrusted(true));
    settle(s, |s| s.folder_trust() == Some(crate::semantics::provider::Trust::Trusted));
}

fn view(s: &Session) -> &LineageView { s.state().lineage().expect("a Lineage is open") }

fn record(s: &mut Session) { s.dispatch(Command::Recording(RecordingCommand::Start)); }

/// Waits for the plan's confirmation.
fn planned(s: &mut Session) -> String {
    settle(s, |s| s.recording_prompt().is_some() || !s.recording());
    let (title, text) = s.recording_prompt().unwrap_or_else(|| panic!("no plan: {:?}", view(s).log));
    assert_eq!(title, crate::session::RECORDING_PLAN_TITLE);
    text
}

/// Waits for the run to end and its cleanup to finish.
fn finished(s: &mut Session) {
    settle_long(s, |s| !s.recording() && !s.recording_cleaning_for_test());
}

fn settle_long(s: &mut Session, done: impl Fn(&Session) -> bool) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while !done(s) {
        assert!(std::time::Instant::now() < until, "timed out: {:?}", s.state().messages);
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
    }
}

/// What the private folder holds: no scratch driver, probes' file or worktree once a run is over.
fn private(s: &Session) -> Vec<String> {
    let Some(dir) = s.recording_dir_for_test() else { return Vec::new() };
    let mut names: Vec<String> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

fn worktrees(root: &Path) -> usize { git(root, &["worktree", "list", "--porcelain"]).lines().filter(|l| l.starts_with("worktree ")).count() }

/// The project's files apart from Git's, relative to it.
fn files(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.file_name().is_some_and(|n| n == ".git") { continue; }
            if path.is_dir() { out.push(format!("{}/", path.strip_prefix(root).unwrap().display())); walk(&path, root, out); }
            else { out.push(path.strip_prefix(root).unwrap().display().to_string()); }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// Stops the running Recording, answering the terminal's Stop question.
fn cancel_run(s: &mut Session) {
    settle_long(s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
    s.dispatch(Command::Recording(RecordingCommand::Cancel));
    if let Some(ticket) = s.state().terminal().prompt().map(|p| p.ticket) {
        s.dispatch(Command::Terminal(crate::terminal::Command::Confirm { ticket, accept: true }));
    }
}

#[test]
fn a_recording_confirms_its_plan_runs_once_and_replaces_the_examples_with_hits() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), RECIPE, recording(DRIVER, &[], &[]));
    let s = &mut f.s;
    for id in [CommandId::RecordValues, CommandId::CancelRecording, CommandId::RecordingPreviousHit, CommandId::RecordingNextHit] { assert!(id.is_ai()); }
    assert_eq!(CommandId::RecordValues.label(), "Record Values…");
    assert_eq!(s.disabled(CommandId::RecordValues), Some(crate::session::RECORDING_NOT_TRUSTED), "Recording runs the project's code");
    trust(s);
    assert_eq!(s.disabled(CommandId::RecordValues), None);
    assert_eq!(s.action(CommandId::RecordValues), crate::actions::CatalogAction::Command(Command::Recording(RecordingCommand::Start)));
    assert_eq!(s.disabled(CommandId::CancelRecording), Some("No Recording is in progress"));

    record(s);
    assert!(s.recording());
    assert_eq!(s.disabled(CommandId::RecordValues), Some("A Recording is in progress"));
    let text = planned(s);
    assert!(text.starts_with("Record the values of count in one real run (Ruby, driver by local)."), "{text}");
    assert!(text.contains("The driver: Adds 5, then 7, to a cart"), "{text}");
    assert!(text.contains("Runs: sh ") && text.contains("recording-1.sh"), "{text}");
    assert!(text.contains("Adds to the project: nothing (the driver is a scratch file Lenz removes afterwards)"), "{text}");
    assert!(text.ends_with(DRIVER), "the whole driver is shown: {text}");
    let asked = f.agent.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "the Lineage, then the driver");
    assert!(asked[1].starts_with("Write a Ruby Recording driver. Lenz runs it as `sh <driver>`"), "{}", asked[1]);
    assert!(asked[1].contains("3. cart.rb:3 `count` (the Lineage's example: 3)"), "{}", asked[1]);
    assert_eq!(s.recording_choices().iter().map(|c| c.0).collect::<Vec<_>>(), ["Run", "Cancel"]);
    let key = |name| lenz_content::field_edit::Key { name, ..Default::default() };
    assert_eq!((s.recording_key(&key("r")), s.recording_key(&key("escape")), s.recording_key(&key("enter"))),
        (Some(RecordingChoice::Run), Some(RecordingChoice::Cancel), None), "Enter does not run code");
    assert!(private(s).is_empty(), "nothing is written before Run: {:?}", private(s));
    assert!(s.state().terminal().tabs.is_empty(), "nothing runs before Run");

    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    assert_eq!(s.recording_prompt(), None);
    finished(s);
    let v = view(s);
    assert_eq!(v.status_text(), "4 steps · Recorded 3 of 4 steps · 1 not reached in this run · 3 differ from the Agent's examples", "{:?}", v.log);
    assert_eq!(v.recorded(3).map(|r| r.observed.clone()), Some(Observed::NotReached));
    assert_eq!(v.recorded(2).map(|r| r.hits.clone()), Some(vec!["5".to_owned(), "7".to_owned()]));
    assert!(s.state().messages.iter().any(|m| m.starts_with("Recording: Recorded 3 of 4 steps")), "{:?}", s.state().messages);
    assert_eq!(s.state().terminal().active().map(|t| t.label().to_owned()).as_deref(), Some("Recording: count"));
    assert!(private(s).is_empty(), "the scratch driver and the probes' file are removed: {:?}", private(s));
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb"], "nothing written into the project");

    // The chips show the recorded hit; the scrubber walks count's two hits.
    let tab = s.state().active().map(|t| t.id).expect("cart.rb");
    let chips = s.state().lineage_chips(tab);
    let count = chips.iter().find(|c| c.line == 3).map(|c| c.display()).unwrap_or_default();
    assert!(count.contains("count = 5"), "{count}");
    assert!(chips.iter().any(|c| c.display().contains("not reached in this run")), "{:?}", chips.iter().map(|c| c.display()).collect::<Vec<_>>());
    s.dispatch(Command::Lineage(LineageCommand::Select(2)));
    assert_eq!(s.disabled(CommandId::RecordingPreviousHit), Some("The selected step has no other recorded hit"));
    assert_eq!(s.disabled(CommandId::RecordingNextHit), None);
    s.dispatch(Command::Recording(RecordingCommand::Hit { forward: true }));
    assert_eq!(view(s).recorded(2).map(|r| r.hit), Some(1));
    assert!(s.state().lineage_chips(tab).iter().any(|c| c.display().contains("count = 7")));
    assert_eq!(s.disabled(CommandId::RecordingNextHit), Some("The selected step has no other recorded hit"));

    // A second Recording compares with the Lineage's own examples, not the first run's values.
    record(s);
    let _ = planned(s);
    let asked = f.agent.asked.lock().unwrap().clone();
    assert!(asked[2].contains("(the Lineage's example: 3)"), "{}", asked[2]);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Cancel));
    assert!(!s.recording());
    assert!(view(s).log.last().is_some_and(|l| l == "Recording cancelled: nothing ran"), "{:?}", view(s).log);
}

#[test]
fn a_recording_without_a_recipe_or_steps_is_refused_and_close_ends_it() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), Recipe { extensions: &["py"], ..RECIPE }, recording(DRIVER, &[], &[]));
    let s = &mut f.s;
    trust(s);
    assert_eq!(s.disabled(CommandId::RecordValues), Some(crate::session::RECORDING_NO_RECIPE));
    s.set_recording_env(f.agent.clone(), vec![RECIPE]);
    record(s);
    let _ = planned(s);
    // Closing the Lineage closes its plan unrun.
    s.dispatch(Command::Lineage(LineageCommand::Close));
    assert!(!s.recording() && s.recording_prompt().is_none());
    assert!(s.state().terminal().tabs.is_empty());
    assert_eq!(s.disabled(CommandId::RecordValues), Some("Ask Where Did This Come From? or Where Does This Go? first"));
}

const EDIT: Recipe = Recipe { edit: true, ..RECIPE };

/// A driver that probes only when the worktree holds the edited cart.rb, then exits with `exit`.
fn edited_driver(exit: u8) -> String {
    format!("grep -q 'edited' cart.rb && printf '%s\\n' '{{\"anchor\": \"cart.rb:3\", \"name\": \"count\", \"value\": 9, \"hit\": 1}}' >> \"$LENZ_PROBE_FILE\"\nexit {exit}\n")
}

#[test]
fn a_driver_that_changes_files_runs_in_a_throwaway_worktree_removed_on_success_failure_and_cancel() {
    let d = tempfile::tempdir().unwrap();
    let edited = format!("# edited\n{CART}");
    let mut f = fixture(d.path(), EDIT, recording(&edited_driver(0), &[], &[("cart.rb", &edited)]));
    let s = &mut f.s;
    trust(s);
    record(s);
    let text = planned(s);
    assert!(text.contains("In: a throwaway copy of the project (a Git worktree), removed afterwards"), "{text}");
    assert!(text.contains("Changes: cart.rb (only in the throwaway copy)"), "{text}");
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    assert_eq!(view(s).recorded(2).and_then(|r| r.value().map(str::to_owned)).as_deref(), Some("9"), "{:?}", view(s).log);
    assert_eq!(std::fs::read_to_string(f.root.join("cart.rb")).unwrap(), CART, "the project's cart.rb is unchanged");
    assert_eq!(worktrees(&f.root), 1, "the worktree is removed");
    assert!(private(s).is_empty(), "{:?}", private(s));

    // A failing driver: the worktree goes all the same.
    answer_next(s, EDIT, recording(&edited_driver(3), &[], &[("cart.rb", &edited)]));
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    assert!(s.state().messages.iter().any(|m| m.contains("Recording: Recorded 1 of 4 steps") && m.contains("status 3")), "{:?}", s.state().messages);
    assert_eq!(worktrees(&f.root), 1);
    assert!(private(s).is_empty(), "{:?}", private(s));

    // Cancel while it runs: nothing is recorded and the worktree goes.
    answer_next(s, EDIT, recording("echo \"$LENZ_PROBE_FILE\"\nexec sleep 1000\n", &[], &[("cart.rb", &edited)]));
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    cancel_run(s);
    finished(s);
    assert!(s.state().messages.iter().any(|m| m == "Recording cancelled: nothing recorded"), "{:?}", s.state().messages);
    assert_eq!(worktrees(&f.root), 1);
    assert!(private(s).is_empty(), "{:?}", private(s));
    assert_eq!(std::fs::read_to_string(f.root.join("cart.rb")).unwrap(), CART);
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb"]);
}

const PROJECT: Recipe = Recipe { driver: Driver::Project { folder: "spec/lenz", suffix: "_spec.sh" }, command: &["sh", "{driver}"], ..RECIPE };

#[test]
fn files_a_run_adds_are_kept_or_removed_one_at_a_time() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), Recipe { create: true, ..PROJECT }, recording(DRIVER, &[("spec/lenz/helper.sh", "# helper\n")], &[]));
    let s = &mut f.s;
    trust(s);
    record(s);
    let text = planned(s);
    assert!(text.contains("Runs: sh spec/lenz/lenz_recording_spec.sh"), "{text}");
    assert!(text.contains("Adds to the project: spec/lenz/lenz_recording_spec.sh, spec/lenz/helper.sh (you keep or remove each afterwards)"), "{text}");
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    assert_eq!(view(s).recorded(2).map(|r| r.hits.len()), Some(2), "{:?}", view(s).log);
    let (title, text) = s.recording_prompt().expect("the first added file");
    assert_eq!(title, crate::session::RECORDING_REVIEW_TITLE);
    assert!(text.starts_with("The Recording added spec/lenz/lenz_recording_spec.sh (1 more after it). It is in the project now."), "{text}");
    assert_eq!(s.recording_choices().iter().map(|c| c.0).collect::<Vec<_>>(), ["Keep", "Remove"]);
    assert_eq!(s.disabled(CommandId::RecordValues), Some("Keep or remove the last Recording's files first"));
    s.dispatch(Command::RecordingChoice(RecordingChoice::Keep));
    assert!(s.recording_prompt().is_some_and(|(_, t)| t.starts_with("The Recording added spec/lenz/helper.sh.")));
    let escape = lenz_content::field_edit::Key { name: "escape", ..Default::default() };
    assert_eq!(s.recording_key(&escape), Some(RecordingChoice::Remove));
    s.dispatch(Command::RecordingChoice(RecordingChoice::Remove));
    assert_eq!(s.recording_prompt(), None);
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb", "spec/", "spec/lenz/", "spec/lenz/lenz_recording_spec.sh"]);
    assert!(s.state().messages.iter().any(|m| m == "Recording: kept spec/lenz/lenz_recording_spec.sh (not committed; see Git's local changes)"), "{:?}", s.state().messages);

    // The kept driver is in the way of the next: the plan is refused.
    record(s);
    settle(s, |s| !s.recording());
    assert!(s.state().messages.iter().any(|m| m.contains("spec/lenz/lenz_recording_spec.sh already exists")), "{:?}", s.state().messages);
    std::fs::remove_file(f.root.join("spec/lenz/lenz_recording_spec.sh")).unwrap();

    // Removing every file leaves the project as it was, folders included.
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Remove));
    s.dispatch(Command::RecordingChoice(RecordingChoice::Remove));
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb", "spec/", "spec/lenz/"], "the folders the first run's kept file needed stay");
    std::fs::remove_dir_all(f.root.join("spec")).unwrap();
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Remove));
    s.dispatch(Command::RecordingChoice(RecordingChoice::Remove));
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb"], "the folders the run made are removed with its files");
}

#[test]
fn files_added_in_a_worktree_reach_the_project_only_when_kept() {
    let d = tempfile::tempdir().unwrap();
    let edited = format!("# edited\n{CART}");
    let mut f = fixture(d.path(), Recipe { edit: true, ..PROJECT }, recording(&edited_driver(0), &[], &[("cart.rb", &edited)]));
    let s = &mut f.s;
    trust(s);
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    assert_eq!(worktrees(&f.root), 1);
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb"], "nothing reached the project yet");
    assert!(s.recording_prompt().is_some_and(|(_, t)| t.contains("It was in the throwaway copy; Keep writes it into the project")));
    s.dispatch(Command::RecordingChoice(RecordingChoice::Keep));
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb", "spec/", "spec/lenz/", "spec/lenz/lenz_recording_spec.sh"]);
    assert_eq!(std::fs::read_to_string(f.root.join("spec/lenz/lenz_recording_spec.sh")).unwrap(), edited_driver(0));
    assert_eq!(std::fs::read_to_string(f.root.join("cart.rb")).unwrap(), CART);
}
