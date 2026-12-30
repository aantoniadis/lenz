use super::*;
use super::test_runs::tests_ended;
use crate::session::{DebugCommand, DebugMark, DebugTab, DialogCommand, On, Running};
use crate::terminal::Command as T;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};

const SCRIPT: &str = "a = 1\nb = 2\nc = a + b\nputs c\n";

fn caret_to(s: &mut Session, line: usize) {
    let at = s.state().current_source().unwrap().line_range(line).unwrap().start;
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
}

fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().debug_marks(tab, 0..100).into_iter().map(|(l, m)| (l, m.glyph())).collect()
}

/// `settle`, saying on timeout what the debugger, the messages and the terminal show.
pub(super) fn wait(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) {
    wait_for(s, 15, what, done)
}

pub(super) fn wait_for(s: &mut Session, seconds: u64, what: &str, done: impl Fn(&Session) -> bool) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(seconds);
    while !done(s) {
        if std::time::Instant::now() > until {
            let console: Vec<String> = s.state().debug().map(|d| d.debugger.console().map(|l| l.text.clone()).collect()).unwrap_or_default();
            let tab = s.state().terminal().active().map(|t| (t.label().to_owned(), t.running(), t.exit().map(|e| e.to_string()), t.error().map(str::to_owned)));
            panic!("timed out waiting for {what}: console {console:?}, messages {:?}, terminal {tab:?}, {:?}, status {:?}", s.state().messages, s.state().debug_headline(), s.state().debug().map(|d| d.debugger.status().clone()));
        }
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
    }
}

fn open_file(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    wait(s, "the file to open", |s| s.state().current_source().is_some_and(|d| d.source() == path));
}

fn result_texts(s: &Session) -> Vec<String> {
    s.state().results().map(|r| r.hits().iter().map(|h| h.text.to_string()).collect()).unwrap_or_default()
}

#[test]
fn breakpoints_toggle_in_the_gutter_follow_edits_and_explain_themselves() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT), ("notes.txt", "x\n")], "app/x.rb");
    let tab = s.state().active().unwrap().id();
    assert!(s.state().has_debug_column(tab));
    assert_eq!(s.disabled(CommandId::ClearBreakpoints), Some("There are no breakpoints"));
    assert_eq!(s.disabled(CommandId::Resume), Some("The program is not stopped in the debugger"));
    assert_eq!(s.disabled(CommandId::ShowDebugger), Some("Nothing was debugged yet and there are no breakpoints"));
    assert_eq!(s.disabled(CommandId::Relaunch), Some("Nothing was run yet"));
    assert_eq!(s.disabled(CommandId::RunCurrentFile), None);

    caret_to(&mut s, 1);
    s.dispatch(Command::ToggleBreakpoint { line: None });
    s.dispatch(Command::ToggleBreakpoint { line: Some(3) });
    assert_eq!(marks(&s), [(1, '●'), (3, '●')]);
    assert_eq!(s.state().debug_mark_tooltip(tab, 1).as_deref(), Some("Breakpoint; click to remove"));
    assert_eq!(s.disabled(CommandId::ClearBreakpoints), None);

    // Two lines typed above move both down; the line's own text stays its anchor.
    caret_to(&mut s, 0);
    s.enable_text_input_for_test();
    s.dispatch(Command::InsertText { text: "# one\n# two\n".into(), kind: crate::text::EditKind::Typing });
    assert_eq!(marks(&s), [(3, '●'), (5, '●')]);
    s.dispatch(Command::ToggleBreakpoint { line: Some(5) });
    assert_eq!(marks(&s), [(3, '●')]);

    // A text file takes none, and says so.
    open_file(&mut s, &d.path().join("notes.txt"));
    let notes = s.state().active().unwrap().id();
    assert!(!s.state().has_debug_column(notes));
    assert_eq!(s.disabled(CommandId::RunCurrentFile), Some("Lenz cannot run this kind of file yet"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    assert!(!s.state().has_debug_column(notes));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Lenz has no debugger for this kind of file"));
    s.dispatch(Command::ClearBreakpoints);
    assert!(s.state().breakpoints().is_empty());
}

#[test]
fn the_run_and_debug_menus_hold_their_commands_and_choosers_list_configurations() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::write(d.path().join(crate::run_config::FILE), "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n").unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let menu = |g| CommandId::ALL.iter().copied().filter(|id| id.group() == g).collect::<Vec<_>>();
    assert!(menu(crate::actions::CommandGroup::Run).contains(&CommandId::DebugConfiguration));
    assert_eq!(menu(crate::actions::CommandGroup::Debug).first(), Some(&CommandId::ToggleBreakpoint));
    assert_eq!(s.action(CommandId::DebugConfiguration), crate::actions::CatalogAction::Interface(crate::actions::InterfaceAction::Choose(crate::navigation::Scope::Debug)));
    assert_eq!(s.key_hint(CommandId::ToggleBreakpoint).as_deref(), Some("Ctrl+F8"));
    assert_eq!(s.key_hint(CommandId::StepOver).as_deref(), Some("F6"));

    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Run, query: String::new() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending));
    let rows: Vec<(String, String)> = s.state().navigation().unwrap().rows.iter().map(|r| (r.label.clone(), r.detail.clone())).collect();
    assert_eq!(rows, [("Seed".into(), "rake db:seed".into()), ("Ruby: app/x.rb".into(), "ruby app/x.rb".into())]);
    assert!(s.navigation_status().contains("Enter runs"));

    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Evaluate, query: "a + 1".into() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let revision = s.state().navigation().unwrap().revision;
    let Some(crate::navigation::Chosen::Command(c)) = s.navigation_choice(revision, 0) else { panic!("no evaluate row") };
    assert_eq!(c, Command::Debug(DebugCommand::Evaluate("a + 1".into())));
}

#[test]
fn edit_run_configurations_creates_the_file_from_what_was_detected_and_opens_it() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    s.dispatch(Command::OpenRunConfigurationFile);
    let file = d.path().join(crate::run_config::FILE);
    settle(&mut s, |s| s.state().current_source().is_some_and(|d| d.source() == file));
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# Lenz Run Configurations"));
    // An existing file is opened as it is.
    std::fs::write(&file, "[[configuration]]\nname = \"Mine\"\nkind = \"rails-console\"\n").unwrap();
    s.dispatch(Command::OpenRunConfigurationFile);
    assert!(std::fs::read_to_string(&file).unwrap().contains("Mine"));
}

#[test]
fn a_missing_debug_gem_or_configuration_is_refused_with_its_reason() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("Gemfile", "gem \"rails\"\n"), ("Gemfile.lock", "GEM\n  specs:\n    rails (8.1.0)\n"), ("app/x.rb", SCRIPT)], "app/x.rb");
    s.dispatch(Command::LaunchFile { debug: true });
    assert!(s.state().messages.iter().any(|m| m.contains("gem \"debug\"")), "{:?}", s.state().messages);
    assert!(s.state().debug().is_none());
    s.dispatch(Command::Launch { name: "Nope".into(), debug: false });
    assert!(s.state().messages.iter().any(|m| m.contains("no configuration named “Nope”")));
}

/// A configuration that runs `bin/app` (a shell script) with `bin/` first on PATH, where Debug finds a stand-in
/// `rdbg` that only waits: the test itself is the debug adapter, on the socket path `rdbg` was given.
#[cfg(target_os = "linux")]
fn project_with_fake_rdbg(root: &Path) -> Session {
    project_with_fake_rdbg_and(root, SCRIPT)
}

fn project_with_fake_rdbg_and(root: &Path, script: &str) -> Session {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    for (name, text) in [("bin/app", "#!/bin/sh\necho app ran > \"$(dirname \"$0\")/../ran\"\n"), ("bin/rdbg", "#!/bin/sh\nexec sleep 30\n")] {
        std::fs::write(root.join(name), text).unwrap();
        std::fs::set_permissions(root.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    std::fs::write(root.join(crate::run_config::FILE), format!("[[configuration]]\nname = \"App\"\nkind = \"command\"\nprogram = \"bin/app\"\nenv = {{ PATH = \"{path}\" }}\n")).unwrap();
    known(project_with(root, &[("app/x.rb", script)], "app/x.rb"))
}

/// Once the project's languages are found, which is done in the background: a command is debugged in one of them.
fn known(mut s: Session) -> Session {
    settle(&mut s, |s| crate::run_config::GROUPS.iter().any(|g| s.state.found.has(g)));
    s
}

#[cfg(target_os = "linux")]
#[test]
fn run_starts_a_configuration_in_the_run_tab_and_reports_its_end() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with_fake_rdbg(d.path());
    s.dispatch(Command::Launch { name: "App".into(), debug: false });
    assert_eq!(s.state().terminal().active().map(|t| t.label().to_owned()).as_deref(), Some("App"));
    settle(&mut s, |s| s.state().messages.iter().any(|m| m.starts_with("App ended")));
    assert_eq!(std::fs::read_to_string(d.path().join("ran")).unwrap(), "app ran\n");
    assert_eq!(s.disabled(CommandId::StopLaunch), Some("Nothing is running"));
    assert_eq!(s.disabled(CommandId::Relaunch), None);
    std::fs::remove_file(d.path().join("ran")).unwrap();
    s.dispatch(Command::Relaunch(On::Focus));
    settle(&mut s, |s| s.state().messages.iter().filter(|m| m.starts_with("App ended")).count() == 2);
    assert!(d.path().join("ran").exists());
}

/// Command configurations, each running the shell script of its name in `bin/`.
#[cfg(target_os = "linux")]
fn project_running(root: &Path, programs: &[(&str, &str)]) -> Session {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root.join("bin")).unwrap();
    for (name, script) in programs {
        std::fs::write(root.join("bin").join(name), format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(root.join("bin").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    configure(root, &programs.iter().map(|(name, _)| (*name, "")).collect::<Vec<_>>());
    let mut s = project_with(root, &[("app/x.rb", SCRIPT)], "app/x.rb");
    let last = programs.last().unwrap().0;
    wait(&mut s, "the configurations", |s| s.state().runs.has(last));
    s
}

/// Writes run.toml: a command for each name, with its other lines.
#[cfg(target_os = "linux")]
fn configure(root: &Path, commands: &[(&str, &str)]) {
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    let text: String = commands.iter().map(|(name, more)| format!("[[configuration]]\nname = \"{name}\"\nkind = \"command\"\nprogram = \"bin/{name}\"\n{more}\n")).collect();
    std::fs::write(root.join(crate::run_config::FILE), text).unwrap();
}

#[cfg(target_os = "linux")]
pub(super) fn run_tabs(s: &Session) -> Vec<(crate::terminal::Id, String, bool)> {
    s.state().terminal().view(crate::terminal::Panel::Run).tabs().map(|t| (t.id(), t.label().to_owned(), t.running())).collect()
}

/// Starts `name` and waits until its program runs.
#[cfg(target_os = "linux")]
fn start(s: &mut Session, name: &str) {
    s.dispatch(Command::Launch { name: name.into(), debug: false });
    wait(s, "the program to run", |s| run_tabs(s).iter().any(|(_, label, running)| label == name && *running));
}

#[cfg(target_os = "linux")]
pub(super) fn lines(file: &Path) -> Vec<String> {
    std::fs::read_to_string(file).unwrap_or_default().lines().map(str::to_owned).collect()
}

#[cfg(target_os = "linux")]
#[test]
fn programs_run_beside_each_other_each_in_its_own_tab() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("api", "exec sleep 30"), ("web", "exec sleep 30")]);
    assert_eq!((s.running("api"), s.running("web")), (None, None));
    start(&mut s, "api");
    start(&mut s, "web");
    assert_eq!(run_tabs(&s).iter().map(|(_, label, running)| (label.as_str(), *running)).collect::<Vec<_>>(), [("api", true), ("web", true)]);
    assert_eq!((s.running("api"), s.running("web")), (Some(Running::Runs), Some(Running::Runs)));
    s.dispatch(Command::Launch { name: "api".into(), debug: false });
    assert_eq!(s.state().messages.last().map(String::as_str), Some("“api” is already running"));
    assert_eq!(run_tabs(&s).len(), 2);
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_that_ended_runs_again_in_its_own_tab() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("api", "true"), ("web", "exec sleep 30")]);
    let ended = |n: usize| move |s: &Session| s.state().messages.iter().filter(|m| m.starts_with("api ended")).count() == n;
    s.dispatch(Command::Launch { name: "api".into(), debug: false });
    wait(&mut s, "its end", ended(1));
    let tab = run_tabs(&s)[0].0;
    start(&mut s, "web");
    s.dispatch(Command::Launch { name: "api".into(), debug: false });
    wait(&mut s, "its second end", ended(2));
    assert_eq!(run_tabs(&s).iter().map(|(id, label, _)| (*id, label.as_str())).collect::<Vec<_>>()[0], (tab, "api"));
    assert_eq!(run_tabs(&s).len(), 2);
    // Restart Terminal on its tab is a run of it too. A tab runs for a moment after its program ended.
    wait(&mut s, "its tab", |s| run_tabs(s).iter().any(|t| t.0 == tab && !t.2) && !s.terminal_awaiting(tab));
    s.dispatch(Command::Terminal(T::Activate(tab)));
    s.dispatch(Command::Terminal(T::Restart));
    assert_eq!(s.running("api"), Some(Running::Runs));
    wait(&mut s, "its third end", ended(3));
}

#[cfg(target_os = "linux")]
#[test]
fn stop_acts_on_what_it_is_shown_with_and_asks_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("api", "exec sleep 30"), ("web", "exec sleep 30"), ("job", "exec sleep 30"), ("idle", "true")]);
    for name in ["api", "web", "job"] { start(&mut s, name) }
    let stops = |s: &mut Session, on: On, name: &str, left: &[&str]| {
        assert_eq!(s.disabled_on(CommandId::StopLaunch, &on), None, "{on:?}");
        s.dispatch(Command::StopLaunch(on));
        assert!(s.state().terminal().prompt().is_none());
        wait(s, "its end", |s| s.running(name).is_none());
        for other in left { assert_eq!(s.running(other), Some(Running::Runs), "{other}") }
    };
    stops(&mut s, On::Named("api".into()), "api", &["web", "job"]);
    assert_eq!(s.disabled_on(CommandId::StopLaunch, &On::Named("api".into())), Some("It is not running"));
    s.dispatch(Command::StopLaunch(On::Named("api".into())));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("It is not running"));
    // The Run window's front tab, whatever the widget has.
    s.dispatch(Command::SelectRunConfiguration("web".into()));
    assert_eq!(s.state().terminal().view(crate::terminal::Panel::Run).active().unwrap().label(), "job");
    stops(&mut s, On::Tab, "job", &["web"]);
    s.dispatch(Command::SelectRunConfiguration("idle".into()));
    assert_eq!(s.disabled_on(CommandId::StopLaunch, &On::Chosen), Some("It is not running"));
    s.dispatch(Command::SelectRunConfiguration("web".into()));
    stops(&mut s, On::Chosen, "web", &[]);
    assert_eq!(s.disabled(CommandId::StopLaunch), Some("Nothing is running"));
    // One stopped before its program even started ends too.
    s.dispatch(Command::Launch { name: "api".into(), debug: false });
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "its end", |s| s.running("api").is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn stop_from_a_key_means_the_focused_program_then_the_widgets_then_the_only_one() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("api", "exec sleep 30"), ("web", "exec sleep 30"), ("job", "exec sleep 30"), ("idle", "true")]);
    for name in ["api", "web", "job"] { start(&mut s, name) }
    assert!(!s.state().terminal().focused(), "the keys stay in the editor");
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the widget's program to end", |s| s.running("job").is_none());
    s.dispatch(Command::SelectRunConfiguration("idle".into()));
    let several = "Several programs are running: stop one in its tab, or in the run widget's list";
    assert_eq!(s.disabled(CommandId::StopLaunch), Some(several));
    s.dispatch(Command::StopLaunch(On::Focus));
    assert_eq!(s.state().messages.last().map(String::as_str), Some(several));
    // The keys in web's tab.
    let web = run_tabs(&s)[1].0;
    s.dispatch(Command::Terminal(T::Activate(web)));
    assert_eq!(s.disabled(CommandId::StopLaunch), None);
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the focused program to end", |s| s.running("web").is_none());
    assert_eq!(s.running("api"), Some(Running::Runs));
    // One left, which the list no longer has.
    s.dispatch(Command::Terminal(T::Focus(false)));
    configure(d.path(), &[("idle", "")]);
    s.reread_runs();
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the last to end", |s| s.disabled(CommandId::StopLaunch) == Some("Nothing is running"));
}

#[cfg(target_os = "linux")]
#[test]
fn the_run_widget_and_its_list_show_each_programs_state() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("api", "exec sleep 30"), ("web", "exec sleep 30")]);
    start(&mut s, "api");
    s.dispatch(Command::SelectRunConfiguration("web".into()));
    // Only the chosen one's program gives the widget its Stop.
    let widget = s.run_widget();
    assert_eq!((widget.name.as_deref(), widget.running), (Some("web"), None));
    assert_eq!(widget.buttons, [CommandId::RunSelectedConfiguration, CommandId::DebugSelectedConfiguration]);
    let row = |s: &Session, name: &str| s.state().navigation().unwrap().rows.iter().position(|r| r.label == name).unwrap();
    for scope in [crate::navigation::Scope::Run, crate::navigation::Scope::Configurations] {
        s.dispatch(Command::SearchEverywhere { scope, query: String::new() });
        let rows = &s.state().navigation().unwrap().rows;
        assert_eq!(rows[row(&s, "api")].running, Some(Running::Runs));
        assert!(rows[row(&s, "api")].detail.starts_with("running · "), "{:?}", rows[row(&s, "api")]);
        assert_eq!(rows[row(&s, "web")].running, None);
    }
    // Stop on its row; the open list follows.
    let revision = s.state().navigation().unwrap().revision;
    assert!(s.navigation_stop(revision, row(&s, "web")).is_none() && s.navigation_stop(revision + 1, row(&s, "api")).is_none());
    let stop = s.navigation_stop(revision, row(&s, "api")).expect("Stop on a running row");
    s.dispatch(stop);
    wait(&mut s, "the row without its state", |s| s.state().navigation().unwrap().rows.iter().all(|r| r.running.is_none() && !r.detail.contains("running")));
    s.dispatch(Command::CloseSearchEverywhere);
    start(&mut s, "web");
    let widget = s.run_widget();
    assert_eq!(widget.running, Some(Running::Runs));
    assert_eq!(widget.buttons, [CommandId::Relaunch, CommandId::DebugSelectedConfiguration, CommandId::StopLaunch]);
    for id in [CommandId::RunSelectedConfiguration, CommandId::DebugSelectedConfiguration] { assert_eq!(s.disabled(id), Some("It is already running")) }
    // Its keys: a shell keeps Rerun's, the Run window does not.
    s.dispatch(Command::Terminal(T::Show(crate::terminal::Panel::Shells)));
    assert!(!s.passes_terminal(CommandId::Relaunch));
    s.dispatch(Command::Terminal(T::Show(crate::terminal::Panel::Run)));
    assert!(s.passes_terminal(CommandId::Relaunch));
}

