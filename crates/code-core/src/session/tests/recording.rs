//! Recording through the session with a scripted Agent and a shell recipe: the plan's confirmation, the run in a
//! terminal tab, recorded values in the Lineage, the hit scrubber, Cancel at each phase, the throwaway worktree
//! (removed on success, failure and Cancel) and the files a run adds (kept or removed). Every test uses temporary
//! folders, an in-memory keyring and a local Agent.
use super::*;
use crate::agent::lineage::{LineageView, Status};
use crate::agent::recording::{Driver, Observed, Recipe};
use crate::session::recording_demo::{answer as recording, DRIVER, RECIPE};
use crate::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use crate::session::{AgentsPaths, CanvasCommand, LineageCommand, RecordingChoice, RecordingCommand, ScriptedAgent, TestAgentsHost};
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
fn fixture(d: &Path, recipe: Recipe, driver: String) -> Fixture { fixture_with(d, recipe, driver, &[]) }

/// A Lineage to record: the project's files, the Agent's answer and where it is asked.
struct Demo<'a> {
    files: &'a [(&'a str, &'a str)],
    lineage: String,
    file: &'a str,
    at: LineColumn,
}

/// The Lineage demo's Ruby files.
fn ruby_demo() -> Demo<'static> {
    Demo { files: &[("cart.rb", CART), ("orders.rb", ORDERS)], lineage: answer(), file: "cart.rb", at: LineColumn { line: 4, column: Some(14) } }
}

/// [`fixture`] with `extra` files in the project (path, content, executable), committed with the demo's.
fn fixture_with(d: &Path, recipe: Recipe, driver: String, extra: &[(&str, &str, bool)]) -> Fixture { fixture_of(d, ruby_demo(), recipe, driver, extra) }