#[cfg(target_os = "linux")]
#[test]
fn rerun_stops_the_program_first_and_starts_it_once() {
    let d = tempfile::tempdir().unwrap();
    let starts = d.path().join("starts");
    let mut s = project_running(d.path(), &[("api", "echo x >> starts\nexec sleep 30"), ("web", "exec sleep 30")]);
    assert_eq!(s.disabled(CommandId::Relaunch), Some("Nothing was run yet"));
    start(&mut s, "api");
    wait(&mut s, "its first line", |_| lines(&starts).len() == 1);
    start(&mut s, "web");
    for _ in 0..2 { s.dispatch(Command::Relaunch(On::Named("api".into()))); }
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Restarting api…"));
    assert_eq!(s.running("api"), Some(Running::Runs), "until it runs again");
    wait(&mut s, "its second start", |s| lines(&starts).len() == 2 && run_tabs(s)[0].2);
    assert_eq!(run_tabs(&s).iter().map(|(_, label, running)| (label.as_str(), *running)).collect::<Vec<_>>(), [("api", true), ("web", true)]);
    assert_eq!(s.state().run_selected(), Some("web"), "the widget keeps its choice");
    // A tab closed while its program stops for a rerun: it does not come back.
    let api = run_tabs(&s)[0].0;
    s.dispatch(Command::Relaunch(On::Named("api".into())));
    s.dispatch(Command::Terminal(T::Activate(api)));
    s.dispatch(Command::Terminal(T::Close));
    wait(&mut s, "its end", |s| s.running("api").is_none());
    assert_eq!((lines(&starts).len(), run_tabs(&s).len()), (2, 1));
}

#[cfg(target_os = "linux")]
#[test]
fn rerun_runs_the_configuration_as_it_is_now() {
    let d = tempfile::tempdir().unwrap();
    let ran = d.path().join("ran");
    let mut s = project_running(d.path(), &[("api", "echo \"ran $*\" >> ran\nexec sleep 30")]);
    start(&mut s, "api");
    wait(&mut s, "its first line", |_| lines(&ran).len() == 1);
    configure(d.path(), &[("api", "args = [\"--new\"]")]);
    s.dispatch(Command::Relaunch(On::Tab));
    wait(&mut s, "its second line", |_| lines(&ran).len() == 2);
    configure(d.path(), &[("other", "")]);
    s.dispatch(Command::Relaunch(On::Focus));
    wait(&mut s, "its third line", |_| lines(&ran).len() == 3);
    assert_eq!(lines(&ran), ["ran ", "ran --new", "ran --new"]);
}

#[cfg(target_os = "linux")]
#[test]
fn another_folder_with_the_same_names_starts_its_own_programs() {
    let d = tempfile::tempdir().unwrap();
    let (one, two) = (d.path().join("one"), d.path().join("two"));
    let script = "echo x >> starts\nexec sleep 30";
    project_running(&two, &[("app", script)]);
    let mut s = project_running(&one, &[("app", script)]);
    start(&mut s, "app");
    s.dispatch(Command::OpenRoot(two.clone()));
    wait(&mut s, "the other folder's configurations", |s| s.state().runs.has("app"));
    assert_eq!(s.running("app"), None);
    assert_eq!(s.disabled_on(CommandId::Relaunch, &On::Tab), Some("It belongs to another folder: open that folder to run it again"));
    s.dispatch(Command::Launch { name: "app".into(), debug: false });
    wait(&mut s, "both to run", |s| lines(&two.join("starts")).len() == 1 && run_tabs(s).iter().filter(|t| t.2).count() == 2);
    assert_eq!(s.running("app"), Some(Running::Runs));
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "this folder's to end", |s| s.running("app").is_none());
    s.dispatch(Command::OpenRoot(one.clone()));
    wait(&mut s, "the first folder's configurations", |s| s.state().runs.has("app"));
    assert_eq!((s.running("app"), lines(&one.join("starts")).len()), (Some(Running::Runs), 1));
}

#[cfg(target_os = "linux")]
#[test]
fn a_rerun_still_waiting_does_not_go_on_in_another_folder() {
    let d = tempfile::tempdir().unwrap();
    let (one, two) = (d.path().join("one"), d.path().join("two"));
    let script = "echo x >> starts\ntrap '' HUP\nsleep 30";
    project_running(&two, &[("app", script)]);
    let mut s = project_running(&one, &[("app", script)]);
    start(&mut s, "app");
    wait(&mut s, "its start", |_| lines(&one.join("starts")).len() == 1);
    s.dispatch(Command::Relaunch(On::Tab));
    s.dispatch(Command::OpenRoot(two.clone()));
    wait(&mut s, "the end", |s| said(s).starts_with("app ended"));
    wait(&mut s, "the other folder's configurations", |s| s.state().runs.has("app"));
    assert_eq!((lines(&one.join("starts")).len(), lines(&two.join("starts")).len(), run_tabs(&s).iter().filter(|t| t.2).count()), (1, 0, 0));
}

#[cfg(target_os = "linux")]
#[test]
fn a_compound_run_again_while_its_programs_stop_starts_each_once() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let script = |name: &str| format!("echo x >> {name}.starts\ntrap '' HUP\nsleep 30");
    let (api, web) = (script("api"), script("web"));
    let mut s = project_running(&root, &[("api", &api), ("web", &web)]);
    add_compounds(&mut s, &root, &[("All", &["api", "web"])]);
    s.dispatch(Command::Launch { name: "All".into(), debug: false });
    let starts = || (lines(&root.join("api.starts")).len(), lines(&root.join("web.starts")).len());
    wait(&mut s, "both to run", |_| starts() == (1, 1));
    s.dispatch(Command::StopLaunch(On::Chosen));
    for _ in 0..2 {
        s.dispatch(Command::Relaunch(On::Chosen));
        assert_eq!(said(&s), "restarting api · restarting web");
    }
    wait(&mut s, "both to run again", |_| starts() == (2, 2));
    settle(&mut s, |s| run_tabs(s).iter().all(|t| t.2));
    assert_eq!(starts(), (2, 2));
}

#[cfg(target_os = "linux")]
#[test]
fn a_second_stop_ends_a_program_whose_debugger_does_not_answer() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let socket = start_debugged(&mut s, "A");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let _silent = listener.accept().unwrap();
    wait(&mut s, "the program and the connection", |s| run_tabs(s)[0].2 && s.state().debug().is_some_and(|d| d.debugger.console().any(|l| l.text == "Connected")));
    // Rerun waits for its end; Stop, pressed when nothing happens, ends it.
    s.dispatch(Command::Relaunch(On::Session));
    s.dispatch(Command::Relaunch(On::Session));
    assert!(run_tabs(&s)[0].2, "asking twice to run it again does not kill it");
    s.dispatch(Command::StopLaunch(On::Session));
    wait(&mut s, "its end", |s| s.running("A").is_none() && !run_tabs(s)[0].2);
}

#[cfg(target_os = "linux")]
pub(super) struct Adapter {
    pub(super) input: BufReader<std::os::unix::net::UnixStream>,
    pub(super) output: std::os::unix::net::UnixStream,
    pub(super) seq: i64,
}

#[cfg(target_os = "linux")]
impl Adapter {
    fn read(&mut self) -> Value {
        let mut stray = 0;
        match debug_core::wire::read_message(&mut self.input, &mut stray) {
            debug_core::wire::Read::Message(m) => m,
            other => panic!("adapter: {other:?}"),
        }
    }
    pub(super) fn send(&mut self, mut v: Value) {
        self.seq += 1;
        v["seq"] = json!(self.seq);
        debug_core::wire::write_message(&mut self.output, &v).unwrap();
    }
    pub(super) fn reply(&mut self, request: &Value, body: Value) {
        self.send(json!({"type": "response", "request_seq": request["seq"], "command": request["command"], "success": true, "body": body}));
    }
    /// Read a request, check its command, answer it.
    fn expect(&mut self, command: &str, body: Value) -> Value {
        let r = self.read();
        assert_eq!(r["command"], command, "{r}");
        self.reply(&r, body);
        r
    }
    fn stop_at(&mut self, file: &Path, line: u32, reason: &str) {
        self.send(json!({"type": "event", "event": "stopped", "body": {"reason": reason, "threadId": 1, "allThreadsStopped": true}}));
        self.expect("threads", json!({"threads": [{"id": 1, "name": "#1 main"}]}));
        self.expect("stackTrace", json!({"stackFrames": [{"id": 1, "name": "<main>", "line": line, "source": {"path": file}}], "totalFrames": 1}));
        self.expect("scopes", json!({"scopes": [{"name": "Local variables", "variablesReference": 7}]}));
        self.expect("variables", json!({"variables": [{"name": "a", "value": "1", "type": "Integer", "variablesReference": 0}]}));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn debug_connects_stops_at_a_breakpoint_opens_its_line_and_steps_evaluates_and_stops() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg(&root);
    let file = root.join("app/x.rb");
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    open_file(&mut s, &root.join(crate::run_config::FILE));

    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let tab = s.state().terminal().active().unwrap();
    assert_eq!(tab.label(), "Debug App");
    let args: Vec<String> = tab.program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let socket = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).expect("a socket path"));
    assert_eq!(args[args.len() - 1], root.join("bin/app").to_string_lossy());
    assert_eq!(s.state().results().map(|r| r.results_kind()), Some(ResultsKind::Debug), "the debug view shows at once");

    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let script_file = file.clone();
    let adapter = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut a = Adapter { input: BufReader::new(stream.try_clone().unwrap()), output: stream, seq: 0 };
        let init = a.read();
        assert_eq!((init["command"].as_str(), init["arguments"]["clientID"].as_str()), (Some("initialize"), Some("lenz")));
        a.reply(&init, json!({"exceptionBreakpointFilters": [{"filter": "any", "label": "rescue any exception"}]}));
        a.send(json!({"type": "event", "event": "initialized"}));
        a.expect("launch", Value::Null);
        let bp = a.expect("setBreakpoints", json!({"breakpoints": [{"id": 1, "verified": true, "line": 2}]}));
        assert_eq!((bp["arguments"]["source"]["path"].as_str(), &bp["arguments"]["breakpoints"]), (script_file.to_str(), &json!([{"line": 2}])));
        a.expect("setExceptionBreakpoints", Value::Null);
        a.expect("configurationDone", Value::Null);
        a.stop_at(&script_file, 2, "breakpoint");
        // Step Over, then stopped on line 3.
        a.expect("next", Value::Null);
        a.stop_at(&script_file, 3, "step");
        let e = a.expect("evaluate", json!({"result": "2", "variablesReference": 0}));
        assert_eq!((e["arguments"]["expression"].as_str(), e["arguments"]["context"].as_str(), e["arguments"]["frameId"].as_i64()), (Some("a + 1"), Some("repl"), Some(1)));
        // The evaluation may have changed variables: they are asked again.
        a.expect("variables", json!({"variables": [{"name": "a", "value": "1", "type": "Integer", "variablesReference": 0}]}));
        let stop = a.expect("disconnect", Value::Null);
        assert_eq!(stop["arguments"]["terminateDebuggee"], true);
        a.send(json!({"type": "event", "event": "terminated"}));
    });

    let at_line = |s: &Session, line: usize| s.state().active().is_some_and(|t| t.source == file) && s.caret_line(s.state().active().unwrap()) == Some(line);
    wait(&mut s, "the stop at line 2", |s| at_line(s, 1) && s.state().debug().is_some_and(|d| d.debugger.variable_rows().iter().any(|r| r.name == "a")));
    let tab = s.state().active().unwrap().id();
    assert_eq!(s.state().debug_marks(tab, 0..10), [(1, DebugMark::Execution { on_breakpoint: true })]);
    assert!(s.state().debug_mark_tooltip(tab, 1).unwrap().starts_with("Stopped here (breakpoint)"));
    let texts = result_texts(&s);
    assert_eq!(texts, ["Thread #1 main", "➤ <main>   x.rb:2"], "the thread, then its whole stack, each frame's method before its place");
    assert_eq!(s.state().debug_hit_detail(1), Some("➤ <main>".len()), "the place is the dimmed detail");
    assert_eq!(s.state().debug_headline(), Some(("Paused at a breakpoint".to_owned(), "<main> · x.rb:2".to_owned())));
    let pane = s.state().debug_pane();
    assert!(pane.iter().any(|r| matches!(r, crate::session::PaneRow::Variable { name, value, source: crate::session::VarSource::Scope, .. } if name == "a" && value == "1")), "{pane:?}");
    let controls: Vec<&str> = s.results_controls().iter().map(|(_, l)| *l).collect();
    // The whole toolbar, as RubyMine's: what cannot run now is dimmed, not left out.
    assert_eq!(controls, ["Rerun", "Stop", "Resume", "Pause", "Step Over", "Step Into", "Step Out", "Evaluate…", "Watch…", "Breakpoints", "Mute Breakpoints", "Hide", "×"]);
    assert_eq!(s.disabled(CommandId::Pause), Some("Nothing is running in the debugger"), "Pause dims while stopped");

    s.dispatch(Command::Debug(DebugCommand::Step(debug_core::Step::Over)));
    assert_eq!(s.disabled(CommandId::StepOver), Some("The program is not stopped in the debugger"));
    wait(&mut s, "the step to line 3", |s| at_line(s, 2) && s.state().debug().is_some_and(|d| d.debugger.variable_rows().iter().any(|r| r.name == "a")));
    assert_eq!(s.state().debug_marks(tab, 0..10), [(1, DebugMark::Breakpoint { verified: Some(true), conditional: false, enabled: true, muted: false }), (2, DebugMark::Execution { on_breakpoint: false })]);

    s.dispatch(Command::Debug(DebugCommand::Evaluate("a + 1".into())));
    s.dispatch(Command::Debug(DebugCommand::Tab(crate::session::DebugTab::Console)));
    let console = |s: &Session| s.state().debug_pane().into_iter().filter_map(|r| match r { crate::session::PaneRow::Console { text, .. } => Some(text), _ => None }).collect::<Vec<_>>();
    settle(&mut s, |s| console(s).contains(&"2".to_owned()));
    assert!(console(&s).contains(&"a + 1".to_owned()));
    assert!(s.state().messages.iter().any(|m| m == "a + 1 = 2"), "the answer is said where it shows: {:?}", s.state().messages);

    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    adapter.join().unwrap();
    // The stand-in rdbg does not end its program as the real one does: Stop again stops its tab.
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
    assert!(s.state().debug_marks(tab, 0..10).iter().all(|(_, m)| matches!(m, DebugMark::Breakpoint { .. })));
}

#[test]
fn conditions_logpoints_and_disabling_change_the_caret_lines_breakpoint_and_the_view_lists_them() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let file = d.path().join("app/x.rb");
    caret_to(&mut s, 2);
    assert_eq!(s.disabled(CommandId::ToggleBreakpointEnabled), Some("There is no breakpoint on the caret's line"));
    assert_eq!(s.disabled(CommandId::EditBreakpointCondition), None);
    assert_eq!(s.key_hint(CommandId::EditBreakpointCondition).as_deref(), Some("Ctrl+Shift+F8"));

    // A condition typed in its chooser adds the breakpoint with it.
    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Condition, query: "c > 2".into() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let n = s.state().navigation().unwrap();
    assert_eq!(n.rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["c > 2"]);
    let Some(crate::navigation::Chosen::Command(c)) = s.navigation_choice(n.revision, 0) else { panic!("no row") };
    s.dispatch(c);
    assert_eq!(marks(&s), [(2, '◆')]);
    assert_eq!(s.state().breakpoints().at(&file, 2).unwrap().condition.as_deref(), Some("c > 2"));
    let tab = s.state().active().unwrap().id();
    assert!(s.state().debug_mark_tooltip(tab, 2).unwrap().starts_with("Breakpoint when c > 2"));

    // Opened again, it offers the current condition and a row that removes it.
    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Condition, query: String::new() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let labels: Vec<String> = s.state().navigation().unwrap().rows.iter().map(|r| r.label.clone()).collect();
    assert_eq!(labels, ["c > 2", "No condition: always stop"]);
    s.dispatch(Command::SetBreakpointCondition(None));
    assert_eq!(marks(&s), [(2, '●')]);

    s.dispatch(Command::SetLogpoint(Some("c={c}".into())));
    assert_eq!(s.state().breakpoints().at(&file, 2).unwrap().spec().log_message.as_deref(), Some("c={c}"));
    s.dispatch(Command::ToggleBreakpointEnabled);
    assert_eq!(marks(&s), [(2, '○')]);
    assert!(s.state().breakpoints().specs(&file).is_empty(), "a disabled breakpoint is not sent");

    // Show Debugger lists the breakpoints without a debug session; Enter on one opens its line.
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    assert_eq!(s.disabled(CommandId::ShowDebugger), None);
    s.dispatch(Command::Debug(DebugCommand::Show));
    let texts = result_texts(&s);
    assert_eq!(texts, ["Breakpoints", "●", "○ logs “c={c}” (disabled)"]);
    assert_eq!(s.state().results().unwrap().location(2).as_deref(), Some("app/x.rb:3"));
    caret_to(&mut s, 1);
    s.dispatch(Command::OpenResult(2));
    settle(&mut s, |s| s.caret_line(s.state().active().unwrap()) == Some(2));
}

#[test]
fn breakpoints_are_saved_for_the_project_and_restored_when_it_opens_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let mut s = project_with(&root, &[("app/x.rb", SCRIPT)], "app/x.rb");
    wait(&mut s, "the breakpoints file", |s| s.launches.file.is_some());
    caret_to(&mut s, 2);
    s.dispatch(Command::SetBreakpointCondition(Some("c > 2".into())));
    let file = s.launches.file.clone().unwrap();
    wait(&mut s, "the save", |_| std::fs::read_to_string(&file).is_ok_and(|t| t.contains("c > 2")));
    drop(s);
    // The file changed while Lenz was closed: two lines above the breakpoint's.
    std::fs::write(root.join("app/x.rb"), format!("# one\n# two\n{SCRIPT}")).unwrap();
    // The same private state as before (project_with keeps it in the project folder).
    let mut s = session(&root);
    s.dispatch(Command::OpenRoot(root.clone()));
    wait(&mut s, "the restore", |s| !s.state().breakpoints().is_empty());
    let b = &s.state().breakpoints().all()[0];
    assert_eq!((b.mark.source.as_ref(), b.condition.as_deref()), (root.join("app/x.rb").as_path(), Some("c > 2")));
    open_file(&mut s, &root.join("app/x.rb"));
    assert_eq!(marks(&s), [(4, '◆')], "found again by its line's text");
}

/// A stand-in debug gem that answers every request by its command, records them, and stops where it is told.
/// Whether something is there to read within 20 ms, also the end. Only this wait is cut short: a message that is being read
/// may come in pieces.
#[cfg(target_os = "linux")]
pub(super) fn spoken(input: &mut BufReader<std::os::unix::net::UnixStream>) -> bool {
    input.get_ref().set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let there = !input.fill_buf().is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock);
    input.get_ref().set_read_timeout(None).unwrap();
    there
}

#[cfg(target_os = "linux")]
pub(super) struct AutoAdapter {
    requests: Arc<std::sync::Mutex<Vec<Value>>>,
    pub(super) stops: std::sync::mpsc::Sender<u32>,
}

#[cfg(target_os = "linux")]
impl AutoAdapter {
    /// `verified`: whether it sets the breakpoints it is given.
    pub(super) fn serve(socket: PathBuf, file: PathBuf, verified: bool) -> Self {
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (stops, told) = std::sync::mpsc::channel::<u32>();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let seen = requests.clone();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut a = Adapter { input: BufReader::new(stream.try_clone().unwrap()), output: stream, seq: 0 };
            let mut line = 1u32;
            loop {
                if let Ok(at) = told.try_recv() {
                    line = at;
                    a.send(json!({"type": "event", "event": "stopped", "body": {"reason": "breakpoint", "threadId": 1}}));
                }
                if !spoken(&mut a.input) { continue }
                let r = match debug_core::wire::read_message(&mut a.input, &mut 0) {
                    debug_core::wire::Read::Message(m) => m,
                    debug_core::wire::Read::Malformed => continue,
                    debug_core::wire::Read::End => return,
                };
                seen.lock().unwrap().push(r.clone());
                let body = match r["command"].as_str().unwrap() {
                    "initialize" => { a.reply(&r, json!({})); a.send(json!({"type": "event", "event": "initialized"})); continue }
                    "threads" => json!({"threads": [{"id": 1, "name": "main"}, {"id": 2, "name": "worker"}]}),
                    // Thread 2 waits in `worker` on line 4.
                    "stackTrace" if r["arguments"]["threadId"] == 2 => json!({"stackFrames": [{"id": 20, "name": "worker", "line": 4, "source": {"path": file}}], "totalFrames": 1}),
                    "stackTrace" => json!({"stackFrames": [{"id": 1, "name": "<main>", "line": line, "source": {"path": file}}], "totalFrames": 1}),
                    "scopes" => json!({"scopes": [{"name": "Local variables", "variablesReference": 7}]}),
                    "variables" => json!({"variables": [{"name": "a", "value": "1", "type": "Integer", "variablesReference": 0}]}),
                    "setBreakpoints" => json!({"breakpoints": r["arguments"]["breakpoints"].as_array().unwrap().iter().map(|b| json!({"verified": verified, "line": b["line"]})).collect::<Vec<_>>()}),
                    "evaluate" => json!({"result": format!("#<{}>", r["arguments"]["expression"].as_str().unwrap()), "type": "Object", "variablesReference": if r["arguments"]["expression"].as_str().unwrap().starts_with("user") { 7 } else { 0 }}),
                    "disconnect" => { a.reply(&r, Value::Null); a.send(json!({"type": "event", "event": "terminated"})); return }
                    _ => Value::Null,
                };
                a.reply(&r, body);
            }
        });
        Self { requests, stops }
    }

    pub(super) fn commands(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|r| r["command"].as_str().unwrap().to_owned()).collect()
    }

    pub(super) fn breakpoint_lines(&self) -> Vec<Vec<u64>> {
        self.requests.lock().unwrap().iter().filter(|r| r["command"] == "setBreakpoints")
            .map(|r| r["arguments"]["breakpoints"].as_array().unwrap().iter().map(|b| b["line"].as_u64().unwrap()).collect()).collect()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn run_to_cursor_continues_to_the_caret_line_and_lifts_its_breakpoint_at_the_next_stop() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg(&root);
    let file = root.join("app/x.rb");
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let socket = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap());
    let adapter = AutoAdapter::serve(socket, file.clone(), true);
    wait(&mut s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    assert_eq!(s.disabled(CommandId::RunToCursor), Some("The program is not stopped in the debugger"));
    adapter.stops.send(2).unwrap();
    let at_line = |s: &Session, line: usize| s.state().active().is_some_and(|t| t.source == file) && s.caret_line(s.state().active().unwrap()) == Some(line);
    wait(&mut s, "the stop at line 2", |s| at_line(s, 1) && s.state().debug().is_some_and(|d| !d.debugger.variable_rows().is_empty()));
    caret_to(&mut s, 3);
    s.dispatch(Command::Debug(DebugCommand::RunToCursor));
    wait(&mut s, "the continue", |_| adapter.commands().iter().any(|c| c == "continue"));
    assert_eq!(adapter.breakpoint_lines().last(), Some(&vec![2, 4]), "the caret's line joins the file's breakpoints");
    adapter.stops.send(4).unwrap();
    wait(&mut s, "the stop at line 4", |s| at_line(s, 3));
    wait(&mut s, "the breakpoint lifted", |_| adapter.breakpoint_lines().last() == Some(&vec![2]));
    assert_eq!(s.state().breakpoints().all().len(), 1, "the user's breakpoints are unchanged");
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[test]
fn a_stop_shows_the_values_each_line_above_it_names() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", "a = 1\nb = 2\nab = a + b\nputs a\n")], "app/x.rb");
    let file = d.path().join("app/x.rb");
    let tab = s.state().active().unwrap().id();
    assert!(!s.state().has_inline_debug(tab));
    s.debug_stop_for_tests(&file, 3);
    let tab = s.state().active().unwrap().id();
    assert!(s.state().has_inline_debug(tab));
    let values: Vec<Option<String>> = (0..4).map(|l| s.state().inline_debug_values(tab, l)).collect();
    // `a` alone, not inside `ab`; nothing past the stop (line 3, 0-based 2).
    assert_eq!(values, [Some("a = 1".into()), None, Some("a = 1".into()), None]);
}

#[test]
fn remove_watch_removes_the_watch_selected_in_the_debug_view() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let file = d.path().join("app/x.rb");
    s.debug_stop_for_tests(&file, 2);
    // Its rows as parts: the threads' line, then the frame that stopped.
    let rows: Vec<_> = (0..2).filter_map(|i| s.state().debug_list_row(i)).collect();
    assert!(matches!(&rows[..], [crate::session::DebugListRow::Threads { name, detail, open: false }, crate::session::DebugListRow::Frame { name: frame, current: true, .. }] if name == "#1 main" && detail.is_empty() && frame == "<main>"), "{rows:?}");
    s.dispatch(Command::Debug(DebugCommand::AddWatch("a * 2".into())));
    s.dispatch(Command::Debug(DebugCommand::AddWatch("b".into())));
    assert_eq!(s.disabled(CommandId::RemoveWatch), Some("Select a watch in the debug view"));
    let row = s.state().debug_pane().iter().position(|r| matches!(r, crate::session::PaneRow::Variable { name, source: crate::session::VarSource::Watch(_), .. } if name == "b")).expect("the watch's row");
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(row)));
    assert_eq!(s.disabled(CommandId::RemoveWatch), None);
    let crate::actions::CatalogAction::Command(c) = s.action(CommandId::RemoveWatch) else { panic!("no command") };
    s.dispatch(c);
    let watches: Vec<String> = s.state().debug().unwrap().debugger.watches().iter().map(|w| w.expression.clone()).collect();
    assert_eq!(watches, ["a * 2"]);
}

#[test]
fn a_hit_count_is_explained_refused_when_wrong_and_sent_with_the_breakpoint() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let file = d.path().join("app/x.rb");
    caret_to(&mut s, 1);
    assert_eq!(s.action(CommandId::SetHitCount), crate::actions::CatalogAction::Interface(crate::actions::InterfaceAction::Choose(crate::navigation::Scope::HitCount)));
    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::HitCount, query: ">= 3".into() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let n = s.state().navigation().unwrap();
    assert_eq!((n.rows[0].label.as_str(), n.rows[0].detail.as_str(), n.rows[0].disabled), (">= 3", "Stop from the 3rd hit on", None));
    let Some(crate::navigation::Chosen::Command(c)) = s.navigation_choice(n.revision, 0) else { panic!("no row") };
    s.dispatch(c);
    assert_eq!(s.state().breakpoints().at(&file, 1).unwrap().spec().hit_condition.as_deref(), Some(">= 3"));
    assert_eq!(marks(&s), [(1, '◆')]);
    let tab = s.state().active().unwrap().id();
    assert_eq!(s.state().debug_mark_tooltip(tab, 1).as_deref(), Some("Breakpoint (stop from the 3rd hit on); click to remove"));

    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::HitCount, query: "lots".into() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    assert_eq!(s.state().navigation().unwrap().rows[0].disabled, Some("Not a hit count"));
    s.dispatch(Command::SetBreakpointHitCount(Some("lots".into())));
    assert!(s.state().messages.iter().any(|m| m.starts_with("A hit count is a number")));
    assert_eq!(s.state().breakpoints().at(&file, 1).unwrap().hit_condition.as_deref(), Some(">= 3"), "unchanged");
    s.dispatch(Command::SetBreakpointHitCount(None));
    assert_eq!(marks(&s), [(1, '●')]);
}

#[cfg(target_os = "linux")]
#[test]
fn another_thread_is_chosen_from_the_debug_view_and_shows_its_frames_and_line() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg(&root);
    let file = root.join("app/x.rb");
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let socket = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap());
    let adapter = AutoAdapter::serve(socket, file.clone(), true);
    wait(&mut s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    assert_eq!(s.disabled(CommandId::SelectThread), Some("The program is not stopped in the debugger"));
    adapter.stops.send(2).unwrap();
    wait(&mut s, "the stop", |s| s.state().debug().is_some_and(|d| d.debugger.threads().len() == 2 && !d.debugger.frames().is_empty()));
    assert_eq!(s.disabled(CommandId::SelectThread), None);
    let texts = result_texts(&s);
    assert_eq!(texts[0], "Thread main   ▸ 2 threads: choose another", "{texts:?}");
    s.dispatch(Command::OpenResult(0));
    let texts = result_texts(&s);
    assert_eq!(texts[..2], ["Thread main   ▾ 2 threads".to_owned(), "    worker".to_owned()], "the others open below it");
    s.dispatch(Command::OpenResult(1));
    wait(&mut s, "the worker's frame", |s| s.state().debug().is_some_and(|d| d.debugger.selected_frame().is_some_and(|f| f.name == "worker")));
    wait(&mut s, "its line", |s| s.caret_line(s.state().active().unwrap()) == Some(3));
    assert!(result_texts(&s).iter().any(|t| t.starts_with("➤ worker")), "{:?}", result_texts(&s));
    // Steps now act on the worker.
    s.dispatch(Command::Debug(DebugCommand::Step(debug_core::Step::Over)));
    wait(&mut s, "the step", |_| adapter.commands().iter().any(|c| c == "next"));
    let next = adapter.requests.lock().unwrap().iter().rev().find(|r| r["command"] == "next").cloned().unwrap();
    assert_eq!(next["arguments"]["threadId"], 2);
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[cfg(target_os = "linux")]
#[test]
fn values_show_on_hover_inline_and_on_the_caret_line_and_the_option_hides_them() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg_and(&root, "a = 1\n@user = a\nputs @user\nb = 2 # a\nputs a, @user, \"a\", :a, x.a\n");
    let file = root.join("app/x.rb");
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let socket = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap());
    let adapter = AutoAdapter::serve(socket, file.clone(), true);
    wait(&mut s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    let tab = s.state().active().unwrap().id();
    adapter.stops.send(2).unwrap();
    wait(&mut s, "the stop's locals", |s| s.state().debug().is_some_and(|d| d.debugger.local("a").is_some()) && s.state().active().is_some_and(|t| t.source == file));
    let tab = s.state().active().map_or(tab, |t| t.id());
    // Instance variables near the execution point are read quietly, nothing said in the console.
    wait(&mut s, "@user's value", |s| s.state().debug().is_some_and(|d| d.debugger.peek("@user") == debug_core::Peek::Value("#<@user>")));
    assert!(s.state().debug().unwrap().debugger.console().all(|l| !l.text.contains("@user")));
    assert_eq!(s.state().inline_debug_values(tab, 0).as_deref(), Some("a = 1"));
    assert_eq!(s.state().inline_debug_values(tab, 1).as_deref(), Some("@user = #<@user>  a = 1"));
    assert_eq!(s.state().inline_debug_values(tab, 3), None, "past the execution point, and `a` in a comment");

    // The caret's line shows its values anywhere in the frame's file; strings, symbols and calls are not names.
    caret_to(&mut s, 4);
    assert_eq!(s.state().inline_debug_values(tab, 4).as_deref(), Some("a = 1  @user = #<@user>"));

    // Hovering a local answers at once; an instance variable once read; a method call is the language server's.
    s.state().hover_asks().then_some(()).expect("hover asks while stopped");
    let line4 = s.state().current_source().unwrap().line_range(4).unwrap().start;
    // Quick Documentation is available on a variable, also without a language server.
    s.dispatch(Command::Select(Selection { anchor: line4 + 9, head: line4 + 9 }));
    assert_eq!(s.disabled(CommandId::Documentation), None);
    s.dispatch(Command::Documentation);
    wait(&mut s, "@user by Quick Documentation", |s| s.state().documentation().is_some_and(|d| d.debug && d.trigger == crate::session::DocTrigger::Caret));
    s.dispatch(Command::CloseDocumentation);
    s.dispatch(Command::DocumentationAt { tab, offset: line4 + 5 });
    let doc = s.state().documentation().expect("a's value");
    assert!(doc.debug && doc.at == (line4 + 5..line4 + 6));
    s.dispatch(Command::DocumentationAt { tab, offset: line4 + 9 });
    wait(&mut s, "@user's popup", |s| s.state().documentation().is_some_and(|d| d.debug && d.at.contains(&(line4 + 9))));
    s.dispatch(Command::CloseDocumentation);
    s.dispatch(Command::DocumentationAt { tab, offset: line4 + 1 });
    assert!(s.state().documentation().is_none_or(|d| !d.debug), "puts is a method");

    // Show Values Inline off hides them; on again shows them.
    assert_eq!(s.state().setting(CommandId::InlineValues), Some(true));
    let crate::actions::CatalogAction::Command(c) = s.action(CommandId::InlineValues) else { panic!("no command") };
    s.dispatch(c);
    assert_eq!(s.state().setting(CommandId::InlineValues), Some(false));
    assert_eq!(s.state().inline_debug_values(tab, 1), None);
    s.dispatch(Command::SetInlineValues(true));
    assert!(s.state().inline_debug_values(tab, 1).is_some());

    // A step runs the program: the popup closes and the values go until the next stop.
    s.dispatch(Command::DocumentationAt { tab, offset: line4 + 5 });
    assert!(s.state().documentation().is_some());
    s.dispatch(Command::Debug(DebugCommand::Step(debug_core::Step::Over)));
    wait(&mut s, "the step", |_| adapter.commands().iter().any(|c| c == "next"));
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    assert!(s.state().documentation().is_none());
    assert_eq!(s.state().inline_debug_values(tab, 1), None);
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[test]
fn ruby_names_are_the_names_a_line_reads() {
    fn names(t: &str) -> Vec<&str> { (crate::run_config::ruby::RDBG.names)(t).into_iter().map(|(_, n)| n).collect() }
    assert_eq!(names("total = @items.sum(&:price) + $tax + @@rate"), ["total", "@items", "$tax", "@@rate"]);
    assert_eq!(names("render json: user, status: :ok # user again"), ["render", "user"]);
    assert_eq!(names("puts \"#{name}: 'quoted'\", 'name', User::Admin, valid?(x)"), ["puts", "name", "x"]);
    assert_eq!(names("é = 0x1f; café"), ["é", "café"]);
}

pub(super) fn dialog(s: &Session) -> &crate::session::RunDialog {
    s.state().run_dialog().expect("the dialog is open")
}

/// The configurations in the dialog's tree; what the projects run on is `run_tools`'.
pub(super) fn tree(s: &Session) -> Vec<(u16, String)> {
    dialog(s).tree().into_iter().take_while(|r| r.label != "Tools").map(|r| (r.depth, r.label)).collect()
}

pub(super) fn field(s: &Session, id: &'static str) -> crate::session::FieldView {
    dialog(s).fields().into_iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id:?} field"))
}