/// [`fixture_with`] for `demo`.
fn fixture_of(d: &Path, demo: Demo, recipe: Recipe, driver: String, extra: &[(&str, &str, bool)]) -> Fixture {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(&root).unwrap();
    for (path, content) in demo.files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    for (path, content, executable) in extra {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, content).unwrap();
        #[cfg(unix)]
        if *executable { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        #[cfg(not(unix))]
        let _ = executable;
    }
    git(&root, &["init", "-q"]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "add", "."]);
    git(&root, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "demo"]);
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    let agent = Arc::new(ScriptedAgent { answers: vec![demo.lineage, driver], ..Default::default() });
    s.set_lineage_env(agent.clone(), None);
    s.set_recording_env(agent.clone(), vec![recipe]);
    open(&mut s, Command::Open(root.join(demo.file)), demo.file);
    s.dispatch(Command::GoToLine(demo.at));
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
    // A JVM Recording builds the project first: Gradle without its daemon can take a while on a busy machine.
    let until = std::time::Instant::now() + Duration::from_secs(180);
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
    let tab = s.state().tabs.iter().find(|t| t.source.ends_with("cart.rb")).map(|t| t.id).expect("cart.rb");
    let chips = s.state().lineage_chips(tab);
    let count = chips.iter().find(|c| c.line == 3).map(|c| c.display().1).unwrap_or_default();
    assert!(count.contains("count = 5"), "{count}");
    assert!(chips.iter().any(|c| c.display().1.contains("not reached in this run")), "{:?}", chips.iter().map(|c| c.display()).collect::<Vec<_>>());
    s.dispatch(Command::Canvas(CanvasCommand::Select(2)));
    assert_eq!(s.disabled(CommandId::RecordingPreviousHit), Some("The selected step has no other recorded hit"));
    assert_eq!(s.disabled(CommandId::RecordingNextHit), None);
    s.dispatch(Command::Recording(RecordingCommand::Hit { forward: true }));
    assert_eq!(view(s).recorded(2).map(|r| r.hit), Some(1));
    assert!(s.state().lineage_chips(tab).iter().any(|c| c.display().1.contains("count = 7")));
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
fn a_recording_stays_with_its_lineage_while_another_is_asked_shown_and_closed() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), RECIPE, recording(DRIVER, &[], &[]));
    let s = &mut f.s;
    trust(s);
    let first = view(s).request;
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    record(s);
    back(s, "cart.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    let other = |s: &mut Session| s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: Some(lenz_agent::ask::Filter::WhyNil) }));
    other(s);
    assert_eq!((view(s).request == first, s.recording_of()), (false, Some(first)));
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    let text = planned(s);
    assert!(text.ends_with(DRIVER), "{text}");
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    settle(s, |s| view(s).status == Status::Done);
    assert!(s.recording() || s.state().trace(first).is_some_and(|v| v.recorded(2).is_some()));
    s.dispatch(Command::Lineage(LineageCommand::Close));
    finished(s);
    let v = view(s);
    assert_eq!((v.request, v.recorded(2).map(|r| r.hits.clone())), (first, Some(vec!["5".to_owned(), "7".to_owned()])));
    // The values of one Lineage are not those of the next.
    back(s, "cart.rb");
    other(s);
    settle(s, |s| view(s).status == Status::Done);
    assert!(view(s).request != first && view(s).recorded(2).is_none());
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
    assert!(text.contains("In: a throwaway copy of the project (a Git worktree with your uncommitted changes), removed afterwards"), "{text}");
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
fn ai_features_stay_on_while_added_files_wait_and_turning_them_off_stops_a_run() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), Recipe { create: true, ..PROJECT }, recording(DRIVER, &[], &[]));
    let s = &mut f.s;
    trust(s);
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    assert!(s.recording_prompt().is_some_and(|(title, _)| title == crate::session::RECORDING_REVIEW_TITLE));
    // The added file is the user's to keep or remove: the setting does not decide for them.
    assert_eq!(s.disabled(CommandId::AiFeatures), Some("Keep or remove the last Recording's files first"));
    s.dispatch(Command::SetAiFeatures(false));
    assert!(s.state().ai_on() && s.recording_prompt().is_some() && s.state().lineage().is_some());
    assert!(f.root.join("spec/lenz/lenz_recording_spec.sh").exists());
    s.dispatch(Command::RecordingChoice(RecordingChoice::Remove));
    assert_eq!((s.recording_prompt(), s.disabled(CommandId::AiFeatures)), (None, None));

    // Off while the plan waits: the confirmation goes with the Lineage and nothing runs.
    record(s);
    let _ = planned(s);
    s.dispatch(Command::SetAiFeatures(false));
    assert!(!s.state().ai_on() && s.recording_prompt().is_none() && !s.recording() && s.state().lineage().is_none());
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    finished(s);
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb"], "nothing ran and nothing was added");
    assert_eq!(worktrees(&f.root), 1);

    // Off while the driver runs in the project: the run is stopped as Cancel stops it (the terminal asks first), the
    // file it added is removed and no Keep or Remove question is left behind.
    s.dispatch(Command::SetAiFeatures(true));
    back(s, "cart.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    answer_next(s, Recipe { create: true, ..PROJECT }, recording("echo \"$LENZ_PROBE_FILE\"\nexec sleep 1000\n", &[], &[]));
    s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    settle(s, |s| s.state().lineage().is_some_and(|v| v.graph.is_some()));
    record(s);
    let _ = planned(s);
    s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
    settle_long(s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
    assert!(f.root.join("spec/lenz/lenz_recording_spec.sh").exists(), "the driver is in the project while it runs");
    s.dispatch(Command::SetAiFeatures(false));
    assert!(!s.state().ai_on() && s.state().lineage().is_none());
    if let Some(ticket) = s.state().terminal().prompt().map(|p| p.ticket) {
        s.dispatch(Command::Terminal(crate::terminal::Command::Confirm { ticket, accept: true }));
    }
    finished(s);
    assert_eq!(s.recording_prompt(), None, "a stopped run leaves no file to keep or remove");
    assert_eq!(files(&f.root), ["cart.rb", "orders.rb"]);
    assert_eq!(s.disabled(CommandId::AiFeatures), None);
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

/// Ruby's own recipe, run for real: the scratch driver loads Lenz's TracePoint helper, which records every step,
/// the `def` line's parameter included, and the project's files are untouched. Skipped where `ruby` (or for the
/// Bundler case `bundle`) is not installed.
mod ruby {
    use super::*;
    use crate::agent::recording::recipes;

    /// The driver an Agent writes for the demo: load the files, make the call in `LenzProbe.record`.
    const LOADS: &str = "require ENV.fetch(\"LENZ_PROBE_HELPER\")\nrequire File.expand_path(\"cart\", Dir.pwd)\nrequire File.expand_path(\"orders\", Dir.pwd)\nLenzProbe.record { Orders.new.create({ qty: \"5\" }) }\n";
    /// The same under Rails' runner, which has loaded the app already.
    const LOADED: &str = "require ENV.fetch(\"LENZ_PROBE_HELPER\")\nLenzProbe.record { Orders.new.create({ qty: \"5\" }) }\n";
    /// A stand-in for Rails' `bin/rails runner`: it loads the app's code, then the script, and says what it was run
    /// with; it refuses Spring and a Bundler that could write the lockfile.
    const RAILS: &str = "#!/usr/bin/env ruby\nabort \"runner only\" unless ARGV[0] == \"runner\"\nabort \"Spring\" unless ENV[\"DISABLE_SPRING\"] == \"1\"\nabort \"Bundler may write\" unless ENV[\"BUNDLE_FROZEN\"] == \"true\"\nrequire File.expand_path(\"cart\", Dir.pwd)\nrequire File.expand_path(\"orders\", Dir.pwd)\nload ARGV[1]\n";
    const GEMFILE: &str = "source \"https://rubygems.org\"\n";
    const LOCK: &str = "GEM\n  remote: https://rubygems.org/\n  specs:\n\nPLATFORMS\n  ruby\n\nDEPENDENCIES\n";

    fn installed(program: &str) -> bool {
        crate::semantics::provider::find_executable(Path::new(program), None).is_some()
    }

    fn recipe() -> Recipe { *recipes().iter().find(|r| r.language == "Ruby").expect("Ruby's recipe") }

    /// The project's files and their bytes.
    fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
        files(root).into_iter().filter(|f| !f.ends_with('/')).map(|f| { let bytes = std::fs::read(root.join(&f)).unwrap(); (f, bytes) }).collect()
    }

    /// Records the demo with `driver` in a project with `extra` files; the plan's text.
    fn recorded(extra: &[(&str, &str, bool)], driver: &str) -> (tempfile::TempDir, Fixture, String) {
        let d = tempfile::tempdir().unwrap();
        let mut f = fixture_with(d.path(), recipe(), recording(driver, &[], &[]), extra);
        trust(&mut f.s);
        let before = snapshot(&f.root);
        record(&mut f.s);
        let text = planned(&mut f.s);
        f.s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
        finished(&mut f.s);
        assert_eq!(snapshot(&f.root), before, "no project file touched");
        assert_eq!(git(&f.root, &["status", "--porcelain", "--ignored"]), "", "nothing new in the project");
        assert!(private(&f.s).iter().all(|n| n == "lenz_probe.rb"), "the driver, steps and probes are removed: {:?}", private(&f.s));
        (d, f, text)
    }

    /// Every step is recorded with the run's values, which differ from the Lineage's illustrative ones.
    fn assert_recorded(f: &Fixture) {
        let v = view(&f.s);
        assert_eq!(v.status_text(), "4 steps · Recorded 4 of 4 steps · 4 differ from the Agent's examples", "{:?} {:?}", v.log, f.s.state().messages);
        let hits = |n| v.recorded(n).map(|r| r.hits.clone()).unwrap_or_default();
        assert_eq!([hits(0), hits(1), hits(2), hits(3)], [vec!["\"5\"".to_owned()], vec!["\"5\"".to_owned()], vec!["5".to_owned()], vec!["5".to_owned()]]);
    }

    #[test]
    fn plain_ruby_records_every_step_with_the_tracepoint_helper() {
        if !installed("ruby") { eprintln!("skipped: no ruby"); return; }
        let (_d, f, text) = recorded(&[], LOADS);
        assert!(text.contains("(Ruby, driver by local)") && text.contains("Runs: ruby ") && text.contains("recording-1.rb"), "{text}");
        assert!(text.contains("Probes: Lenz's lenz_probe.rb reads the values of 4 steps as the run passes them"), "{text}");
        let asked = f.agent.asked.lock().unwrap().clone();
        assert!(asked[1].contains("Lenz runs it as `ruby <driver>`") && asked[1].contains("LenzProbe.record"), "{}", asked[1]);
        assert!(!asked[1].contains("bin/rails runner"), "{}", asked[1]);
        assert_recorded(&f);
    }

    #[test]
    fn a_bundled_project_runs_frozen_and_keeps_its_lockfile() {
        if !installed("ruby") || !installed("bundle") { eprintln!("skipped: no ruby or bundle"); return; }
        let (_d, f, text) = recorded(&[("Gemfile", GEMFILE, false), ("Gemfile.lock", LOCK, false)], LOADS);
        assert!(text.contains("Runs: bundle exec ruby "), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("It runs with bundle exec"));
        assert_recorded(&f);
    }

    #[test]
    fn a_gemfile_without_a_lockfile_runs_plain_ruby_so_bundler_writes_none() {
        if !installed("ruby") { eprintln!("skipped: no ruby"); return; }
        let (_d, f, text) = recorded(&[("Gemfile", GEMFILE, false)], LOADS);
        assert!(text.contains("Runs: ruby "), "{text}");
        assert_recorded(&f);
    }

    /// The run's Ruby is the one `providers.ruby-lsp` selects, found on its `PATH` with its variables set, as the
    /// Tests tab runs it; here a stand-in `ruby` that writes one probe with the provider's `GEM_HOME`.
    #[cfg(unix)]
    #[test]
    fn the_run_uses_the_ruby_that_providers_ruby_lsp_selects() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("rubies/3.3/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let log = d.path().join("ran");
        let script = format!("#!/bin/sh\nprintf 'ran=%s arg=%s\\n' \"$0\" \"$1\" >> '{}'\nprintf '{{\"anchor\": \"orders.rb:3\", \"name\": \"qty\", \"value\": \"%s\", \"hit\": 1}}\\n' \"$GEM_HOME\" >> \"$LENZ_PROBE_FILE\"\n", log.display());
        std::fs::write(bin.join("ruby"), script).unwrap();
        std::fs::set_permissions(bin.join("ruby"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut f = fixture(d.path(), recipe(), recording(LOADS, &[], &[]));
        let env = serde_json::json!({ "GEM_HOME": "/gems/3.3", "PATH": format!("{}:/usr/bin:/bin", bin.display()) });
        super::super::test_runs::ruby_provider_env(&mut f.s, &d.path().join("session"), env);
        trust(&mut f.s);
        record(&mut f.s);
        let _ = planned(&mut f.s);
        f.s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
        finished(&mut f.s);
        let ran = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(ran.starts_with(&format!("ran={} arg=", bin.join("ruby").display())) && ran.contains("recording-1.rb"), "{ran}");
        assert_eq!(view(&f.s).recorded(0).map(|r| r.hits.clone()), Some(vec!["/gems/3.3".to_owned()]), "{:?}", f.s.state().messages);
    }

    #[cfg(unix)]
    #[test]
    fn a_rails_app_runs_through_its_runner_without_spring() {
        if !installed("ruby") { eprintln!("skipped: no ruby"); return; }
        let (_d, f, text) = recorded(&[("bin/rails", RAILS, true), ("Gemfile", GEMFILE, false), ("Gemfile.lock", LOCK, false)], LOADED);
        assert!(text.contains("Runs: bin/rails runner "), "{text}");
        let asked = f.agent.asked.lock().unwrap().clone();
        assert!(asked[1].contains("Lenz runs it as `bin/rails runner <driver>`") && asked[1].contains("ActiveRecord::Rollback"), "{}", asked[1]);
        assert_recorded(&f);
    }
}

/// Python's, Bash's, JavaScript's and TypeScript's recipes, run for real with Lenz's helpers. Skipped where the
/// interpreter is missing.
mod languages {
    use super::*;
    use crate::agent::recording::recipes;

    fn installed(program: &str) -> bool { crate::semantics::provider::find_executable(Path::new(program), None).is_some() }

    fn recipe(language: &str) -> Recipe { *recipes().iter().find(|r| r.language == language).expect("a recipe") }

    fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
        files(root).into_iter().filter(|f| !f.ends_with('/')).map(|f| { let bytes = std::fs::read(root.join(&f)).unwrap(); (f, bytes) }).collect()
    }

    /// The Agent's answer with `stand_ins` named.
    fn answer_with(driver: &str, stand_ins: &[&str]) -> String {
        let mut answer: serde_json::Value = serde_json::from_str(&recording(driver, &[], &[])).unwrap();
        answer["stand_ins"] = serde_json::json!(stand_ins);
        answer.to_string()
    }

    /// Records `demo` with `answer`: the plan's text; the project is unchanged and the private folder cleaned.
    fn recorded(demo: Demo, language: &str, answer: String, extra: &[(&str, &str, bool)]) -> (tempfile::TempDir, Fixture, String) {
        let d = tempfile::tempdir().unwrap();
        let mut f = fixture_of(d.path(), demo, recipe(language), answer, extra);
        trust(&mut f.s);
        let before = snapshot(&f.root);
        record(&mut f.s);
        let text = planned(&mut f.s);
        f.s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
        finished(&mut f.s);
        assert_eq!(snapshot(&f.root), before, "no project file touched");
        assert_eq!(git(&f.root, &["status", "--porcelain", "--ignored"]), "", "nothing new in the project (no __pycache__)");
        assert!(private(&f.s).iter().all(|n| n.starts_with("lenz_probe")), "the driver, steps, stand-ins and probes are removed: {:?}", private(&f.s));
        (d, f, text)
    }

    fn hits(f: &Fixture, n: usize) -> Vec<String> { view(&f.s).recorded(n).map(|r| r.hits.clone()).unwrap_or_default() }

    const CART: &str = "class Cart:\n    def add(self, item, qty):\n        count = int(qty)\n        self.total = count * 2\n        return count\n";
    const ORDERS: &str = "from cart import Cart\n\n\ndef create(params):\n    qty = params[\"qty\"]\n    return Cart().add(None, qty)\n";
    const DRIVER: &str = "import os, sys\nsys.path.insert(0, os.path.dirname(os.environ[\"LENZ_PROBE_HELPER\"]))\nimport lenz_probe\nsys.path.insert(0, os.getcwd())\nfrom orders import create\nwith lenz_probe.record():\n    create({\"qty\": \"5\"})\n";

    fn python_demo() -> Demo<'static> {
        let lineage = serde_json::json!({
            "focus": "used",
            "nodes": [
                {"id": "param", "kind": "source", "source": "request", "anchor": {"file": "orders.py", "start": 5, "end": 5, "symbol": "qty"},
                 "label": "params[\"qty\"]", "explanation": "The quantity arrives with the request.", "value": "'3'"},
                {"id": "qty", "kind": "transform", "anchor": {"file": "cart.py", "start": 2, "end": 2, "symbol": "qty"}, "label": "qty", "explanation": "add receives it.", "value": "'3'"},
                {"id": "count", "kind": "transform", "anchor": {"file": "cart.py", "start": 3, "end": 3, "symbol": "count"}, "label": "count", "explanation": "Converted.", "value": "3"},
                {"id": "used", "kind": "target", "anchor": {"file": "cart.py", "start": 4, "end": 4, "symbol": "self.total"}, "label": "self.total", "explanation": "Doubled.", "value": "6"}
            ],
            "edges": [
                {"from": "param", "to": "qty", "kind": "passed", "explanation": "Passed to add.", "at": {"file": "orders.py", "start": 6, "end": 6, "symbol": "add"}},
                {"from": "qty", "to": "count", "kind": "assigned", "explanation": "int(qty)"},
                {"from": "count", "to": "used", "kind": "assigned", "explanation": "count * 2"}
            ]
        }).to_string();
        Demo { files: &[("cart.py", CART), ("orders.py", ORDERS)], lineage, file: "cart.py", at: LineColumn { line: 4, column: Some(22) } }
    }

    #[test]
    fn python_records_every_step_with_settrace_and_writes_no_bytecode() {
        if !installed("python3") { eprintln!("skipped: no python3"); return; }
        let (_d, f, text) = recorded(python_demo(), "Python", recording(DRIVER, &[], &[]), &[]);
        assert!(text.contains("(Python, driver by local)") && text.contains("python") && text.contains("recording-1.py"), "{text}");
        assert!(text.contains("Probes: Lenz's lenz_probe.py reads the values of 4 steps"), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("with lenz_probe.record():"));
        assert_eq!(view(&f.s).status_text(), "4 steps · Recorded 4 of 4 steps · 4 differ from the Agent's examples", "{:?} {:?}", view(&f.s).log, f.s.state().messages);
        assert_eq!([hits(&f, 0), hits(&f, 1), hits(&f, 2), hits(&f, 3)], [vec!["'5'".to_owned()], vec!["'5'".to_owned()], vec!["5".to_owned()], vec!["10".to_owned()]]);
    }

    /// The project's own virtual environment runs the driver, activated: here a stand-in interpreter that writes one
    /// probe with the `VIRTUAL_ENV` it was given.
    #[cfg(unix)]
    #[test]
    fn the_project_s_virtual_environment_runs_the_driver() {
        const PYTHON: &str = "#!/bin/sh\nprintf '{\"anchor\": \"orders.py:5\", \"name\": \"qty\", \"value\": \"%s\", \"hit\": 1}\\n' \"$VIRTUAL_ENV|$PYTHONDONTWRITEBYTECODE\" >> \"$LENZ_PROBE_FILE\"\n";
        let (_d, f, text) = recorded(python_demo(), "Python", recording(DRIVER, &[], &[]), &[(".venv/pyvenv.cfg", "home = /usr/bin\n", false), (".venv/bin/python", PYTHON, true)]);
        let venv = f.root.join(".venv");
        assert!(text.contains(&format!("Runs: {} ", venv.join("bin/python").display())), "{text}");
        assert_eq!(hits(&f, 0), [format!("{}|1", venv.display())]);
    }

    const DEPLOY: &str = "#!/usr/bin/env bash\nset -euo pipefail\nname() {\n  local env=$1\n  local tag=\"app-$env\"\n  for i in 1 2; do\n    tag=\"$tag.$i\"\n  done\n  echo \"$tag\"\n}\ntarget=$(name \"$1\")\nrm -rf \"$PWD/keep.txt\"\ncommand rm -f \"$PWD/keep.txt\"\nsh -c 'rm -f \"$PWD/keep.txt\"'\nprintf '%s\\n' \"$PWD/keep.txt\" | xargs rm -f\ngit push origin main\necho \"deployed $target\"\n";
    const STAND_INS: [&str; 9] = ["rm", "mv", "curl", "wget", "git", "ssh", "scp", "rsync", "sudo"];

    fn bash_demo() -> Demo<'static> {
        let node = |id: &str, kind: &str, line: u32, name: &str, value: &str| serde_json::json!({"id": id, "kind": kind, "anchor": {"file": "deploy.sh", "start": line, "end": line, "symbol": name},
            "label": format!("${name}"), "explanation": "A step.", "value": value});
        let mut first = node("env", "source", 4, "env", "prod");
        first["source"] = "parameter".into();
        let lineage = serde_json::json!({
            "focus": "target",
            "nodes": [first, node("tag", "transform", 5, "tag", "app-prod"), node("loop", "transform", 7, "tag", "app-prod.1"), node("target", "target", 11, "target", "app-prod.1.2")],
            "edges": [
                {"from": "env", "to": "tag", "kind": "assigned", "explanation": "Prefixed."},
                {"from": "tag", "to": "loop", "kind": "assigned", "explanation": "Suffixed in a loop."},
                {"from": "loop", "to": "target", "kind": "returned", "explanation": "Echoed back."}
            ]
        }).to_string();
        Demo { files: &[("deploy.sh", DEPLOY), ("keep.txt", "keep me\n")], lineage, file: "deploy.sh", at: LineColumn { line: 11, column: Some(1) } }
    }

    #[test]
    fn bash_records_through_traps_and_its_stand_ins_stop_the_real_commands() {
        if !installed("bash") || cfg!(not(unix)) { eprintln!("skipped: no bash"); return; }
        let driver = "source \"$LENZ_PROBE_HELPER\"\nlenz_probe_record source \"$PWD/deploy.sh\" staging\n";
        let (_d, f, text) = recorded(bash_demo(), "Bash", answer_with(driver, &STAND_INS), &[]);
        assert!(text.contains("Runs: bash ") && text.contains("Stand-ins: rm, mv, curl, wget, git, ssh, scp, rsync, sudo (programs first on PATH that only log their arguments)"), "{text}");
        assert_eq!(std::fs::read_to_string(f.root.join("keep.txt")).unwrap(), "keep me\n", "rm, command rm, a child's rm and xargs rm reached the stand-in");
        // Under `set -e`, a real `git push` to the missing remote would end the script with status 128.
        assert_eq!(f.s.state().terminal().active().and_then(|t| t.exit()).and_then(|e| e.code), Some(0), "git push reached the stand-in");
        assert_eq!(view(&f.s).status_text(), "4 steps · Recorded 4 of 4 steps · 4 differ from the Agent's examples", "{:?} {:?}", view(&f.s).log, f.s.state().messages);
        assert_eq!([hits(&f, 0), hits(&f, 1), hits(&f, 2), hits(&f, 3)],
            [vec!["staging".to_owned()], vec!["app-staging".to_owned()], vec!["app-staging.1".to_owned(), "app-staging.1.2".to_owned()], vec!["app-staging.1.2".to_owned()]]);
    }

    #[test]
    fn a_bash_driver_must_name_the_recipe_s_stand_ins() {
        if !installed("bash") { eprintln!("skipped: no bash"); return; }
        let d = tempfile::tempdir().unwrap();
        let mut f = fixture_of(d.path(), bash_demo(), recipe("Bash"), answer_with("source \"$LENZ_PROBE_HELPER\"\n", &["rm"]), &[]);
        trust(&mut f.s);
        record(&mut f.s);
        settle(&mut f.s, |s| !s.recording());
        assert!(f.s.recording_prompt().is_none(), "refused before any plan");
        assert!(view(&f.s).log.iter().any(|l| l.contains("sent the result back")), "{:?}", view(&f.s).log);
    }

    /// Node with type stripping: 22.6 or later.
    fn node_strips_types() -> bool {
        let Ok(out) = std::process::Command::new("node").arg("--version").output() else { return false };
        let version = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<u32> = version.trim().trim_start_matches('v').split('.').filter_map(|p| p.parse().ok()).collect();
        matches!(parts.as_slice(), [major, minor, ..] if *major > 22 || (*major == 22 && *minor >= 6))
    }

    fn node_demo(cart: (&'static str, &'static str), orders: (&'static str, &'static str), lines: [u32; 4]) -> Demo<'static> {
        let [order, param, count, total] = lines;
        let at = |file: &str, line: u32, symbol: &str| serde_json::json!({"file": file, "start": line, "end": line, "symbol": symbol});
        let lineage = serde_json::json!({
            "focus": "used",
            "nodes": [
                {"id": "param", "kind": "source", "source": "request", "anchor": at(orders.0, order, "qty"), "label": "params.qty", "explanation": "The quantity arrives.", "value": "'3'"},
                {"id": "qty", "kind": "transform", "anchor": at(cart.0, param, "qty"), "label": "qty", "explanation": "add receives it.", "value": "'3'"},
                {"id": "count", "kind": "transform", "anchor": at(cart.0, count, "count"), "label": "count", "explanation": "Converted.", "value": "3"},
                {"id": "used", "kind": "target", "anchor": at(cart.0, total, "this.total"), "label": "this.total", "explanation": "Doubled.", "value": "6"}
            ],
            "edges": [
                {"from": "param", "to": "qty", "kind": "passed", "explanation": "Passed to add.", "at": at(orders.0, order + 1, "add")},
                {"from": "qty", "to": "count", "kind": "assigned", "explanation": "Number(qty)"},
                {"from": "count", "to": "used", "kind": "assigned", "explanation": "count * 2"}
            ]
        }).to_string();
        let files: &'static [(&'static str, &'static str)] = Box::leak(vec![cart, orders].into_boxed_slice());
        Demo { files, lineage, file: cart.0, at: LineColumn { line: total, column: Some(18) } }
    }

    const CART_JS: &str = "class Cart {\n  add(item, qty) {\n    const count = Number(qty);\n    this.total = count * 2;\n    return count;\n  }\n}\nmodule.exports = { Cart };\n";
    const ORDERS_JS: &str = "const { Cart } = require('./cart');\n\nfunction create(params) {\n  const qty = params.qty;\n  return new Cart().add(null, qty);\n}\nmodule.exports = { create };\n";
    const JS_DRIVER: &str = "import { createRequire } from 'node:module';\nconst require = createRequire(process.cwd() + '/');\nconst probe = require(process.env.LENZ_PROBE_HELPER);\nconst { create } = require('./orders.js');\nawait probe.record(() => create({ qty: '5' }));\n";

    fn assert_node_recorded(f: &Fixture) {
        assert_eq!(view(&f.s).status_text(), "4 steps · Recorded 4 of 4 steps · 4 differ from the Agent's examples", "{:?} {:?}", view(&f.s).log, f.s.state().messages);
        assert_eq!([hits(f, 0), hits(f, 1), hits(f, 2), hits(f, 3)], [vec!["'5'".to_owned()], vec!["'5'".to_owned()], vec!["5".to_owned()], vec!["10".to_owned()]]);
    }

    #[test]
    fn javascript_records_through_the_inspector_from_a_worker_thread() {
        if !installed("node") { eprintln!("skipped: no node"); return; }
        let demo = node_demo(("cart.js", CART_JS), ("orders.js", ORDERS_JS), [4, 2, 3, 4]);
        let (_d, f, text) = recorded(demo, "JavaScript", recording(JS_DRIVER, &[], &[]), &[]);
        assert!(text.contains("(JavaScript, driver by local)") && text.contains("node") && text.contains("recording-1.mjs"), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("await probe.record(() => ...)"));
        assert_node_recorded(&f);
    }

    const CART_TS: &str = "export class Cart {\n  total: number = 0;\n  add(item: string | null, qty: string): number {\n    const count: number = Number(qty);\n    this.total = count * 2;\n    return count;\n  }\n}\n";
    const ORDERS_TS: &str = "import { Cart } from './cart.ts';\n\ninterface Params { qty: string }\nexport function create(params: Params): number {\n  const qty: string = params.qty;\n  return new Cart().add(null, qty);\n}\n";
    const TS_DRIVER: &str = "import { createRequire } from 'node:module';\nconst require = createRequire(process.cwd() + '/');\nconst probe = require(process.env.LENZ_PROBE_HELPER);\nconst { create } = await import(new URL('./orders.ts', 'file://' + process.cwd() + '/').href);\nawait probe.record(() => create({ qty: '5' }));\n";

    #[test]
    fn typescript_records_with_types_stripped_on_its_own_lines() {
        if !installed("node") || !node_strips_types() { eprintln!("skipped: no node 22.6 or later"); return; }
        let demo = node_demo(("cart.ts", CART_TS), ("orders.ts", ORDERS_TS), [5, 3, 4, 5]);
        let (_d, f, text) = recorded(demo, "TypeScript", recording(TS_DRIVER, &[], &[]), &[("package.json", "{\"type\": \"module\"}\n", false)]);
        assert!(text.contains(" --experimental-strip-types --disable-warning=ExperimentalWarning ") && text.contains("recording-1.mjs"), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("run by Node's type stripping"));
        assert_node_recorded(&f);
    }

    /// Code that only runs in a browser: the Agent answers why, and nothing is planned or run.
    #[test]
    fn browser_only_code_is_reported_as_not_recordable() {
        let d = tempfile::tempdir().unwrap();
        let answer = serde_json::json!({"summary": "", "not_recordable": "The steps need a browser: they read window.location."}).to_string();
        let demo = node_demo(("cart.js", CART_JS), ("orders.js", ORDERS_JS), [4, 2, 3, 4]);
        let mut f = fixture_of(d.path(), demo, recipe("JavaScript"), answer, &[]);
        trust(&mut f.s);
        record(&mut f.s);
        settle(&mut f.s, |s| !s.recording());
        assert!(f.s.recording_prompt().is_none() && f.s.state().terminal().tabs.is_empty(), "nothing planned or run");
        let said = "Recording: not recordable: The steps need a browser: they read window.location.";
        assert!(f.s.state().messages.iter().any(|m| m == said), "{:?}", f.s.state().messages);
        assert_eq!(view(&f.s).log.last().map(String::as_str), Some(said));
        assert!(private(&f.s).is_empty(), "{:?}", private(&f.s));
    }

    const CART_JAVA: &str = "package shop;\n\npublic class Cart {\n    int total;\n    public int add(String item, String qty) {\n        int count = Integer.parseInt(qty);\n        this.total = count * 2;\n        return count;\n    }\n}\n";
    const ORDERS_JAVA: &str = "package shop;\n\npublic class Orders {\n    public static int create(java.util.Map<String, String> params) {\n        String qty = params.get(\"qty\");\n        return new Cart().add(null, qty);\n    }\n}\n";
    const JAVA_DRIVER: &str = "import java.util.Map;\nimport java.util.concurrent.Callable;\n\npublic class Recording {\n    static <T> T record(Callable<T> call) throws Exception { return call.call(); }\n\n    public static void main(String[] args) throws Exception {\n        Map<String, String> params = Map.of(\"qty\", \"5\");\n        Object count = record(() -> shop.Orders.create(params));\n        System.out.println(count);\n    }\n}\n";

    /// A JDK: `java` with `javac` beside it (JDI comes with every JDK).
    fn jdk() -> bool { installed("java") && installed("javac") }

    fn assert_jvm_recorded(f: &Fixture) {
        assert_eq!(view(&f.s).status_text(), "4 steps · Recorded 4 of 4 steps · 4 differ from the Agent's examples", "{:?} {:?}", view(&f.s).log, f.s.state().messages);
        assert_eq!([hits(f, 0), hits(f, 1), hits(f, 2), hits(f, 3)], [vec!["\"5\"".to_owned()], vec!["\"5\"".to_owned()], vec!["5".to_owned()], vec!["10".to_owned()]]);
        assert!(f.s.state().messages.iter().any(|m| m.starts_with("Recording: the build took ")), "{:?}", f.s.state().messages);
    }

    /// The home folder's cache of a build tool, where a test finds out whether it can build without downloading.
    fn cached(var: Option<&str>, under_home: &str, path: &str) -> bool {
        let base = var.and_then(std::env::var_os).map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(under_home)));
        base.is_some_and(|b| b.join(path).is_dir())
    }

    /// No build tool: javac compiles the project into Lenz's work folder, and JDI reads the steps, a method's own line
    /// its parameter. The next plan names the last build's time.
    #[test]
    fn java_records_through_the_jvm_debugger_and_builds_outside_the_project() {
        if !jdk() { eprintln!("skipped: no JDK"); return; }
        let demo = node_demo(("shop/Cart.java", CART_JAVA), ("shop/Orders.java", ORDERS_JAVA), [5, 5, 6, 7]);
        let (_d, mut f, text) = recorded(demo, "Java", recording(JAVA_DRIVER, &[], &[]), &[]);
        assert!(text.contains("(Java, driver by local)") && text.contains("lenz_probe.java javac ") && text.contains("recording-1.java"), "{text}");
        assert!(text.contains("Build: javac compiles the project's .java files into Lenz's private folder (its time is shown when it ends)"), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("record(() -> ...)"));
        assert_jvm_recorded(&f);
        record(&mut f.s);
        let again = planned(&mut f.s);
        assert!(again.contains("(the last build took ") && again.contains("s)\n"), "{again}");
        f.s.dispatch(Command::RecordingChoice(RecordingChoice::Cancel));
        finished(&mut f.s);
        assert!(private(&f.s).iter().all(|n| n.starts_with("lenz_probe")), "{:?}", private(&f.s));
    }

    const POM: &str = "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n  <modelVersion>4.0.0</modelVersion>\n  <groupId>shop</groupId>\n  <artifactId>shop</artifactId>\n  <version>1.0</version>\n</project>\n";

    /// Maven resolves the dependencies and javac compiles into Lenz's work folder: no target/ in the project.
    /// Skipped without Maven or with no dependency plugin in its local repository (the test downloads nothing).
    #[test]
    fn java_records_a_maven_project_without_its_target_folder() {
        if !jdk() || !installed("mvn") || !cached(None, ".m2/repository", "org/apache/maven/plugins/maven-dependency-plugin") {
            eprintln!("skipped: no Maven with its dependency plugin cached"); return;
        }
        let demo = node_demo(("src/main/java/shop/Cart.java", CART_JAVA), ("src/main/java/shop/Orders.java", ORDERS_JAVA), [5, 5, 6, 7]);
        let (_d, f, text) = recorded(demo, "Java", recording(JAVA_DRIVER, &[], &[]), &[("pom.xml", POM, false)]);
        assert!(text.contains("lenz_probe.java maven ") && text.contains("Build: Maven resolves the dependencies"), "{text}");
        assert_jvm_recorded(&f);
    }

    const GRADLE_SETTINGS: &str = "rootProject.name = \"shop\"\n";
    const GRADLE_BUILD: &str = "plugins { kotlin(\"jvm\") version \"2.0.21\" }\nrepositories { mavenCentral() }\n";
    const CART_KT: &str = "package shop\n\nclass Cart {\n    var total = 0\n    fun add(item: String?, qty: String): Int {\n        val count = qty.toInt()\n        total = count * 2\n        return count\n    }\n}\n";
    const ORDERS_KT: &str = "package shop\n\nfun create(params: Map<String, String>): Int {\n    val qty = params.getValue(\"qty\")\n    return Cart().add(null, qty)\n}\n";

    /// Gradle builds with every build folder moved into Lenz's work folder: no build/, .gradle or .kotlin in the
    /// project. Skipped without Gradle or with Kotlin's Gradle plugin 2.0.21 not in its cache.
    #[test]
    fn kotlin_records_a_gradle_project_without_its_build_folders() {
        if !jdk() || !installed("gradle") || !cached(Some("GRADLE_USER_HOME"), ".gradle", "caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-gradle-plugin/2.0.21") {
            eprintln!("skipped: no Gradle with Kotlin's plugin cached"); return;
        }
        let driver = JAVA_DRIVER.replace("shop.Orders.create(params)", "shop.OrdersKt.create(params)");
        let demo = node_demo(("src/main/kotlin/shop/Cart.kt", CART_KT), ("src/main/kotlin/shop/Orders.kt", ORDERS_KT), [4, 5, 6, 7]);
        let extra = [("settings.gradle.kts", GRADLE_SETTINGS, false), ("build.gradle.kts", GRADLE_BUILD, false)];
        let (_d, f, text) = recorded(demo, "Kotlin", recording(&driver, &[], &[]), &extra);
        assert!(text.contains("(Kotlin, driver by local)") && text.contains("lenz_probe.java gradle ") && text.contains("Build: Gradle compiles"), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("static methods of its CartKt class"));
        assert_jvm_recorded(&f);
    }

    const CARGO_TOML: &str = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n";
    const LIB_RS: &str = "pub mod cart;\npub mod orders;\n";
    const CART_RS: &str = "pub struct Cart {\n    pub total: u32,\n}\n\nimpl Cart {\n    pub fn add(&mut self, _item: Option<&str>, qty: &str) -> u32 {\n        let count: u32 = qty.parse().unwrap();\n        self.total = count * 2;\n        count\n    }\n}\n";
    const ORDERS_RS: &str = "use std::collections::HashMap;\nuse crate::cart::Cart;\n\npub fn create(params: &HashMap<&str, &str>) -> u32 {\n    let qty = params.get(\"qty\").map(|qty| qty.trim()).unwrap();\n    Cart { total: 0 }.add(None, qty)\n}\n";
    const RUST_DRIVER: &str = "use super::*;\n\n#[test]\nfn record() {\n    let params = HashMap::from([(\"qty\", \"5\")]);\n    let count = create(&params);\n    println!(\"{count}\");\n}\n";

    /// Rust: the driver is a test module appended to src/orders.rs in a worktree with the uncommitted changes (an
    /// edited and a new file reach the run, never the project); a closure on a step's line adds no hit; cargo builds into the project's target folder in the
    /// lenz-recording profile and gdb reads the steps, a function's own line its parameter. Skipped without cargo,
    /// gdb or python3.
    #[test]
    fn rust_records_a_test_module_through_gdb_in_a_worktree_with_the_uncommitted_changes() {
        if !installed("cargo") || !installed("python3") || !(installed("gdb") || installed("rust-gdb")) { eprintln!("skipped: no cargo, gdb or python3"); return; }
        let mut demo = node_demo(("src/cart.rs", CART_RS), ("src/orders.rs", ORDERS_RS), [5, 6, 7, 8]);
        demo.lineage = demo.lineage.replace("this.total", "self.total");
        let mut answer: serde_json::Value = serde_json::from_str(&recording(RUST_DRIVER, &[], &[])).unwrap();
        answer["module"] = serde_json::json!("src/orders.rs");
        let d = tempfile::tempdir().unwrap();
        let extra = [("Cargo.toml", CARGO_TOML, false), ("src/lib.rs", LIB_RS, false), (".gitignore", "/target\n", false)];
        let mut f = fixture_of(d.path(), demo, recipe("Rust"), answer.to_string(), &extra);
        trust(&mut f.s);
        // Uncommitted: a new module and lib.rs naming it; the run must see both or it does not build.
        std::fs::write(f.root.join("src/extra.rs"), "pub fn one() -> u32 { 1 }\n").unwrap();
        std::fs::write(f.root.join("src/lib.rs"), format!("{LIB_RS}pub mod extra;\n")).unwrap();
        let source = |root: &Path| snapshot(root).into_iter().filter(|(p, _)| !p.starts_with("target/")).collect::<Vec<_>>();
        let before = source(&f.root);
        record(&mut f.s);
        let text = planned(&mut f.s);
        assert!(text.contains("(Rust, driver by local)") && text.contains("lenz_probe_gdb.py src/orders.rs ") && text.contains("recording-1.rs"), "{text}");
        assert!(text.contains("In: a throwaway copy of the project (a Git worktree with your uncommitted changes), removed afterwards"), "{text}");
        assert!(text.contains("Changes: src/orders.rs (only in the throwaway copy)") && text.contains("Build: cargo builds the package's tests"), "{text}");
        assert!(f.agent.asked.lock().unwrap()[1].contains("use super::*;"));
        f.s.dispatch(Command::RecordingChoice(RecordingChoice::Run));
        finished(&mut f.s);
        assert_eq!(view(&f.s).status_text(), "4 steps · Recorded 4 of 4 steps · 4 differ from the Agent's examples", "{:?} {:?}", view(&f.s).log, f.s.state().messages);
        assert_eq!([hits(&f, 0), hits(&f, 1), hits(&f, 2), hits(&f, 3)], [vec!["\"5\"".to_owned()], vec!["\"5\"".to_owned()], vec!["5".to_owned()], vec!["10".to_owned()]]);
        assert!(f.s.state().messages.iter().any(|m| m.starts_with("Recording: the build took ")), "{:?}", f.s.state().messages);
        assert_eq!(source(&f.root), before, "no project source touched");
        assert_eq!(git(&f.root, &["status", "--porcelain", "--ignored"]), " M src/lib.rs\n?? src/extra.rs\n!! target/\n", "only the build output is new");
        if std::env::var_os("CARGO_TARGET_DIR").is_none() { assert!(f.root.join("target/lenz-recording").is_dir(), "{:?}", files(&f.root)); }
        assert_eq!(worktrees(&f.root), 1, "the worktree is removed");
        assert!(private(&f.s).iter().all(|n| n.starts_with("lenz_probe")), "{:?}", private(&f.s));
    }
}