fn select(s: &mut Session, name: &str) {
    let i = dialog(s).tree().into_iter().find(|r| r.label == name).and_then(|r| r.entry).unwrap_or_else(|| panic!("no {name}"));
    s.dispatch(Command::RunDialog(DialogCommand::Select(i)));
}

#[test]
fn the_run_configurations_dialog_edits_adds_copies_and_removes_them_and_applies_once() {
    use crate::run_config::ruby;
    use crate::session::{DialogButton, FieldInput};
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join(crate::run_config::FILE);
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::write(&file, "# our runs\n[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n\n[[configuration]]\nname = \"Web\"\nkind = \"rails-server\"\nport = 3001\n").unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let crate::actions::CatalogAction::Command(open) = s.action(CommandId::EditRunConfigurations) else { panic!("a command") };
    s.dispatch(open);
    // By kind, as RubyMine's tree: the kinds with configurations, then theirs.
    assert_eq!(tree(&s), [(0, "Rails".into()), (1, "Web".into()), (0, "Rake".into()), (1, "Seed".into())]);
    select(&mut s, "Web");
    let labels: Vec<&str> = dialog(&s).fields().iter().map(|f| f.label).collect::<Vec<_>>().into_iter().collect();
    assert_eq!(labels, ["Name", "IP address", "Port", "Server arguments", "Environment", "Environment variables", "Ruby arguments", "Working directory"]);
    assert_eq!(field(&s, "port").value, "3001");
    assert!(matches!(field(&s, "environment").input, FieldInput::Choice(_)));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Nothing changed"));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("host", "127.0.0.1".into())));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("port", "99999".into())));
    assert_eq!(field(&s, "port").error, Some("A port is a number up to 65535"));
    assert!(dialog(&s).disabled(DialogButton::Ok).unwrap().contains("A port is a number"));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("port", "3443".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Cycle("environment", true)));
    assert_eq!(field(&s, "environment").value, "development");
    s.dispatch(Command::RunDialog(DialogCommand::Cycle("environment", false)));
    assert_eq!(field(&s, "environment").value, "production");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("args", "--pid 'tmp/my pid'".into())));
    assert_eq!(dialog(&s).command_line().as_deref(), Some("bin/rails server -b 127.0.0.1 -p 3443 -e production --pid 'tmp/my pid'"));
    assert!(dialog(&s).tree().iter().any(|r| r.label == "Web" && r.changed));
    // Add, copy, remove: nothing written until Apply.
    s.dispatch(Command::RunDialog(DialogCommand::Add { kind: &ruby::RSPEC, folder: None }));
    assert_eq!(field(&s, "name").value, "Unnamed");
    assert_eq!(field(&s, "path").label, "Spec file or folder");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "Models".into())));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("path", "spec/models".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Copy));
    assert_eq!(field(&s, "name").value, "Models (copy)");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "Models".into())));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Two configurations are named “Models”"));
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    select(&mut s, "Seed");
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    assert_eq!(std::fs::read_to_string(&file).unwrap().matches("[[configuration]]").count(), 2, "not written yet");
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Apply)));
    assert_eq!(dialog(&s).error, None);
    assert!(s.state().run_dialog().is_some(), "Apply keeps it open");
    let list = crate::run_config::read(d.path()).unwrap().configurations;
    assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Web", "Models"]);
    assert_eq!((list[0].text("host"), list[0].number("port"), list[0].text("environment")), (Some("127.0.0.1"), Some(3443), Some("production")));
    assert_eq!((list[1].kind, list[1].text("path")), (&ruby::RSPEC, Some("spec/models")));
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# our runs\n"));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Nothing changed"));
    // A rename replaces its own table; Cancel drops what is not applied; OK closes.
    select(&mut s, "Web");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "Web on 3443".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    assert!(s.state().run_dialog().is_none());
    assert_eq!(crate::run_config::read(d.path()).unwrap().configurations.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Web on 3443", "Models"]);
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("Models".into()))));
    assert_eq!(field(&s, "name").value, "Models");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "Gone".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Cancel)));
    assert!(s.state().run_dialog().is_none());
    assert!(!std::fs::read_to_string(&file).unwrap().contains("Gone"));
    // Unsaved changes in the file's tab are not written over.
    s.dispatch(Command::OpenRunConfigurationFile);
    settle(&mut s, |s| s.state().current_source().is_some_and(|d| d.source() == file));
    s.enable_text_input_for_test();
    s.dispatch(Command::InsertText { text: "# mine\n".into(), kind: crate::text::EditKind::Paste });
    let before = std::fs::read_to_string(&file).unwrap();
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    s.dispatch(Command::RunDialog(DialogCommand::Add { kind: &ruby::RAKE, folder: None }));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("task", "db:reset".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    assert!(dialog(&s).error.as_deref().is_some_and(|e| e.contains("unsaved changes")), "{:?}", dialog(&s).error);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

/// Two entries this Lenz cannot use, around one it can.
const PARTLY_BROKEN: &str = "[[configuration]]\nname = \"API\"\nkind = \"zig\"\npackage = \"./cmd/api\"  # theirs\n\n[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n\n[[configuration]]\nname = \"Typo\"\nkind = \"rake\"\ntaks = \"x\"\n";

#[test]
fn a_configuration_lenz_cannot_use_says_why_where_it_is_listed_run_and_chosen() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join(crate::run_config::FILE);
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::write(&file, PARTLY_BROKEN).unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    wait(&mut s, "the names", |s| s.state().run_selected().is_some());
    assert_eq!(s.state().run_selected(), Some("Seed"), "one that can run is chosen first");
    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Run, query: String::new() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending));
    let rows: Vec<_> = s.state().navigation().unwrap().rows.iter().map(|r| (r.label.clone(), r.detail.clone(), r.disabled)).collect();
    let fix = Some("Fix it in .lenz/run.toml first");
    assert_eq!(rows, [("Seed".into(), "rake db:seed".into(), None), ("Ruby: app/x.rb".into(), "ruby app/x.rb".into(), None), ("API".into(), "Lenz does not know the kind “zig”".into(), fix), ("Typo".into(), "“taks” is not a field of Rake task".into(), fix)]);
    s.dispatch(Command::Launch { name: "API".into(), debug: false });
    assert_eq!(s.state().messages.iter().last().unwrap(), "“API” cannot run: Lenz does not know the kind “zig”");
    // The chosen one becomes unreadable (a newer Lenz wrote it): Run says why.
    std::fs::write(&file, PARTLY_BROKEN.replace("kind = \"rake\"\ntask", "kind = \"deno\"\ntask")).unwrap();
    s.dispatch(Command::LaunchSelected { debug: false });
    assert_eq!(s.state().messages.iter().last().unwrap(), "“Seed” cannot run: Lenz does not know the kind “deno”");
}

#[test]
fn the_dialog_lists_a_configuration_lenz_cannot_use_and_can_only_remove_it() {
    use crate::session::DialogButton;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join(crate::run_config::FILE);
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::write(&file, PARTLY_BROKEN).unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    assert_eq!(tree(&s), [(0, "Rake".into()), (1, "Seed".into()), (0, "Not understood".into()), (1, "API".into()), (1, "Typo".into())]);
    assert!(dialog(&s).tree().iter().skip(2).take(3).all(|r| r.broken && r.kind.is_none()));
    select(&mut s, "API");
    let why = "Lenz does not know the kind “zig”";
    assert_eq!((dialog(&s).fields().len(), dialog(&s).broken(), dialog(&s).kind()), (0, Some(why), None));
    for b in [DialogButton::Run, DialogButton::Debug] { assert_eq!(dialog(&s).disabled(b).as_deref(), Some(why)) }
    assert_eq!(dialog(&s).disabled(DialogButton::Ok), None, "the others can still be written");
    s.dispatch(Command::RunDialog(DialogCommand::Copy));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "Mine".into())));
    assert!(!dialog(&s).changed());
    assert_eq!(tree(&s).len(), 5);
    // Its name is taken; other changes apply beside it.
    select(&mut s, "Seed");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "API".into())));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Two configurations are named “API”"));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "Seed".into())));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("task", "db:reset".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Apply)));
    assert_eq!(dialog(&s).error, None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), PARTLY_BROKEN.replace("db:seed", "db:reset"));
    select(&mut s, "API");
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Apply)));
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(!after.contains("API") && after.contains("taks = \"x\""), "{after}");
}

/// An executable `bin/rails` in `dir` of `root`, with a Gemfile.
#[cfg(unix)]
fn rails_in(root: &Path, dir: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root.join(dir).join("bin")).unwrap();
    std::fs::write(root.join(dir).join("Gemfile"), "gem \"rails\"\n").unwrap();
    std::fs::write(root.join(dir).join("bin/rails"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(root.join(dir).join("bin/rails"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(super) fn choices(s: &mut Session, scope: crate::navigation::Scope) -> Vec<crate::navigation::Row> {
    s.dispatch(Command::SearchEverywhere { scope, query: String::new() });
    settle(s, |s| s.state().navigation().is_some_and(|n| !n.pending));
    s.state().navigation().unwrap().rows.clone()
}

#[cfg(unix)]
#[test]
fn a_subprojects_configurations_are_found_kept_when_changed_and_go_with_its_folder() {
    use crate::session::DialogButton;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    rails_in(&root, "backend");
    let mut s = project_with(&root, &[("web/a.rb", SCRIPT)], "web/a.rb");
    wait(&mut s, "the subproject", |s| s.state().run_selected().is_some());
    assert_eq!(s.state().run_selected(), Some("backend: Rails server"));
    let names = |s: &mut Session| choices(s, crate::navigation::Scope::Configurations).into_iter().map(|r| r.label).filter(|l| !l.starts_with("Edit")).collect::<Vec<_>>();
    assert_eq!(names(&mut s), ["backend: Rails server", "backend: Rails console"]);
    // Changing the found one writes it with its folder; the list holds it once.
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    select(&mut s, "backend: Rails server");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("port", "4000".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    let file = root.join(crate::run_config::FILE);
    assert!(std::fs::read_to_string(&file).unwrap().contains("cwd = \"backend\""));
    assert_eq!(names(&mut s), ["backend: Rails server", "backend: Rails console"]);
    std::fs::write(&file, "[[configuration]]\nname = \"Mine\"\nkind = \"command\"\nprogram = \"true\"\n").unwrap();
    // The folder goes while a dialog is open: what it offered goes, the choice moves, the dialog keeps its edits.
    s.dispatch(Command::SelectRunConfiguration("backend: Rails console".into()));
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("backend: Rails server".into()))));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("port", "5000".into())));
    std::fs::remove_dir_all(root.join("backend")).unwrap();
    s.rescan();
    wait(&mut s, "the choice to move", |s| s.state().run_selected() == Some("Mine"));
    assert_eq!(field(&s, "port").value, "5000");
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Cancel)));
    assert_eq!(names(&mut s), ["Mine"]);
}

#[cfg(unix)]
#[test]
fn the_add_menu_offers_this_projects_frameworks_first_then_each_languages() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    rails_in(&root, "backend");
    let mut s = project_with(&root, &[("web/a.rb", SCRIPT)], "web/a.rb");
    wait(&mut s, "the subproject", |s| s.state().run_selected().is_some());
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    let shown = |s: &Session| dialog(s).choices().iter().map(|c| (c.heading, c.label())).collect::<Vec<_>>();
    let ruby = ["Rails server", "Rails console", "Rake task", "Ruby script", "RSpec", "Minitest"];
    let mut expected = vec![(Some("In this project"), "Rails server · backend".to_owned()), (None, "Rails console · backend".to_owned())];
    let all: Vec<_> = ruby.iter().enumerate().map(|(i, l)| ((i == 0).then_some("Ruby"), (*l).to_owned())).chain([(Some("Go"), "Go program".to_owned()), (None, "go test".to_owned()), (Some("Python"), "Python script or module".to_owned()), (None, "Django server".to_owned()), (None, "pytest".to_owned()), (None, "unittest".to_owned()), (None, "Django tests".to_owned()), (Some("Java, Kotlin"), "Java application".to_owned()), (None, "Kotlin application".to_owned()), (None, "Maven".to_owned()), (None, "Gradle".to_owned()), (None, "JUnit".to_owned()),
        (Some("JavaScript, TypeScript"), "Package script".to_owned()), (None, "Node file".to_owned()), (None, "Vitest".to_owned()), (None, "Jest".to_owned()), (None, "Node tests".to_owned()), (None, "Bun file".to_owned()), (None, "Bun tests".to_owned()), (Some("Rust"), "Cargo".to_owned()), (None, "cargo test".to_owned()), (Some("C, C++"), "CMake".to_owned()), (None, "C++ Tests".to_owned()), (None, "CTest".to_owned()), (None, "C/C++ File".to_owned()), (None, "C/C++ Program".to_owned()), (Some("Blood"), "Blood".to_owned()), (None, "blood test".to_owned()), (Some("Rattle"), "Rattle".to_owned()), (None, "Rattle tests".to_owned()), (Some("Shell"), "Shell script".to_owned()), (None, "Bats".to_owned()), (Some("dbt"), "dbt".to_owned()), (Some("Other"), "Command".to_owned()), (None, "Compound".to_owned()), (Some("Undebugged"), "Undebugged".to_owned())]).collect();
    expected.extend(all.iter().cloned());
    assert_eq!(shown(&s), expected);
    assert!(dialog(&s).offers_import());
    let first = dialog(&s).choices().remove(0);
    s.dispatch(Command::RunDialog(DialogCommand::Add { kind: first.kind, folder: first.folder }));
    assert_eq!((field(&s, "name").value.as_str(), field(&s, "cwd").value.as_str(), dialog(&s).kind()), ("Unnamed", "backend", Some(&crate::run_config::ruby::RAILS_SERVER)));

    // Without Ruby its frameworks are still there to choose, and nothing imports from RubyMine. Go's two programs are one
    // choice.
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("go.mod", "module x\n"), ("cmd/a/main.go", "package main\n"), ("cmd/b/main.go", "package main\n"), ("x.py", "def x(): pass\n")], "x.py");
    wait(&mut s, "the module", |s| s.state().run_selected().is_some());
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    let mut expected = vec![(Some("In this project"), "Go program".to_owned()), (None, "go test".to_owned())];
    expected.extend(all);
    assert_eq!(shown(&s), expected);
    assert!(!dialog(&s).offers_import());
    s.dispatch(Command::RunDialog(DialogCommand::ImportRubyMine));
    assert_eq!(dialog(&s).notice, None, "not offered, not done");
}

#[test]
fn a_menu_with_headings_keeps_the_highlighted_row_in_view() {
    use crate::session::Choice;
    let menu_rows = |choices: &[Choice], at, room| { let (rows, first) = crate::session::menu_rows(choices, at, None, room); rows.into_iter().skip(first).take(room).collect::<Vec<_>>() };
    let choice = |heading| Choice { heading, kind: &crate::run_config::COMMAND, folder: None };
    let choices = [choice(Some("A")), choice(None), choice(Some("B"))];
    assert_eq!(menu_rows(&choices, 0, 9), [Err("A"), Ok(0), Ok(1), Err("B"), Ok(2)]);
    assert_eq!(menu_rows(&choices, 0, 3), [Err("A"), Ok(0), Ok(1)]);
    assert_eq!(menu_rows(&choices, 2, 3), [Ok(1), Err("B"), Ok(2)]);
    assert_eq!(menu_rows(&choices, 1, 1), [Ok(1)]);
    assert_eq!(menu_rows(&choices, 1, 0), []);
    assert_eq!(menu_rows(&[], 0, 3), []);
}

#[test]
fn only_files_a_debugger_reads_take_breakpoints() {
    let d = tempfile::tempdir().unwrap();
    let files = [("app/x.rb", SCRIPT), ("main.lua", "function main()\n\n  local a = 1\nend\n"), ("app/show.html.erb", "<p>\n<%= 1 %>\n</p>\n"), ("bin/worker", "#!/usr/bin/env ruby\nputs 1\n")];
    let mut s = project_with(d.path(), &files, "app/x.rb");
    let column = |s: &Session| s.state().has_debug_column(s.state().active().unwrap().id());
    open_file(&mut s, &d.path().join("main.lua"));
    for id in [CommandId::ToggleBreakpoint, CommandId::EditBreakpointCondition] { assert_eq!(s.disabled(id), Some("Lenz has no debugger for this kind of file")) }
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    assert!(s.state().breakpoints().is_empty() && !column(&s));
    // A template takes them, but a click on its line number still selects the line until it has one.
    open_file(&mut s, &d.path().join("app/show.html.erb"));
    assert_eq!((s.disabled(CommandId::ToggleBreakpoint), column(&s)), (None, false));
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    assert!(column(&s) && marks(&s) == [(1, '●')]);
    // Its first line says it is Ruby.
    open_file(&mut s, &d.path().join("bin/worker"));
    assert_eq!((s.disabled(CommandId::ToggleBreakpoint), column(&s)), (None, true));
}

#[cfg(target_os = "linux")]
#[test]
fn a_breakpoint_no_debugger_uses_is_kept_faded_unsent_and_can_be_removed() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg(&root);
    std::fs::write(root.join("main.lua"), "function main()\n\n  local a = 1\nend\n").unwrap();
    std::fs::write(root.join("bin/worker"), "#!/usr/bin/env ruby\nputs 1\n").unwrap();
    // As restored from a Lenz that set them in any file.
    for (name, line) in [("bin/worker", 1), ("app/x.rb", 1), ("main.lua", 2)] {
        open_file(&mut s, &root.join(name));
        let doc = s.state().source(s.state().active().unwrap().id()).unwrap().clone();
        s.state.breakpoints.toggle(&root.join(name), &doc, line);
    }
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let adapter = AutoAdapter::serve(PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap()), root.join("app/x.rb"), true);
    wait(&mut s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    let sent = || {
        let mut files: Vec<String> = adapter.requests.lock().unwrap().iter().filter(|r| r["command"] == "setBreakpoints")
            .map(|r| Path::new(r["arguments"]["source"]["path"].as_str().unwrap()).strip_prefix(&root).unwrap().display().to_string()).collect();
        files.sort();
        files
    };
    assert_eq!(sent(), ["app/x.rb", "bin/worker"]);
    let tab = s.state().active().unwrap().id();
    assert!(s.state().has_debug_column(tab), "its mark needs the column");
    assert_eq!(s.state().debug_marks(tab, 0..10), [(2, DebugMark::Breakpoint { verified: None, conditional: false, enabled: true, muted: true })]);
    assert_eq!(s.state().debug_mark_tooltip(tab, 2).as_deref(), Some("Breakpoint (not used: Lenz has no debugger for this kind of file); click to remove"));
    s.dispatch(Command::Debug(DebugCommand::Tab(crate::session::DebugTab::Breakpoints)));
    let listed: Vec<(String, bool)> = s.state().debug_pane().into_iter().filter_map(|r| match r { crate::session::PaneRow::Breakpoint { place, used, .. } => Some((place, used)), _ => None }).collect();
    assert_eq!(listed.iter().map(|(p, used)| (p.as_str(), *used)).collect::<std::collections::BTreeSet<_>>(), [("app/x.rb:2", true), ("bin/worker:2", true), ("main.lua:3", false)].into());
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    assert_eq!(s.state().breakpoints().all().len(), 3, "no new one there");
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    assert!(s.state().breakpoints().all().len() == 2 && !s.state().has_debug_column(tab));
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    assert_eq!(sent(), ["app/x.rb", "bin/worker"], "nor was the removal sent");
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[cfg(unix)]
#[test]
fn a_command_is_debugged_only_where_lenz_knows_its_language() {
    use crate::{navigation::Scope, session::DialogButton};
    let why = "Lenz cannot tell what language a command runs, so it cannot debug it here";
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::write(d.path().join(crate::run_config::FILE), "[[configuration]]\nname = \"Dev\"\nkind = \"command\"\nprogram = \"true\"\n").unwrap();
    let mut s = project_with(d.path(), &[("go.mod", "module x\n"), ("x.py", "def x(): pass\n")], "x.py");
    wait(&mut s, "the names", |s| s.state().run_selected() == Some("Dev"));
    assert_eq!((s.disabled(CommandId::DebugSelectedConfiguration), s.disabled(CommandId::RunSelectedConfiguration)), (Some(why), None));
    assert_eq!((choices(&mut s, Scope::Debug)[0].disabled, choices(&mut s, Scope::Run)[0].disabled), (Some(why), None));
    s.dispatch(Command::CloseSearchEverywhere);
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    assert_eq!((dialog(&s).disabled(DialogButton::Debug).as_deref(), dialog(&s).disabled(DialogButton::Run)), (Some(why), None));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Cancel)));
    s.dispatch(Command::Launch { name: "Dev".into(), debug: true });
    assert!(s.state().messages.iter().any(|m| m.contains(why)) && s.state().terminal().active().is_none());
    // One Ruby file, and a command may be Ruby's.
    std::fs::write(d.path().join("a.rb"), "puts 1\n").unwrap();
    s.rescan();
    wait(&mut s, "Ruby", |s| s.state().has_ruby());
    assert_eq!(s.disabled(CommandId::DebugSelectedConfiguration), None);
}

#[cfg(unix)]
#[test]
fn debug_without_a_bundle_or_rdbg_says_what_installs_it_and_starts_nothing() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::create_dir_all(d.path().join("empty")).unwrap();
    std::fs::write(d.path().join(crate::run_config::FILE), format!("[[configuration]]\nname = \"X\"\nkind = \"ruby\"\nscript = \"app/x.rb\"\nenv = {{ PATH = \"{}\" }}\n", d.path().join("empty").display())).unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    s.dispatch(Command::Launch { name: "X".into(), debug: true });
    assert!(s.state().messages.iter().any(|m| m.contains("Debugging needs Ruby's debug gem: run `gem install debug`")), "{:?}", s.state().messages);
    assert!(s.state().debug().is_none() && s.state().terminal().active().is_none());
}

#[test]
fn run_current_file_reads_what_kind_of_go_file_it_is() {
    let d = tempfile::tempdir().unwrap();
    let files = [("go.mod", "module x\n"), ("main.go", "package main\n\nfunc main() {}\n"), ("store/cart.go", "package store\n"), ("store/cart_test.go", "package store\n"), ("x.py", "def x(): pass\n")];
    let mut s = project_with(d.path(), &files, "x.py");
    open_file(&mut s, &d.path().join("main.go"));
    assert_eq!(s.disabled(CommandId::RunCurrentFile), None);
    let offered = |s: &mut Session| choices(s, crate::navigation::Scope::Run).into_iter().any(|r| r.label.starts_with("Go: "));
    assert!(offered(&mut s));
    s.dispatch(Command::CloseSearchEverywhere);
    for (file, why) in [("store/cart.go", "Only a Go file of package main can be run"), ("store/cart_test.go", "This file holds tests: Run Tests in File runs them")] {
        open_file(&mut s, &d.path().join(file));
        assert_eq!(s.disabled(CommandId::RunCurrentFile), Some(why));
        s.dispatch(Command::LaunchFile { debug: false });
        assert_eq!(s.state().messages.last().map(String::as_str), Some(why));
        assert!(!offered(&mut s), "{file}");
        s.dispatch(Command::CloseSearchEverywhere);
    }
    assert!(s.state().terminal().active().is_none());
}

#[cfg(unix)]
#[test]
fn go_missing_from_path_is_said_before_anything_starts() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("go.mod", "module x\n"), ("cmd/api/main.go", "package main\n\nfunc main() {}\n"), ("x.py", "def x(): pass\n")], "x.py");
    wait(&mut s, "the module", |s| s.state().run_selected().is_some());
    super::test_runs::provider_env(&mut s, d.path(), "gopls", json!({"PATH": d.path().join("none")}));
    s.dispatch(Command::Launch { name: "api".into(), debug: false });
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Go is not on PATH. Install it, or set PATH in the environment of providers.gopls"));
    assert!(s.state().terminal().active().is_none());
    let go = d.path().join("tools/go");
    std::fs::create_dir_all(d.path().join("tools")).unwrap();
    std::fs::write(&go, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&go, std::fs::Permissions::from_mode(0o755)).unwrap();
    super::test_runs::provider_env(&mut s, d.path(), "gopls", json!({"PATH": d.path().join("tools")}));
    s.dispatch(Command::Launch { name: "api".into(), debug: false });
    assert!(s.state().messages.iter().any(|m| m.contains(&format!("api (Go from providers.gopls: {})", go.display()))), "{:?}", s.state().messages);
    let program = s.state().terminal().active().unwrap().program().unwrap().clone();
    assert_eq!((program.program, program.args), (go.into(), vec!["run".into(), "./cmd/api".into()]));
}

#[test]
fn nothing_of_ruby_shows_in_a_project_without_it() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::write(d.path().join(crate::run_config::FILE), "[[configuration]]\nname = \"Dev\"\nkind = \"command\"\nprogram = \"true\"\n").unwrap();
    let mut s = project_with(d.path(), &[("go.mod", "module x\n"), ("main.go", "package main\n\nfunc main() {}\n"), ("x.py", "def x(): pass\n")], "x.py");
    let go = d.path().join("main.go");
    s.dispatch(Command::Open(go.clone()));
    wait(&mut s, "main.go", |s| s.state().current_source().is_some_and(|d| d.source() == go));
    wait(&mut s, "the names", |s| s.state().run_selected().is_some());
    for id in [CommandId::AttachToDebugger, CommandId::ImportRunConfigurations] { assert!(s.state().hidden(id), "{id:?}") }
    assert_eq!(s.disabled(CommandId::RunCurrentFile), None);
    let mut said: Vec<String> = Vec::new();
    for group in [crate::actions::CommandGroup::Run, crate::actions::CommandGroup::Debug] {
        for id in CommandId::ALL.iter().copied().filter(|id| id.group() == group && !s.state().hidden(*id)) {
            said.push(id.label().to_owned());
            said.extend(s.disabled(id).map(str::to_owned));
        }
    }
    for scope in [crate::navigation::Scope::Run, crate::navigation::Scope::Debug, crate::navigation::Scope::Configurations] {
        for r in choices(&mut s, scope) { said.extend([r.label, r.detail, r.disabled.unwrap_or_default().to_owned()]) }
        s.dispatch(Command::CloseSearchEverywhere);
    }
    s.dispatch(Command::LaunchFile { debug: false });
    s.dispatch(Command::Launch { name: "Nope".into(), debug: false });
    std::fs::remove_file(d.path().join(crate::run_config::FILE)).unwrap();
    s.dispatch(Command::OpenRunConfigurationFile);
    said.push(std::fs::read_to_string(d.path().join(crate::run_config::FILE)).unwrap());
    said.extend(s.state().messages.iter().cloned());
    for text in &said {
        for word in ["Ruby", "Rails", "gem", "rdbg"] { assert!(!text.contains(word), "{word}: {text}") }
    }
    // One Ruby file brings them back.
    std::fs::create_dir_all(d.path().join("lib")).unwrap();
    std::fs::write(d.path().join("lib/a.rb"), "puts 1\n").unwrap();
    s.rescan();
    wait(&mut s, "Ruby", |s| !s.state().hidden(CommandId::AttachToDebugger));
    assert!(!s.state().hidden(CommandId::ImportRunConfigurations));
}

#[test]
fn rubymine_configurations_are_imported_once_and_the_rest_are_explained() {
    let d = tempfile::tempdir().unwrap();
    let mut s = known(project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb"));
    s.dispatch(Command::ImportRunConfigurations);
    assert!(s.state().messages.iter().any(|m| m == "No RubyMine run configurations in .run or .idea"), "{:?}", s.state().messages);
    std::fs::create_dir_all(d.path().join(".run")).unwrap();
    std::fs::write(d.path().join(".run/migrate.run.xml"), r#"<component name="ProjectRunConfigurationManager">
  <configuration default="false" name="migrate" type="RakeRunConfigurationType" factoryName="Rake">
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="RAKE_TASK_NAME" VALUE="db:migrate" />
  </configuration>
  <configuration default="false" name="remote" type="RubyRemoteDebugConfigurationType" factoryName="Ruby remote debug" />
</component>"#).unwrap();
    // In the dialog: added to the list, written by Apply.
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    s.dispatch(Command::RunDialog(DialogCommand::ImportRubyMine));
    let notice = dialog(&s).notice.clone().unwrap_or_default();
    assert!(notice.starts_with("Added 1 from RubyMine: Apply or OK writes them; left out “remote” (remote debugging"), "{notice}");
    assert_eq!(tree(&s), [(0, "Rake".into()), (1, "migrate".into())]);
    assert!(crate::run_config::read(d.path()).unwrap().configurations.is_empty());
    s.dispatch(Command::RunDialog(DialogCommand::Press(crate::session::DialogButton::Ok)));
    let list = crate::run_config::read(d.path()).unwrap().configurations;
    assert_eq!((list[0].name.as_str(), list[0].text("task")), ("migrate", Some("db:migrate")));
    // The command: again, nothing doubles.
    s.dispatch(Command::ImportRunConfigurations);
    assert!(s.state().messages.iter().last().unwrap().contains("“migrate” (already in .lenz/run.toml)"));
    assert_eq!(crate::run_config::read(d.path()).unwrap().configurations.len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn the_evaluate_line_answers_as_a_tree_and_watches_join_the_variables() {
    use crate::session::{PaneRow, VarSource};
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg(&root);
    let file = root.join("app/x.rb");
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let socket = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap());
    let adapter = AutoAdapter::serve(socket, file.clone(), true);
    wait(&mut s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    adapter.stops.send(2).unwrap();
    wait(&mut s, "the locals", |s| s.state().debug().is_some_and(|d| d.debugger.local("a").is_some()));
    let vars = |s: &Session| s.state().debug_pane().into_iter().filter_map(|r| match r { PaneRow::Variable { depth, name, value, source, .. } => Some((depth, name, value, source)), _ => None }).collect::<Vec<_>>();
    // Typed on the evaluate line and evaluated: the first row, a tree to open.
    s.dispatch(Command::Debug(DebugCommand::SetEvaluate("user".into())));
    s.dispatch(Command::Debug(DebugCommand::EvaluateLine));
    wait(&mut s, "the answer", |s| vars(s).first().is_some_and(|v| v.2 == "#<user>"));
    assert_eq!(vars(&s)[0], (0, "user".into(), "#<user>".into(), VarSource::Evaluated));
    s.dispatch(Command::Debug(DebugCommand::PaneActivate(0)));
    wait(&mut s, "its children", |s| vars(s).get(1).is_some_and(|v| v.0 == 1 && v.1 == "a"));
    // Watch: the line's text joins the watches, below the answer, above the scopes; the line clears.
    s.dispatch(Command::Debug(DebugCommand::SetEvaluate("a * 2".into())));
    s.dispatch(Command::Debug(DebugCommand::WatchLine));
    wait(&mut s, "the watch", |s| vars(s).iter().any(|v| v.1 == "a * 2" && v.2 == "#<a * 2>"));
    assert_eq!(s.state().debug().unwrap().evaluate, "");
    let order: Vec<VarSource> = vars(&s).into_iter().filter(|v| v.0 == 0).map(|v| v.3).collect();
    assert_eq!(order, [VarSource::Evaluated, VarSource::Watch("a * 2".into()), VarSource::Scope]);
    assert_eq!(s.evaluated()[..2], ["a * 2".to_owned(), "user".to_owned()], "both are offered again");
    // The other tabs.
    s.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Breakpoints)));
    assert!(matches!(&s.state().debug_pane()[0], PaneRow::Note(n) if n.starts_with("No breakpoints")));
    s.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Variables)));
    assert!(!s.state().debug_hit_dim(1), "the project's frame is not dimmed");
    // The Evaluate window: Evaluate Expression opens it with the selection; many lines evaluate as one.
    let line1 = s.state().current_source().unwrap().line_range(0).unwrap();
    s.dispatch(Command::Select(Selection { anchor: line1.start, head: line1.start + 1 }));
    let crate::actions::CatalogAction::Command(open) = s.action(CommandId::EvaluateExpression) else { panic!("a command") };
    s.dispatch(open);
    assert_eq!(s.state().evaluate_window().unwrap().text, "a");
    s.dispatch(Command::Debug(DebugCommand::SetWindowText("user_of = ->(x) { x }\nuser_of.(1)".into())));
    s.dispatch(Command::Debug(DebugCommand::EvaluateWindow));
    wait(&mut s, "the window's answer", |s| matches!(s.state().evaluate_rows().first(), Some(PaneRow::Variable { value, .. }) if value.starts_with("#<user_of")));
    assert!(matches!(&s.state().evaluate_rows()[0], PaneRow::Variable { name, .. } if name == "user_of = ->(x) { x } …"), "its first line names it");
    s.dispatch(Command::Debug(DebugCommand::CloseEvaluate));
    assert!(s.state().evaluate_window().is_none());
    s.dispatch(Command::Select(Selection { anchor: line1.start + 4, head: line1.start + 4 }));
    s.dispatch(Command::Debug(DebugCommand::OpenEvaluate));
    assert_eq!(s.state().evaluate_window().unwrap().text, "user_of = ->(x) { x }\nuser_of.(1)", "what it held before, with no name at the caret");
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[test]
fn a_frames_place_is_short_naming_its_gem_or_ruby() {
    fn frame_place(path: Option<&Path>, line: u32, root: Option<&Path>) -> String { crate::session::run_debug::frame_place(path, line, root, crate::run_config::ruby::RDBG.library) }
    use std::path::Path;
    let root = Path::new("/work/blog");
    let gem = Path::new("/usr/local/bundle/gems/actionpack-8.1.4.1/lib/action_controller/metal/rendering.rb");
    assert_eq!(frame_place(Some(gem), 199, Some(root)), "actionpack · rendering.rb:199");
    let ruby = Path::new("/usr/local/lib/ruby/3.4.0/bundled_gems.rb");
    assert_eq!(frame_place(Some(ruby), 33, Some(root)), "ruby · bundled_gems.rb:33");
    assert_eq!(frame_place(Some(&root.join("app/controllers/posts_controller.rb")), 10, Some(root)), "posts_controller.rb:10");
    // A gem vendored in the project is the project's own; a directory with no version keeps its whole name.
    assert_eq!(frame_place(Some(&root.join("vendor/bundle/gems/rack-3.1/lib/rack.rb")), 1, Some(root)), "rack.rb:1");
    assert_eq!(frame_place(Some(Path::new("/x/gems/my-gem/lib/a.rb")), 2, Some(root)), "my-gem · a.rb:2");
    assert_eq!(frame_place(None, 3, Some(root)), "");
    assert_eq!(crate::chrome::mix(0x000000, 0xffffff, 0.5), 0x808080);
    assert_eq!(crate::chrome::mix(0x102030, 0x2f6fd6, 0.0), 0x102030);
}

#[cfg(target_os = "linux")]
#[test]
fn the_top_bar_runs_the_chosen_configuration_and_its_chooser_lists_them_with_edit_last() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with_fake_rdbg(d.path());
    // Read when the folder opened, off the thread that draws: the first is chosen.
    wait(&mut s, "the names", |s| s.state().run_selected().is_some());
    assert_eq!(s.state().run_selected(), Some("App"));
    assert_eq!(s.disabled(CommandId::RunSelectedConfiguration), None);
    // The chooser: the configurations, the chosen one saying so, then the dialog.
    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Configurations, query: String::new() });
    settle(&mut s, |s| s.state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    let rows: Vec<(String, String)> = s.state().navigation().unwrap().rows.iter().map(|r| (r.label.clone(), r.detail.clone())).collect();
    assert_eq!(rows.first().map(|r| r.0.as_str()), Some("App"));
    assert!(rows[0].1.starts_with("selected · "), "{rows:?}");
    assert_eq!(rows.last().map(|r| r.0.as_str()), Some("Edit Run Configurations…"));
    // Choosing selects without running; Run Selected runs it.
    let revision = s.state().navigation().unwrap().revision;
    let Some(crate::navigation::Chosen::Command(c)) = s.navigation_choice(revision, 0) else { panic!("no configuration row") };
    assert_eq!(c, Command::SelectRunConfiguration("App".into()));
    s.dispatch(Command::SelectRunConfiguration("Nope".into()));
    assert_eq!(s.state().run_selected(), Some("App"), "a name that is not there is refused");
    s.dispatch(Command::LaunchSelected { debug: false });
    assert_eq!(s.state().terminal().active().map(|t| t.label().to_owned()).as_deref(), Some("App"));
    settle(&mut s, |s| s.state().messages.iter().any(|m| m.starts_with("App ended")));
}

#[test]
fn a_fields_list_offers_the_apps_environments_and_the_projects_folders_and_sets_the_chosen_one() {
    use crate::session::FieldInput;
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::create_dir_all(d.path().join("config/environments")).unwrap();
    std::fs::write(d.path().join("config/environments/staging.rb"), "").unwrap();
    std::fs::write(d.path().join(crate::run_config::FILE), "[[configuration]]\nname = \"Web\"\nkind = \"rails-server\"\n").unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT), ("engines/billing/lib/b.rb", "")], "app/x.rb");
    settle(&mut s, |s| s.state().project().is_some_and(|p| p.dirs().any(|d| d == "engines/billing/lib")));
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("Web".into()))));
    assert!(matches!(field(&s, "cwd").input, FieldInput::Folder));
    // The environments: the usual three, then the app's own.
    s.dispatch(Command::RunDialog(DialogCommand::OpenPicker("environment")));
    let shown = |s: &Session| dialog(s).picker.as_ref().map(|p| p.shown().into_iter().map(|o| (o.label, o.depth)).collect::<Vec<_>>()).unwrap_or_default();
    assert_eq!(shown(&s).into_iter().map(|(l, _)| l).collect::<Vec<_>>(), ["development", "test", "production", "staging"]);
    s.dispatch(Command::RunDialog(DialogCommand::PickerChoose(Some(3))));
    assert_eq!(field(&s, "environment").value, "staging");
    assert!(dialog(&s).picker.is_none(), "choosing closes the list");
    // The folders: the project first, then its folders as a tree; typing narrows them to paths.
    s.dispatch(Command::RunDialog(DialogCommand::OpenPicker("cwd")));
    let rows = shown(&s);
    assert_eq!(rows.first(), Some(&("the project folder".to_owned(), 0)));
    assert!(rows.contains(&("billing".to_owned(), 2)) && rows.contains(&("lib".to_owned(), 3)), "{rows:?}");
    // Each once, its parents first (engines has no file of its own), in the tree's order.
    let values: Vec<String> = dialog(&s).picker.as_ref().unwrap().shown().into_iter().map(|o| o.value).collect();
    let mut unique = values.clone();
    unique.dedup();
    assert_eq!(unique, values, "each folder once");
    let at: Vec<usize> = ["engines", "engines/billing", "engines/billing/lib"].iter().map(|c| values.iter().position(|v| v == c).expect("listed")).collect();
    assert!(at.windows(2).all(|w| w[1] == w[0] + 1), "a parent right before its child: {values:?}");
    s.dispatch(Command::RunDialog(DialogCommand::PickerFilter("billing/l".into())));
    assert_eq!(shown(&s), [("engines/billing/lib".to_owned(), 0)]);
    s.dispatch(Command::RunDialog(DialogCommand::PickerChoose(None)));
    assert_eq!(field(&s, "cwd").value, "engines/billing/lib");
    // Anything else done closes an open list.
    s.dispatch(Command::RunDialog(DialogCommand::OpenPicker("cwd")));
    s.dispatch(Command::RunDialog(DialogCommand::SetField("port", "3001".into())));
    assert!(dialog(&s).picker.is_none());
}

#[test]
fn mute_breakpoints_sends_none_while_on_dims_them_and_copy_value_copies_the_whole_value() {
    use std::sync::{Arc, Mutex};
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let file = d.path().join("app/x.rb");
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    s.debug_stop_for_tests(&file, 2);
    let tab = s.state().active().unwrap().id();
    let asked: Arc<Mutex<Vec<(String, serde_json::Value)>>> = Arc::default();
    let record = |asked: &Arc<Mutex<Vec<(String, serde_json::Value)>>>| { let asked = asked.clone(); move |c: &str, a: &serde_json::Value| { asked.lock().unwrap().push((c.to_owned(), a.clone())); serde_json::json!({}) } };
    s.debug_answer_for_tests(record(&asked));
    asked.lock().unwrap().clear();
    // Muting tells the debugger at once: no breakpoints, no exception stops; the gutter keeps them, dimmed.
    assert_eq!(s.state().setting(CommandId::MuteBreakpoints), Some(false));
    let catalog = |s: &Session| match s.action(CommandId::MuteBreakpoints) { crate::actions::CatalogAction::Command(c) => c, other => panic!("{other:?}") };
    let c = catalog(&s);
    s.dispatch(c);
    s.debug_answer_for_tests(record(&asked));
    assert_eq!(s.state().setting(CommandId::MuteBreakpoints), Some(true));
    let sent = std::mem::take(&mut *asked.lock().unwrap());
    assert!(sent.iter().any(|(c, a)| c == "setBreakpoints" && a["breakpoints"] == serde_json::json!([])), "{sent:?}");
    assert!(sent.iter().any(|(c, a)| c == "setExceptionBreakpoints" && a["filters"] == serde_json::json!([])), "{sent:?}");
    assert!(matches!(s.state().debug_marks(tab, 0..1).first(), Some((0, DebugMark::Breakpoint { muted: true, .. }))));
    assert!(s.state().debug_mark_tooltip(tab, 0).unwrap().contains("muted"));
    assert!(s.status_message().contains("Breakpoints muted"));
    // A breakpoint added while muted waits; unmuting sends them all.
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    s.debug_answer_for_tests(record(&asked));
    let sent = std::mem::take(&mut *asked.lock().unwrap());
    assert!(sent.iter().filter(|(c, _)| c == "setBreakpoints").all(|(_, a)| a["breakpoints"] == serde_json::json!([])), "{sent:?}");
    let c = catalog(&s);
    s.dispatch(c);
    s.debug_answer_for_tests(record(&asked));
    let sent = std::mem::take(&mut *asked.lock().unwrap());
    assert!(sent.iter().any(|(c, a)| c == "setBreakpoints" && a["breakpoints"] == serde_json::json!([{"line": 1}, {"line": 3}])), "{sent:?}");
    assert!(matches!(s.state().debug_marks(tab, 0..1).first(), Some((0, DebugMark::Breakpoint { muted: false, .. }))));
    // Copy Value: the selected variable's value; nothing selected says what it needs.
    assert_eq!(s.disabled(CommandId::CopyDebugValue), Some("Select a variable in the debug view or the Evaluate window"));
    let row = s.state().debug_pane().iter().position(|r| matches!(r, crate::session::PaneRow::Variable { name, .. } if name == "zz12")).expect("zz12");
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(row)));
    assert!(matches!(s.action(CommandId::CopyDebugValue), crate::actions::CatalogAction::Command(Command::CopyText(v)) if v == "12"));
}

#[cfg(target_os = "linux")]
#[test]
fn programs_run_apart_from_the_shells_and_the_terminal_run_and_debug_windows_take_turns_at_the_bottom() {
    use crate::session::ToolWindow;
    use crate::terminal::{Command as T, Panel};
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with_fake_rdbg(d.path());
    let bottom = |s: &Session| s.state().bottom_panels(true);
    // A shell first, then Debug: the program goes to the Run panel, not among the shells, and its output shows in the
    // Debug window (its Output tab), which takes the bottom from the Terminal.
    s.dispatch(Command::Terminal(T::New));
    assert_eq!(bottom(&s), [true, false, false]);
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    wait(&mut s, "the debug session", |s| s.state().debug().is_some());
    assert_eq!(s.state().terminal().view(Panel::Shells).tabs().count(), 1, "the user's shell alone");
    assert_eq!(s.state().terminal().view(Panel::Run).tabs().map(|t| t.label().to_owned()).collect::<Vec<_>>(), ["Debug App"]);
    assert!(s.state().run_hosted() && s.state().debug_window_shown());
    assert_eq!(bottom(&s), [false, false, false], "the Debug window holds the bottom; its program's tab is inside it");
    assert!(s.state().debug_tabs(true).contains(&DebugTab::Output) && !s.state().debug_tabs(true).contains(&DebugTab::Frames));
    assert_eq!(s.state().tool_windows().into_iter().filter(|(t, _)| *t != ToolWindow::Agents).collect::<Vec<_>>(), [(ToolWindow::Terminal, false), (ToolWindow::Debug, true)]);
    // The Terminal's button: the shells come back and the Debug window gives way; the Debug button brings it back.
    let c = match s.action(CommandId::ShowTerminal) { crate::actions::CatalogAction::Command(c) => c, other => panic!("{other:?}") };
    s.dispatch(c);
    assert!(!s.state().debug_window_shown() && bottom(&s) == [true, false, false]);
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Debug));
    assert!(s.state().debug_window_shown() && bottom(&s) == [false, false, false]);
    assert!(s.state().terminal().view(Panel::Run).shown(), "the hosted output can be drawn");
    // Going to the program's tab (Run's button, or the tab itself) is its Output tab in the Debug window.
    s.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Variables)));
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Run));
    assert_eq!(s.state().debug().unwrap().tab, DebugTab::Output);
    assert!(s.state().debug_window_shown());
    // Its button again hides it.
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Debug));
    assert!(!s.state().debug_window_shown() && bottom(&s) == [false, false, false]);
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "the debugger's end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
    // A plain Run reuses the Run tab, apart from the debugger: the Run panel shows at the bottom and the Debug window
    // gives way; Run appears among the stripe's buttons.
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Debug));
    s.dispatch(Command::Launch { name: "App".into(), debug: false });
    assert!(!s.state().run_hosted() && !s.state().debug_window_shown());
    assert_eq!(bottom(&s), [false, false, true]);
    assert!(s.state().tool_windows().contains(&(ToolWindow::Run, true)));
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Run));
    assert_eq!(bottom(&s), [false, false, false]);
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Terminal));
    assert_eq!(bottom(&s), [true, false, false], "the shell is still there");
}

#[test]
fn a_variables_expression_reads_it_from_its_parents_and_its_menu_copies_watches_and_evaluates_it() {
    use crate::session::{PaneRow, VarSource};
    let v = |depth: u16, name: &str, source: VarSource| PaneRow::Variable { depth, name: name.into(), value: "x".into(), kind: Some("T".into()), fold: debug_core::Fold::Leaf, key: vec![], source, expression: None, tidy: true };
    let rows = vec![
        PaneRow::Variable { depth: 0, name: "Local variables".into(), value: String::new(), kind: None, fold: debug_core::Fold::Open, key: vec![], source: VarSource::Scope, expression: None, tidy: true },
        v(1, "custom_reports", VarSource::Scope),
        v(2, "0", VarSource::Scope),
        v(3, "\"group\"", VarSource::Scope),
        v(4, "#length", VarSource::Scope),
        v(2, "@cache", VarSource::Scope),
        v(1, "return value", VarSource::Scope),
        v(2, ":id", VarSource::Scope),
        v(0, "user.posts", VarSource::Evaluated),
        v(1, "1", VarSource::Evaluated),
    ];
    let e = |at| (crate::run_config::ruby::RDBG.expression)(&rows, at);
    assert_eq!(e(1).as_deref(), Some("custom_reports"));
    assert_eq!(e(2).as_deref(), Some("custom_reports[0]"));
    assert_eq!(e(3).as_deref(), Some("custom_reports[0][\"group\"]"));
    assert_eq!(e(4).as_deref(), Some("custom_reports[0][\"group\"].length"));
    assert_eq!(e(5).as_deref(), Some("custom_reports.instance_variable_get(:@cache)"));
    assert_eq!((e(6), e(7)), (None, None), "a method's return value has no name");
    assert_eq!(e(9).as_deref(), Some("user.posts[1]"));
    assert_eq!(e(0), None, "a scope's heading is no variable");

    // Through the session: the stopped frame's `zz3`, selected, copies, watches and evaluates.
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    let file = d.path().join("app/x.rb");
    s.debug_stop_for_tests(&file, 2);
    let labels: Vec<CommandId> = s.state().debug_value_menu().into_iter().filter_map(|e| match e { crate::session::MenuEntry::Command(id) => Some(id), _ => None }).collect();
    assert_eq!(labels, [CommandId::CopyDebugValue, CommandId::CopyDebugName, CommandId::EvaluateDebugValue, CommandId::WatchDebugValue, CommandId::RemoveWatch]);
    assert!(s.disabled(CommandId::CopyDebugName).is_some() && s.disabled(CommandId::WatchDebugValue).is_some(), "nothing selected");
    let row = s.state().debug_pane().iter().position(|r| matches!(r, PaneRow::Variable { name, .. } if name == "zz3")).unwrap();
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(row)));
    let run = |s: &mut Session, id| match s.action(id) { crate::actions::CatalogAction::Command(c) => c, other => panic!("{id:?}: {other:?}") };
    assert!(matches!(run(&mut s, CommandId::CopyDebugName), Command::CopyText(n) if n == "zz3"));
    let watch = run(&mut s, CommandId::WatchDebugValue);
    s.dispatch(watch);
    assert!(s.state().debug().unwrap().debugger.watches().iter().any(|w| w.expression == "zz3"));
    // The watch came in above: select `zz3` again.
    let row = s.state().debug_pane().iter().rposition(|r| matches!(r, PaneRow::Variable { name, .. } if name == "zz3")).unwrap();
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(row)));
    let evaluate = run(&mut s, CommandId::EvaluateDebugValue);
    s.dispatch(evaluate);
    assert_eq!(s.state().evaluate_window().map(|w| w.text.as_str()), Some("zz3"), "the Evaluate window opens with it, evaluated");
}

/// Programs `A` and `B`, which a stand-in debug gem debugs, and `C`; `app/x.rb` is open, `lib/y.rb` is there too.
#[cfg(target_os = "linux")]
pub(super) fn project_debugging(root: &Path) -> Session {
    std::fs::create_dir_all(root.join("lib")).unwrap();
    std::fs::write(root.join("lib/y.rb"), SCRIPT).unwrap();
    let s = known(project_running(root, &["rdbg", "A", "B", "C"].map(|name| (name, "exec sleep 30"))));
    let env = format!("env = {{ PATH = \"{}:{}\" }}", root.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    configure(root, &[("A", &env), ("B", &env), ("C", "")]);
    s
}

/// Starts `name` under the debugger, which is asked to listen at the socket returned.
#[cfg(target_os = "linux")]
fn start_debugged(s: &mut Session, name: &str) -> PathBuf {
    s.dispatch(Command::Launch { name: name.into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap())
}

/// Debugs `name`, whose stand-in debugger stops in `file`, and waits until it runs.
#[cfg(target_os = "linux")]
pub(super) fn debug(s: &mut Session, name: &str, file: &Path, verified: bool) -> AutoAdapter {
    let socket = start_debugged(s, name);
    let adapter = AutoAdapter::serve(socket, file.to_owned(), verified);
    wait(s, "the configuration", |s| s.state().debug().is_some_and(|d| d.label == name && *d.debugger.status() == debug_core::Status::Running));
    adapter
}

/// Each debugged program, whether it is paused, and whether it is the one shown.
#[cfg(target_os = "linux")]
fn debugged(s: &Session) -> Vec<(String, bool, bool)> {
    s.state().debug_sessions().into_iter().map(|r| (r.label, r.running == Some(Running::Paused), r.shown)).collect()
}

fn session_of(s: &Session, name: &str) -> u64 {
    s.state().debug_sessions().iter().find(|r| r.label == name).unwrap().id
}

/// Whether the active file is `file` with the caret on its 1-based `line`.
#[cfg(target_os = "linux")]
pub(super) fn at(s: &Session, file: &Path, line: usize) -> bool {
    s.state().active().is_some_and(|t| t.source == file && s.caret_line(t) == Some(line - 1))
}

#[cfg(target_os = "linux")]
pub(super) fn said(s: &Session) -> &str {
    s.state().messages.last().map_or("", String::as_str)
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_whose_debugger_is_slow_to_start_loses_nothing_while_another_stops() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let (x, y) = (root.join("app/x.rb"), root.join("lib/y.rb"));
    open_file(&mut s, &y);
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    let a = debug(&mut s, "A", &x, true);
    let socket = start_debugged(&mut s, "B");
    // B's debugger does not listen yet; A's stop makes Lenz and A's talk.
    a.stops.send(2).unwrap();
    wait(&mut s, "A's stop", |s| at(s, &x, 2));
    let b = AutoAdapter::serve(socket, y, true);
    wait(&mut s, "B's configuration", |_| b.commands().iter().any(|c| c == "configurationDone"));
    assert_eq!((b.commands()[0].as_str(), b.breakpoint_lines()), ("initialize", vec![vec![3]]));
}

#[cfg(target_os = "linux")]
#[test]
fn two_programs_are_debugged_at_once_each_stopping_at_its_own_breakpoint() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let (x, y) = (root.join("app/x.rb"), root.join("lib/y.rb"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    open_file(&mut s, &y);
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    let (a, b) = (debug(&mut s, "A", &x, true), debug(&mut s, "B", &y, true));
    for adapter in [&a, &b] {
        let mut lines = adapter.breakpoint_lines();
        lines.sort();
        assert_eq!(lines, [[2], [3]], "each has the breakpoints of both files");
    }
    let variables = |s: &Session| s.state().debug().is_some_and(|d| !d.debugger.variable_rows().is_empty());
    a.stops.send(2).unwrap();
    wait(&mut s, "A's stop", |s| at(s, &x, 2) && variables(s));
    assert_eq!(debugged(&s), [("A".into(), true, true), ("B".into(), false, false)]);
    s.dispatch(Command::Debug(DebugCommand::AddWatch("a_only".into())));
    // While the shown one is paused, another's stop is only said.
    b.stops.send(3).unwrap();
    wait(&mut s, "B's stop", |s| said(s) == "“B” is paused at lib/y.rb:3");
    assert_eq!(debugged(&s), [("A".into(), true, true), ("B".into(), true, false)]);
    assert!(at(&s, &x, 2));
    assert_eq!((s.running("A"), s.running("B")), (Some(Running::Paused), Some(Running::Paused)));
    let row = &s.state().debug_sessions()[1];
    assert_eq!((row.title.as_str(), row.place.as_str()), ("Paused at a breakpoint", "<main> · y.rb:3"));

    s.dispatch(Command::Debug(DebugCommand::ShowSession(session_of(&s, "B"))));
    wait(&mut s, "B's line and variables", |s| at(s, &y, 3) && variables(s));
    let shown = s.state().debug().unwrap();
    assert_eq!((shown.label.as_str(), shown.debugger.watches().len()), ("B", 0), "A's watches are A's");
    s.dispatch(Command::Debug(DebugCommand::Resume));
    wait(&mut s, "the continue", |_| b.commands().iter().any(|c| c == "continue"));
    assert!(!a.commands().iter().any(|c| c == "continue"));
    assert_eq!(debugged(&s), [("A".into(), true, false), ("B".into(), false, true)]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_stop_comes_forward_while_the_shown_program_runs() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let (x, y) = (root.join("app/x.rb"), root.join("lib/y.rb"));
    let (a, b) = (debug(&mut s, "A", &x, true), debug(&mut s, "B", &y, true));
    a.stops.send(2).unwrap();
    wait(&mut s, "A's stop", |s| at(s, &x, 2));
    s.dispatch(Command::Debug(DebugCommand::Step(debug_core::Step::Over)));
    b.stops.send(3).unwrap();
    wait(&mut s, "B's stop", |s| at(s, &y, 3));
    assert_eq!(debugged(&s), [("A".into(), false, false), ("B".into(), true, true)]);
    let attention = s.state().debug_attention();
    a.stops.send(3).unwrap();
    wait(&mut s, "the step's end", |s| said(s) == "“A” is paused at app/x.rb:3");
    assert_eq!(debugged(&s), [("A".into(), true, false), ("B".into(), true, true)]);
    assert!(at(&s, &y, 3) && s.state().debug_attention() == attention);
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_that_stops_on_the_same_line_again_comes_forward_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let (x, y) = (root.join("app/x.rb"), root.join("lib/y.rb"));
    let a = debug(&mut s, "A", &x, true);
    a.stops.send(2).unwrap();
    wait(&mut s, "the stop", |s| at(s, &x, 2));
    s.dispatch(Command::Debug(DebugCommand::Resume));
    open_file(&mut s, &y);
    let attention = s.state().debug_attention();
    a.stops.send(2).unwrap();
    wait(&mut s, "the same stop", |s| at(s, &x, 2));
    assert_eq!(s.state().debug_attention(), attention + 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_breakpoint_is_set_when_any_running_program_has_set_it() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let x = root.join("app/x.rb");
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    let tab = s.state().active().unwrap().id();
    let verified = |s: &Session| match s.state().debug_marks(tab, 0..9)[..] { [(1, DebugMark::Breakpoint { verified, .. })] => verified, ref other => panic!("{other:?}") };
    let _a = debug(&mut s, "A", &x, false);
    wait(&mut s, "A's answer", |s| verified(s) == Some(false));
    let _b = debug(&mut s, "B", &x, true);
    wait(&mut s, "B's answer", |s| verified(s) == Some(true));
    s.dispatch(Command::StopLaunch(On::Session));
    wait(&mut s, "B's end", |s| *s.state().debug().unwrap().debugger.status() == debug_core::Status::Ended);
    assert_eq!(verified(&s), Some(false));
}

#[cfg(target_os = "linux")]
#[test]
fn muting_exceptions_and_changed_breakpoints_reach_every_program() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let x = root.join("app/x.rb");
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    let both = [debug(&mut s, "A", &x, true), debug(&mut s, "B", &x, true)];
    let toggle = |s: &mut Session, id: CommandId| match s.action(id) { crate::actions::CatalogAction::Command(c) => { s.dispatch(c); } other => panic!("{other:?}") };
    let filters = |a: &AutoAdapter| a.requests.lock().unwrap().iter().rev().find(|r| r["command"] == "setExceptionBreakpoints").map(|r| r["arguments"]["filters"].as_array().unwrap().len());
    let lines = |a: &AutoAdapter| a.breakpoint_lines().last().cloned();
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    wait(&mut s, "the new breakpoint", |_| both.iter().all(|a| lines(a) == Some(vec![2, 3])));
    let before = both.each_ref().map(filters);
    toggle(&mut s, CommandId::StopOnExceptions);
    wait(&mut s, "the exceptions", |_| both.iter().zip(before).all(|(a, before)| filters(a) != before));
    toggle(&mut s, CommandId::MuteBreakpoints);
    wait(&mut s, "the silence", |_| both.iter().all(|a| lines(a) == Some(vec![]) && filters(a) == Some(0)));
}

#[cfg(target_os = "linux")]
#[test]
fn run_to_cursor_in_one_program_is_not_lifted_by_the_others_stop() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let (x, y) = (root.join("app/x.rb"), root.join("lib/y.rb"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    let (a, b) = (debug(&mut s, "A", &x, true), debug(&mut s, "B", &y, true));
    let last = |a: &AutoAdapter| a.breakpoint_lines().last().cloned().unwrap_or_default();
    a.stops.send(2).unwrap();
    wait(&mut s, "A's stop", |s| at(s, &x, 2));
    caret_to(&mut s, 3);
    s.dispatch(Command::Debug(DebugCommand::RunToCursor));
    wait(&mut s, "the continue", |_| last(&a) == [2, 4] && a.commands().iter().any(|c| c == "continue"));
    assert_eq!(last(&b), [2], "the line is A's alone");
    b.stops.send(1).unwrap();
    wait(&mut s, "B's stop", |s| at(s, &y, 1));
    // A breakpoint set meanwhile goes with it.
    open_file(&mut s, &x);
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    wait(&mut s, "the new breakpoint", |_| last(&a) == [1, 2, 4] && last(&b) == [1, 2]);
    a.stops.send(4).unwrap();
    wait(&mut s, "the breakpoint lifted", |_| last(&a) == [1, 2]);
}

#[cfg(target_os = "linux")]
#[test]
fn each_program_shows_its_own_output_and_its_run_tab_goes_to_it() {
    use crate::{session::ToolWindow, terminal::Panel};
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let x = root.join("app/x.rb");
    let run = |s: &Session| s.state().tool_windows().into_iter().find(|(t, _)| *t == ToolWindow::Run).map(|(_, shown)| shown);
    let front = |s: &Session| s.state().terminal().view(Panel::Run).active().unwrap().label().to_owned();
    let output = |s: &Session| s.state().debug_window_shown() && s.state().run_hosted() && !s.state().bottom_panels(true)[Panel::Run as usize];
    let (_a, _b) = (debug(&mut s, "A", &x, true), debug(&mut s, "B", &x, true));
    assert_eq!((run(&s), front(&s).as_str()), (None, "Debug B"), "every program is debugged");
    start(&mut s, "C");
    assert_eq!((run(&s), s.state().debug_window_shown()), (Some(true), false));
    // The Debug window's own button: its program's output is there again.
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Debug));
    assert!(output(&s) && front(&s) == "Debug B");
    s.dispatch(Command::Debug(DebugCommand::ShowSession(session_of(&s, "A"))));
    assert!(output(&s) && front(&s) == "Debug A");
    let tab = run_tabs(&s)[1].0;
    s.dispatch(Command::Terminal(T::Activate(tab)));
    let shown = s.state().debug().unwrap();
    assert_eq!((shown.label.as_str(), shown.tab), ("B", DebugTab::Output));
    assert!(output(&s) && front(&s) == "Debug B");
    assert_eq!(run(&s), Some(false));
    s.dispatch(Command::ToggleToolWindow(ToolWindow::Run));
    assert_eq!((run(&s), front(&s).as_str(), s.state().debug_window_shown()), (Some(true), "C", false));
    // The tab beside it is a debugged program's: closing C's goes there.
    s.dispatch(Command::StopLaunch(On::Named("C".into())));
    settle(&mut s, |s| s.running("C").is_none());
    s.dispatch(Command::Terminal(T::Close));
    assert_eq!(run(&s), None);
    assert!(output(&s) && front(&s) == "Debug B");
}

#[cfg(target_os = "linux")]
#[test]
fn stop_in_the_debug_window_ends_the_program_it_shows() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let x = root.join("app/x.rb");
    let (a, b) = (debug(&mut s, "A", &x, true), debug(&mut s, "B", &x, true));
    s.dispatch(Command::Debug(DebugCommand::ShowSession(session_of(&s, "A"))));
    s.dispatch(Command::StopLaunch(On::Session));
    wait(&mut s, "A's end", |s| *s.state().debug().unwrap().debugger.status() == debug_core::Status::Ended);
    assert!(a.commands().iter().any(|c| c == "disconnect") && !b.commands().iter().any(|c| c == "disconnect"));
    // The stand-in rdbg does not end its program as the real one does: Stop again stops its tab.
    s.dispatch(Command::StopLaunch(On::Session));
    settle(&mut s, |s| s.running("A").is_none());
    assert_eq!(s.running("B"), Some(Running::Debugged));
    let shown = s.state().debug().unwrap();
    assert!(shown.label == "A" && shown.debugger.console().any(|l| l.text.contains("Stopping the program")), "it can still be read");
    let _a = debug(&mut s, "A", &x, true);
    assert_eq!(debugged(&s), [("B".into(), false, false), ("A".into(), false, true)], "the next Debug drops the one that ended");
}

#[cfg(target_os = "linux")]
#[test]
fn the_same_program_is_not_attached_to_twice() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let x = root.join("app/x.rb");
    let _a = debug(&mut s, "A", &x, true);
    let socket = root.join("rdbg-123");
    let _other = AutoAdapter::serve(socket.clone(), x, true);
    s.dispatch(Command::Attach { socket: socket.clone() });
    wait(&mut s, "the attachment", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    assert_eq!(debugged(&s), [("A".into(), false, false), ("Ruby 123".into(), false, true)]);
    s.dispatch(Command::Attach { socket: socket.clone() });
    assert_eq!((said(&s), s.state().debug_sessions().len()), ("Lenz is already attached to Ruby 123", 2));
    s.dispatch(Command::StopLaunch(On::Session));
    wait(&mut s, "the end", |s| said(s) == "Detached from Ruby 123");
    s.dispatch(Command::Attach { socket });
    assert_eq!(said(&s), "Attaching to Ruby 123");
}

#[test]
fn the_debug_windows_heading_names_its_program_when_there_are_more() {
    use crate::navigation::{Chosen, Scope};
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT), ("lib/y.rb", SCRIPT)], "app/x.rb");
    let (x, y) = (d.path().join("app/x.rb"), d.path().join("lib/y.rb"));
    let picker = |s: &Session| s.results_header().unwrap().picker;
    assert_eq!(s.disabled(CommandId::ChooseDebugSession), Some("Nothing was debugged yet"));
    s.debug_stop_for_tests(&x, 2);
    assert_eq!((picker(&s), s.disabled(CommandId::ChooseDebugSession)), (None, Some("Only one program is debugged")));
    s.debug_two_for_tests((&x, 2), (&y, 3));
    assert_eq!((picker(&s).as_deref(), s.disabled(CommandId::ChooseDebugSession)), (Some("web ▾ · 1 more paused"), None));
    assert_eq!(s.results_header().unwrap().title, "Paused at a breakpoint");
    let rows = |s: &Session| s.state().navigation().unwrap().rows.iter().map(|r| (r.label.clone(), r.detail.clone(), r.running)).collect::<Vec<_>>();
    choices(&mut s, Scope::Sessions);
    assert_eq!(rows(&s), [("web".into(), "shown · Paused at a breakpoint · <main> · x.rb:2".into(), Some(Running::Paused)), ("worker".into(), "Paused at a breakpoint · <main> · y.rb:3".into(), Some(Running::Paused))]);
    assert!(!s.navigation_status().contains("stops"), "its rows have no Stop: {}", s.navigation_status());
    let revision = s.state().navigation().unwrap().revision;
    let Some(Chosen::Command(choose)) = s.navigation_choice(revision, 1) else { panic!("no choice") };
    s.dispatch(choose);
    assert_eq!((s.state().debug().unwrap().label.as_str(), picker(&s).as_deref()), ("worker", Some("worker ▾ · 1 more paused")));
    // An open list follows the programs.
    choices(&mut s, Scope::Sessions);
    s.dispatch(Command::Debug(DebugCommand::Resume));
    assert_eq!(rows(&s)[1], ("worker".into(), "shown · Running".into(), Some(Running::Debugged)));
    s.dispatch(Command::Debug(DebugCommand::ShowSession(session_of(&s, "web"))));
    assert_eq!(picker(&s).as_deref(), Some("web ▾"));
}

/// Adds compounds to run.toml, each with its members, and chooses the first.
#[cfg(target_os = "linux")]
fn add_compounds(s: &mut Session, root: &Path, compounds: &[(&str, &[&str])]) {
    let file = root.join(crate::run_config::FILE);
    let list: String = compounds.iter().map(|(name, members)| format!("[[configuration]]\nname = \"{name}\"\nkind = \"compound\"\nconfigurations = {members:?}\n")).collect();
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + &list).unwrap();
    s.dispatch(Command::SelectRunConfiguration(compounds[0].0.into()));
    assert_eq!(s.state().run_selected(), Some(compounds[0].0));
}

#[cfg(target_os = "linux")]
#[test]
fn a_compound_starts_every_program_it_lists_and_says_what_it_could_not() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("rails", "exec sleep 30"), ("api", "exec sleep 30"), ("web", "exec sleep 30")]);
    wait(&mut s, "what the project offers", |s| s.state().runs.has("Rails server"));
    let file = d.path().join(crate::run_config::FILE);
    let more = "[[configuration]]\nname = \"new\"\nkind = \"zig\"\n[[configuration]]\nname = \"Unit tests\"\nkind = \"rspec\"\n";
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + more).unwrap();
    add_compounds(&mut s, d.path(), &[("All", &["api", "web", "api", "old", "Rails server", "new", "Unit tests", "Both"]), ("Both", &["api"])]);
    start(&mut s, "web");
    s.dispatch(Command::Launch { name: "All".into(), debug: false });
    let parts = ["running api", "web was already running", "“old” is not in .lenz/run.toml", "“Rails server” is not in .lenz/run.toml", "“new”: Lenz does not know the kind “zig”",
        "“Unit tests” runs tests, which a compound does not start", "“Both” is a compound, which a compound does not start"];
    assert_eq!(said(&s), parts.join(" · "));
    assert_eq!(s.state().run_selected(), Some("All"), "the choice stays the compound");
    wait(&mut s, "both programs", |s| run_tabs(s).iter().map(|(_, label, running)| (label.as_str(), *running)).eq([("web", true), ("api", true)]));
}

#[cfg(target_os = "linux")]
#[test]
fn a_compound_debugs_what_it_can_and_runs_the_rest() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_debugging(&root);
    let file = root.join(crate::run_config::FILE);
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + "[[configuration]]\nname = \"plain\"\nkind = \"undebugged\"\nprogram = \"bin/C\"\n").unwrap();
    add_compounds(&mut s, &root, &[("Plain only", &["plain"]), ("All", &["A", "plain"])]);
    assert_eq!(s.disabled(CommandId::DebugSelectedConfiguration), Some("None of its configurations has a debugger"));
    let rows = choices(&mut s, crate::navigation::Scope::Debug);
    let off = |name: &str| rows.iter().find(|r| r.label == name).unwrap().disabled;
    assert_eq!((off("Plain only"), off("All")), (Some("None of its configurations has a debugger"), None));
    s.dispatch(Command::SelectRunConfiguration("All".into()));
    assert_eq!(s.disabled(CommandId::DebugSelectedConfiguration), None);
    s.dispatch(Command::LaunchSelected { debug: true });
    assert_eq!(said(&s), "debugging A · running plain (no debugger)");
    assert_eq!(run_tabs(&s).iter().map(|(_, label, _)| label.as_str()).collect::<Vec<_>>(), ["plain", "Debug A"], "the debugged one is in front");
    assert!(s.state().debug_window_shown());
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let _adapter = AutoAdapter::serve(PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap()), root.join("app/x.rb"), true);
    wait(&mut s, "both programs", |s| s.running("plain") == Some(Running::Runs) && s.running("A") == Some(Running::Debugged) && run_tabs(s).iter().all(|(.., running)| *running));
    assert_eq!(debugged(&s), [("A".into(), false, true)]);
    assert_eq!(s.running("All"), Some(Running::Debugged), "the greatest of its programs' states");
}

#[cfg(target_os = "linux")]
#[test]
fn stop_and_rerun_on_a_compound_reach_every_program_it_lists() {
    let d = tempfile::tempdir().unwrap();
    let script = |name: &str, then: &str| format!("echo started >> {}\n{then}", d.path().join(format!("{name}.log")).display());
    let (api, web, job) = (script("api", "exec sleep 30"), script("web", "exec sleep 30"), script("job", "true"));
    let mut s = project_running(d.path(), &[("api", &api), ("web", &web), ("job", &job)]);
    add_compounds(&mut s, d.path(), &[("All", &["api", "web", "job"])]);
    let starts = |n: usize| { let root = d.path().to_owned(); move |s: &Session| ["api", "web", "job"].iter().all(|name| lines(&root.join(format!("{name}.log"))).len() == n)
        && s.state().terminal().view(crate::terminal::Panel::Run).tabs().any(|t| t.label() == "job" && !t.running() && t.exit().is_some()) };
    s.dispatch(Command::LaunchSelected { debug: false });
    wait(&mut s, "the first start", starts(1));
    assert_eq!((s.running("All"), s.run_widget().running), (Some(Running::Runs), Some(Running::Runs)));
    // Rerun: those that run are stopped first, the one that ended starts too, each once.
    s.dispatch(Command::Relaunch(On::Chosen));
    assert_eq!(said(&s), "restarting api · restarting web · running job");
    wait(&mut s, "the second start", starts(2));
    wait(&mut s, "both to run", |s| run_tabs(s).iter().filter(|(.., running)| *running).count() == 2);
    // Rerun's key means the compound still, though its programs started after it.
    s.dispatch(Command::Relaunch(On::Focus));
    wait(&mut s, "the third start", starts(3));
    wait(&mut s, "both to run", |s| run_tabs(s).iter().filter(|(.., running)| *running).count() == 2);
    // Stop ends all of them, though one ended by itself.
    assert_eq!(s.disabled_on(CommandId::StopLaunch, &On::Chosen), None);
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "their end", |s| s.running("All").is_none() && s.running("api").is_none() && s.running("web").is_none());
    assert_eq!((s.disabled_on(CommandId::StopLaunch, &On::Chosen), s.disabled_on(CommandId::Relaunch, &On::Chosen)), (Some("Nothing is running"), Some("It is not running")));
    s.dispatch(Command::Relaunch(On::Focus));
    assert_eq!(said(&s), "running api · running web · running job");
    wait(&mut s, "the fourth start", starts(4));
}

#[cfg(target_os = "linux")]
#[test]
fn a_compound_of_running_programs_is_already_running() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("api", "exec sleep 30"), ("web", "exec sleep 30")]);
    add_compounds(&mut s, d.path(), &[("Both", &["api", "gone", "web"])]);
    start(&mut s, "api");
    s.dispatch(Command::SelectRunConfiguration("Both".into()));
    assert_eq!((s.running("Both"), s.disabled(CommandId::RunSelectedConfiguration)), (Some(Running::Runs), None), "one of them does not run");
    start(&mut s, "web");
    s.dispatch(Command::SelectRunConfiguration("Both".into()));
    for id in [CommandId::RunSelectedConfiguration, CommandId::DebugSelectedConfiguration] { assert_eq!(s.disabled(id), Some("It is already running")) }
    s.dispatch(Command::StopLaunch(On::Named("web".into())));
    wait(&mut s, "its end", |s| s.running("web").is_none());
    assert_eq!(s.disabled(CommandId::RunSelectedConfiguration), None);
    s.dispatch(Command::LaunchSelected { debug: false });
    assert_eq!(said(&s), "api was already running · “gone” is not in .lenz/run.toml · running web");
}

/// The rows of the selected compound's list: each name, whether it is ticked, and why it does not start.
fn members(s: &Session) -> Vec<(String, bool, Option<String>)> {
    dialog(s).members().into_iter().map(|m| (m.label, m.ticked, m.why)).collect()
}

fn toggle(s: &mut Session, name: &str) {
    let i = dialog(s).members().iter().position(|m| m.label == name).unwrap_or_else(|| panic!("no {name}"));
    s.dispatch(Command::RunDialog(DialogCommand::ToggleMember(i)));
}

fn press(s: &mut Session, button: crate::session::DialogButton) {
    s.dispatch(Command::RunDialog(DialogCommand::Press(button)));
}

/// What each compound of `root`'s file lists.
fn compounds(root: &Path) -> Vec<(String, Vec<String>)> {
    crate::run_config::read(root).unwrap().configurations.iter().filter(|c| c.kind == &crate::run_config::COMPOUND).map(|c| (c.name.clone(), c.members().to_vec())).collect()
}

#[cfg(target_os = "linux")]
#[test]
fn a_compounds_members_are_ticked_from_the_projects_programs() {
    use crate::session::{DialogButton, FieldInput};
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("rails", "exec sleep 30"), ("api", "exec sleep 30"), ("web", "exec sleep 30")]);
    wait(&mut s, "what the project offers", |s| s.state().runs.has("Rails server"));
    let file = d.path().join(crate::run_config::FILE);
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap() + "[[configuration]]\nname = \"Unit tests\"\nkind = \"rspec\"\n[[configuration]]\nname = \"new\"\nkind = \"zig\"\n").unwrap();
    add_compounds(&mut s, d.path(), &[("All", &["web", "old", "Unit tests", "Both", "new"]), ("Both", &["api"])]);
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("All".into()))));
    assert_eq!(dialog(&s).fields().iter().map(|f| (f.label, f.input)).collect::<Vec<_>>(), [("Name", FieldInput::Text), ("Configurations", FieldInput::Members)]);
    // The programs in the tree's order, then what it lists and does not start, each with its reason.
    let not = |why: &str| Some(why.to_owned());
    let lost = [("old", not("is not in .lenz/run.toml")), ("Unit tests", not("runs tests, which a compound does not start")), ("Both", not("is a compound, which a compound does not start")), ("new", not("Lenz does not know the kind “zig”"))]
        .map(|(n, why)| (n.to_owned(), true, why));
    let programs = |ticked: &[&str]| ["Rails server", "Rails console", "rails", "api", "web"].map(|n| (n.to_owned(), ticked.contains(&n), None)).to_vec();
    assert_eq!(members(&s), [programs(&["web"]), lost.to_vec()].concat());
    assert_eq!(dialog(&s).members().iter().map(|m| m.found).collect::<Vec<_>>(), [true, true, false, false, false, false, false, false, false]);
    // One that is missing goes for good.
    toggle(&mut s, "old");
    assert_eq!(members(&s), [programs(&["web"]), lost.get(1..).unwrap().to_vec()].concat());
    toggle(&mut s, "api");
    assert_eq!(dialog(&s).command_line().as_deref(), Some("web, Unit tests, Both, new, api"));
    s.dispatch(Command::RunDialog(DialogCommand::ToggleMember(99)));
    press(&mut s, DialogButton::Apply);
    assert_eq!(dialog(&s).error, None);
    assert_eq!(compounds(d.path())[0], ("All".into(), ["web", "Unit tests", "Both", "new", "api"].map(String::from).to_vec()));
    // Without any it cannot be written.
    for name in ["web", "api", "Unit tests", "Both", "new"] { toggle(&mut s, name) }
    assert_eq!(members(&s), programs(&[]));
    assert_eq!(field(&s, "configurations").error, Some("Choose the configurations it starts"));
    assert!(dialog(&s).disabled(DialogButton::Apply).unwrap().contains("Choose the configurations it starts"));
}

#[cfg(target_os = "linux")]
#[test]
fn ticking_a_found_configuration_writes_it_to_the_file_too() {
    use crate::session::DialogButton;
    let d = tempfile::tempdir().unwrap();
    let mut s = project_running(d.path(), &[("rails", "exec sleep 30"), ("api", "exec sleep 30")]);
    wait(&mut s, "what the project offers", |s| s.state().runs.has("Rails server"));
    let names = |root: &Path| crate::run_config::read(root).unwrap().names().map(str::to_owned).collect::<Vec<_>>();
    let add = |s: &mut Session, name: &str| {
        s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
        s.dispatch(Command::RunDialog(DialogCommand::Add { kind: &crate::run_config::COMPOUND, folder: None }));
        s.dispatch(Command::RunDialog(DialogCommand::SetField("name", name.into())));
        toggle(s, "api");
        toggle(s, "Rails server");
    };
    add(&mut s, "One");
    let row = |s: &Session| dialog(s).tree().into_iter().find(|r| r.label == "Rails server").map(|r| (r.changed, r.found)).unwrap();
    assert_eq!(row(&s), (true, false), "it will be written");
    toggle(&mut s, "Rails server");
    assert_eq!(row(&s), (false, true));
    press(&mut s, DialogButton::Ok);
    assert_eq!((names(d.path()), compounds(d.path())), (vec!["rails".into(), "api".into(), "One".into()], vec![("One".into(), vec!["api".into()])]), "ticked and unticked again");
    add(&mut s, "Two");
    press(&mut s, DialogButton::Apply);
    assert_eq!(dialog(&s).error, None);
    let mut all = names(d.path());
    all.sort();
    assert_eq!(all, ["One", "Rails server", "Two", "api", "rails"]);
    assert_eq!(compounds(d.path())[1], ("Two".into(), vec!["api".into(), "Rails server".into()]));
    assert!(!dialog(&s).changed());
}

#[cfg(target_os = "linux")]
#[test]
fn renaming_a_configuration_renames_it_in_the_compounds_that_list_it() {
    use crate::session::DialogButton;
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("api.log");
    let api = format!("echo started >> {}\nexec sleep 30", log.display());
    let mut s = project_running(d.path(), &[("api", &api), ("web", "exec sleep 30"), ("job", "exec sleep 30")]);
    add_compounds(&mut s, d.path(), &[("All", &["job", "api"]), ("Other", &["web"])]);
    start(&mut s, "web");
    start(&mut s, "api");
    let rename = |s: &mut Session, from: &str, to: &str| {
        s.dispatch(Command::RunDialog(DialogCommand::Open(Some(from.into()))));
        s.dispatch(Command::RunDialog(DialogCommand::SetField("name", to.into())));
        press(s, DialogButton::Ok);
        assert!(s.state().run_dialog().is_none());
    };
    rename(&mut s, "api", "api v2");
    assert_eq!(compounds(d.path()), [("All".into(), vec!["job".into(), "api v2".into()]), ("Other".into(), vec!["web".into()])]);
    // Its program is still its own, and the one chosen; the key's Rerun means it by its new name.
    assert_eq!((s.running("api"), s.running("api v2"), s.running("All")), (None, Some(Running::Runs), Some(Running::Runs)));
    assert_eq!(s.state().run_selected(), Some("api v2"));
    wait(&mut s, "the first start", |_| lines(&log).len() == 1);
    s.dispatch(Command::Relaunch(On::Focus));
    assert_eq!(said(&s), "Restarting api v2…");
    wait(&mut s, "the second start", |s| lines(&log).len() == 2 && s.running("api v2").is_some());
    assert_eq!(run_tabs(&s).len(), 2, "in the same tab");
    // Two that swap their names, both running.
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    let swap = [("web", "api v2"), ("api v2", "web")].map(|(from, to)| (dialog(&s).tree().into_iter().find(|r| r.label == from).and_then(|r| r.entry).unwrap(), to));
    for (i, to) in swap {
        s.dispatch(Command::RunDialog(DialogCommand::Select(i)));
        s.dispatch(Command::RunDialog(DialogCommand::SetField("name", to.into())));
    }
    press(&mut s, DialogButton::Ok);
    assert_eq!(compounds(d.path()), [("All".into(), vec!["job".into(), "web".into()]), ("Other".into(), vec!["api v2".into()])]);
    s.dispatch(Command::StopLaunch(On::Named("web".into())));
    wait(&mut s, "the end of what was api", |s| s.running("web").is_none());
    assert_eq!(s.running("api v2"), Some(Running::Runs), "what was web runs on");
    // One removed stays listed, as missing.
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("job".into()))));
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    press(&mut s, DialogButton::Apply);
    select(&mut s, "All");
    assert_eq!(members(&s).last().unwrap(), &("job".to_owned(), true, Some("is not in .lenz/run.toml".to_owned())));
    assert_eq!(compounds(d.path())[0].1, ["job", "web"]);
    assert!(!dialog(&s).changed());
}

#[test]
fn apply_goes_on_after_a_save_that_was_refused() {
    use crate::session::DialogButton;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join(crate::run_config::FILE);
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    let rake = |name: &str| format!("[[configuration]]\nname = \"{name}\"\nkind = \"rake\"\ntask = \"db:{name}\"\n");
    std::fs::write(&file, [rake("a"), rake("b"), rake("c")].concat()).unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("a".into()))));
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    select(&mut s, "b");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "b2".into())));
    select(&mut s, "c");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "c2".into())));
    // Meanwhile the file got one of that name.
    let before = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, before.clone() + &rake("c2")).unwrap();
    press(&mut s, DialogButton::Apply);
    assert!(dialog(&s).error.as_deref().is_some_and(|e| e.contains("two configurations are named “c2”")), "{:?}", dialog(&s).error);
    let names = || crate::run_config::read(d.path()).unwrap().names().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(names(), ["a", "b", "c", "c2"], "all of it or nothing");
    s.dispatch(Command::RunDialog(DialogCommand::SetField("name", "c3".into())));
    press(&mut s, DialogButton::Apply);
    assert_eq!(dialog(&s).error, None);
    assert_eq!(names(), ["b2", "c3", "c2"]);
    assert!(!dialog(&s).changed());
}

/// Chooses `version` for the language `key` in `folder`, as the Tools rows of the dialog do.
pub(super) fn choose_tool(s: &mut Session, folder: &Path, key: &str, version: &Path) {
    choose_tools(s, folder, key, |tools| tools.environment = Some(crate::semantics::provider::Chosen::At(version.to_owned())));
}

/// Changes what is chosen for the language `key` in `folder`.
pub(super) fn choose_tools(s: &mut Session, folder: &Path, key: &str, change: impl FnOnce(&mut crate::semantics::provider::Tools)) {
    let file = s.state.semantics.settings_file().to_owned();
    let was = s.state.semantics.settings().own_tools(key, folder);
    let mut now = was.clone();
    change(&mut now);
    crate::semantics::provider::save_tools(&file, &[(folder.to_owned(), key, was, now)]).unwrap();
    s.state.semantics.tools_changed();
}

/// A Node that notes itself and its arguments in the file `ran`.
pub(super) fn fake_node(home: &Path, version: &str) -> PathBuf {
    let folder = home.join(".nvm/versions/node").join(version);
    std::fs::create_dir_all(folder.join("bin")).unwrap();
    std::fs::write(folder.join("bin/node"), format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", home.join("ran").display())).unwrap();
    std::fs::set_permissions(folder.join("bin/node"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    folder
}

const WEB: &str = "[[configuration]]\nname = \"Web\"\nkind = \"node\"\nfile = \"web.js\"\n\n[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Web\"]\n";

#[test]
fn a_run_uses_the_chosen_version_and_its_first_message_names_it() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path().canonicalize().unwrap();
    let (root, node) = (home.join("shop"), fake_node(&home, "v24.2.0"));
    std::fs::create_dir(&root).unwrap();
    let mut s = project_with(&root, &[(crate::run_config::FILE, WEB), ("package.json", "{}"), ("web.js", ""), ("cart.test.js", "import { test } from 'node:test';\ntest('adds', () => {});\n")], "cart.test.js");
    choose_tool(&mut s, &root, "javascript", &node);
    settle(&mut s, |s| s.state().run_selected() == Some("Web"));
    s.dispatch(Command::Launch { name: "Web".into(), debug: false });
    wait(&mut s, "the program", |s| s.state().terminal().active().is_some_and(|t| t.exit().is_some()));
    let program = node.join("bin/node");
    assert_eq!(std::fs::read_to_string(home.join("ran")).unwrap(), format!("{} web.js\n", program.display()));
    assert!(s.state().messages.iter().any(|m| m.contains("Web (Node: 24.2.0 (nvm))")), "{:?}", s.state().messages);
    // The buttons beside tests have no configuration.
    s.dispatch(Command::RunTests(crate::session::RunScope::File));
    settle(&mut s, tests_ended);
    assert!(std::fs::read_to_string(home.join("ran")).unwrap().lines().last().unwrap().starts_with(&format!("{} ", program.display())));
    assert!(s.state().messages.iter().any(|m| m.starts_with("Running ") && m.ends_with(": cart.test.js (Node: 24.2.0 (nvm))")), "{:?}", s.state().messages);
}

#[test]
fn a_chosen_tool_that_is_gone_stops_run_test_and_debug() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path().canonicalize().unwrap();
    let (root, node) = (home.join("shop"), fake_node(&home, "v24.2.0"));
    std::fs::create_dir(&root).unwrap();
    let mut s = project_with(&root, &[(crate::run_config::FILE, WEB), ("package.json", "{}"), ("web.js", ""), ("cart.test.js", "import { test } from 'node:test';\ntest('adds', () => {});\n")], "cart.test.js");
    choose_tool(&mut s, &root, "javascript", &node);
    settle(&mut s, |s| s.state().run_selected() == Some("Web"));
    std::fs::remove_dir_all(&node).unwrap();
    let launch = |name: &str, debug| Command::Launch { name: name.into(), debug };
    for command in [launch("Web", false), launch("Web", true), launch("Both", false), Command::RunTests(crate::session::RunScope::File), Command::DebugTests(crate::session::RunScope::Line(1))] {
        let said = format!("{command:?}");
        s.state.messages.clear();
        s.dispatch(command);
        assert!(s.state().messages.iter().any(|m| m.contains("Node 24.2.0 (nvm) is gone. Choose another with Run › Choose Tools for This Project…")), "{said}: {:?}", s.state().messages);
        assert!(s.state().terminal().tabs().is_empty() && !home.join("ran").exists(), "{said}");
    }
}
