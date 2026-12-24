use super::*;
use crate::session::{DebugCommand, DebugMark, DialogCommand};
use crate::terminal::Command as T;
use serde_json::{Value, json};
use std::io::BufReader;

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
fn wait(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(15);
    while !done(s) {
        if std::time::Instant::now() > until {
            let console: Vec<String> = s.state().debug().map(|d| d.debugger.console().map(|l| l.text.clone()).collect()).unwrap_or_default();
            let tab = s.state().terminal().active().map(|t| (t.label().to_owned(), t.running(), t.exit().map(|e| e.to_string()), t.error().map(str::to_owned)));
            panic!("timed out waiting for {what}: console {console:?}, messages {:?}, terminal {tab:?}, status {:?}", s.state().messages, s.state().debug().map(|d| d.debugger.status().clone()));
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

    // A text file has no column until it has a breakpoint.
    open_file(&mut s, &d.path().join("notes.txt"));
    let notes = s.state().active().unwrap().id();
    assert!(!s.state().has_debug_column(notes));
    assert_eq!(s.disabled(CommandId::RunCurrentFile), Some("The active file is not a saved Ruby file"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(0) });
    assert!(s.state().has_debug_column(notes));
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
    project_with(root, &[("app/x.rb", script)], "app/x.rb")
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
    s.dispatch(Command::Relaunch);
    settle(&mut s, |s| s.state().messages.iter().filter(|m| m.starts_with("App ended")).count() == 2);
    assert!(d.path().join("ran").exists());
}

#[cfg(target_os = "linux")]
struct Adapter {
    input: BufReader<std::os::unix::net::UnixStream>,
    output: std::os::unix::net::UnixStream,
    seq: i64,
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
    fn send(&mut self, mut v: Value) {
        self.seq += 1;
        v["seq"] = json!(self.seq);
        debug_core::wire::write_message(&mut self.output, &v).unwrap();
    }
    fn reply(&mut self, request: &Value, body: Value) {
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

    s.dispatch(Command::StopLaunch);
    settle(&mut s, |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    adapter.join().unwrap();
    // The stand-in rdbg does not end its program as the real one does: Stop again stops the tab, which asks.
    s.dispatch(Command::StopLaunch);
    let ticket = s.state().terminal().prompt().unwrap().ticket;
    s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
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
#[cfg(target_os = "linux")]
struct AutoAdapter {
    requests: Arc<std::sync::Mutex<Vec<Value>>>,
    stops: std::sync::mpsc::Sender<u32>,
}

#[cfg(target_os = "linux")]
impl AutoAdapter {
    fn serve(socket: PathBuf, file: PathBuf) -> Self {
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (stops, told) = std::sync::mpsc::channel::<u32>();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let seen = requests.clone();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
            let mut a = Adapter { input: BufReader::new(stream.try_clone().unwrap()), output: stream, seq: 0 };
            let mut line = 1u32;
            loop {
                if let Ok(at) = told.try_recv() {
                    line = at;
                    a.send(json!({"type": "event", "event": "stopped", "body": {"reason": "breakpoint", "threadId": 1}}));
                }
                let mut stray = 0;
                let r = match debug_core::wire::read_message(&mut a.input, &mut stray) {
                    debug_core::wire::Read::Message(m) => m,
                    debug_core::wire::Read::Malformed => continue,
                    // A read timeout ends `read_message` too: look for a stop to send, then read again.
                    debug_core::wire::Read::End => if a.output.peer_addr().is_ok() { continue } else { return },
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
                    "setBreakpoints" => json!({"breakpoints": r["arguments"]["breakpoints"].as_array().unwrap().iter().map(|b| json!({"verified": true, "line": b["line"]})).collect::<Vec<_>>()}),
                    "evaluate" => json!({"result": format!("#<{}>", r["arguments"]["expression"].as_str().unwrap()), "type": "Object", "variablesReference": if r["arguments"]["expression"].as_str().unwrap().starts_with("user") { 7 } else { 0 }}),
                    "disconnect" => { a.reply(&r, Value::Null); a.send(json!({"type": "event", "event": "terminated"})); return }
                    _ => Value::Null,
                };
                a.reply(&r, body);
            }
        });
        Self { requests, stops }
    }

    fn commands(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|r| r["command"].as_str().unwrap().to_owned()).collect()
    }

    fn breakpoint_lines(&self) -> Vec<Vec<u64>> {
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
    let adapter = AutoAdapter::serve(socket, file.clone());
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
    s.dispatch(Command::StopLaunch);
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch);
    if let Some(p) = s.state().terminal().prompt() { let ticket = p.ticket; s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true })); }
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
    let adapter = AutoAdapter::serve(socket, file.clone());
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
    s.dispatch(Command::StopLaunch);
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch);
    if let Some(p) = s.state().terminal().prompt() { let ticket = p.ticket; s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true })); }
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
    let adapter = AutoAdapter::serve(socket, file.clone());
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
    s.dispatch(Command::StopLaunch);
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    assert!(s.state().documentation().is_none());
    assert_eq!(s.state().inline_debug_values(tab, 1), None);
    s.dispatch(Command::StopLaunch);
    if let Some(p) = s.state().terminal().prompt() { let ticket = p.ticket; s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true })); }
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[test]
fn ruby_names_are_the_names_a_line_reads() {
    fn names(t: &str) -> Vec<&str> { super::super::run_debug::ruby_names(t).into_iter().map(|(_, n)| n).collect() }
    assert_eq!(names("total = @items.sum(&:price) + $tax + @@rate"), ["total", "@items", "$tax", "@@rate"]);
    assert_eq!(names("render json: user, status: :ok # user again"), ["render", "user"]);
    assert_eq!(names("puts \"#{name}: 'quoted'\", 'name', User::Admin, valid?(x)"), ["puts", "name", "x"]);
    assert_eq!(names("é = 0x1f; café"), ["é", "café"]);
}

fn dialog(s: &Session) -> &crate::session::RunDialog {
    s.state().run_dialog().expect("the dialog is open")
}

fn tree(s: &Session) -> Vec<(u16, String)> {
    dialog(s).tree().into_iter().map(|r| (r.depth, r.label)).collect()
}

fn field(s: &Session, id: crate::session::FieldId) -> crate::session::FieldView {
    dialog(s).fields().into_iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id:?} field"))
}

fn select(s: &mut Session, name: &str) {
    let i = dialog(s).tree().into_iter().find(|r| r.label == name).and_then(|r| r.entry).unwrap_or_else(|| panic!("no {name}"));
    s.dispatch(Command::RunDialog(DialogCommand::Select(i)));
}

#[test]
fn the_run_configurations_dialog_edits_adds_copies_and_removes_them_and_applies_once() {
    use crate::run_config::Kind;
    use crate::session::{DialogButton, FieldId, FieldInput};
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
    assert_eq!(field(&s, FieldId::Port).value, "3001");
    assert!(matches!(field(&s, FieldId::Environment).input, FieldInput::Choice(_)));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Nothing changed"));
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Host, "127.0.0.1".into())));
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Port, "99999".into())));
    assert_eq!(field(&s, FieldId::Port).error, Some("A port is a number up to 65535"));
    assert!(dialog(&s).disabled(DialogButton::Ok).unwrap().contains("A port is a number"));
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Port, "3443".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Cycle(FieldId::Environment, true)));
    assert_eq!(field(&s, FieldId::Environment).value, "development");
    s.dispatch(Command::RunDialog(DialogCommand::Cycle(FieldId::Environment, false)));
    assert_eq!(field(&s, FieldId::Environment).value, "production");
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Args, "--pid 'tmp/my pid'".into())));
    assert_eq!(dialog(&s).command_line().as_deref(), Some("bin/rails server -b 127.0.0.1 -p 3443 -e production --pid 'tmp/my pid'"));
    assert!(dialog(&s).tree().iter().any(|r| r.label == "Web" && r.changed));
    // Add, copy, remove: nothing written until Apply.
    s.dispatch(Command::RunDialog(DialogCommand::Add(Kind::Rspec)));
    assert_eq!(field(&s, FieldId::Name).value, "Unnamed");
    assert_eq!(field(&s, FieldId::Target).label, "Spec file or folder");
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Name, "Models".into())));
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Target, "spec/models".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Copy));
    assert_eq!(field(&s, FieldId::Name).value, "Models (copy)");
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Name, "Models".into())));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Two configurations are named “Models”"));
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    select(&mut s, "Seed");
    s.dispatch(Command::RunDialog(DialogCommand::Remove));
    assert_eq!(std::fs::read_to_string(&file).unwrap().matches("[[configuration]]").count(), 2, "not written yet");
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Apply)));
    assert_eq!(dialog(&s).error, None);
    assert!(s.state().run_dialog().is_some(), "Apply keeps it open");
    let list = crate::run_config::read(d.path()).unwrap();
    assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Web", "Models"]);
    assert_eq!((list[0].host.as_deref(), list[0].port, list[0].environment.as_deref()), (Some("127.0.0.1"), Some(3443), Some("production")));
    assert_eq!((list[1].kind, list[1].target.as_deref()), (Kind::Rspec, Some("spec/models")));
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# our runs\n"));
    assert_eq!(dialog(&s).disabled(DialogButton::Apply).as_deref(), Some("Nothing changed"));
    // A rename replaces its own table; Cancel drops what is not applied; OK closes.
    select(&mut s, "Web");
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Name, "Web on 3443".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    assert!(s.state().run_dialog().is_none());
    assert_eq!(crate::run_config::read(d.path()).unwrap().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Web on 3443", "Models"]);
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("Models".into()))));
    assert_eq!(field(&s, FieldId::Name).value, "Models");
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Name, "Gone".into())));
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
    s.dispatch(Command::RunDialog(DialogCommand::Add(Kind::Rake)));
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Target, "db:reset".into())));
    s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Ok)));
    assert!(dialog(&s).error.as_deref().is_some_and(|e| e.contains("unsaved changes")), "{:?}", dialog(&s).error);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

#[test]
fn rubymine_configurations_are_imported_once_and_the_rest_are_explained() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT)], "app/x.rb");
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
    assert!(crate::run_config::read(d.path()).unwrap().is_empty());
    s.dispatch(Command::RunDialog(DialogCommand::Press(crate::session::DialogButton::Ok)));
    let list = crate::run_config::read(d.path()).unwrap();
    assert_eq!((list[0].name.as_str(), list[0].target.as_deref()), ("migrate", Some("db:migrate")));
    // The command: again, nothing doubles.
    s.dispatch(Command::ImportRunConfigurations);
    assert!(s.state().messages.iter().last().unwrap().contains("“migrate” (already in .lenz/run.toml)"));
    assert_eq!(crate::run_config::read(d.path()).unwrap().len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn the_evaluate_line_answers_as_a_tree_and_watches_join_the_variables() {
    use crate::session::{DebugTab, PaneRow, VarSource};
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_fake_rdbg(&root);
    let file = root.join("app/x.rb");
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let socket = PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap());
    let adapter = AutoAdapter::serve(socket, file.clone());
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
    s.dispatch(Command::StopLaunch);
    wait(&mut s, "the end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch);
    if let Some(p) = s.state().terminal().prompt() { let ticket = p.ticket; s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true })); }
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
}

#[test]
fn a_frames_place_is_short_naming_its_gem_or_ruby() {
    use crate::session::run_debug::frame_place;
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
    use crate::session::{FieldId, FieldInput};
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
    std::fs::create_dir_all(d.path().join("config/environments")).unwrap();
    std::fs::write(d.path().join("config/environments/staging.rb"), "").unwrap();
    std::fs::write(d.path().join(crate::run_config::FILE), "[[configuration]]\nname = \"Web\"\nkind = \"rails-server\"\n").unwrap();
    let mut s = project_with(d.path(), &[("app/x.rb", SCRIPT), ("engines/billing/lib/b.rb", "")], "app/x.rb");
    settle(&mut s, |s| s.state().project().is_some_and(|p| p.dirs().any(|d| d == "engines/billing/lib")));
    s.dispatch(Command::RunDialog(DialogCommand::Open(Some("Web".into()))));
    assert!(matches!(field(&s, FieldId::Cwd).input, FieldInput::Folder));
    // The environments: the usual three, then the app's own.
    s.dispatch(Command::RunDialog(DialogCommand::OpenPicker(FieldId::Environment)));
    let shown = |s: &Session| dialog(s).picker.as_ref().map(|p| p.shown().into_iter().map(|o| (o.label, o.depth)).collect::<Vec<_>>()).unwrap_or_default();
    assert_eq!(shown(&s).into_iter().map(|(l, _)| l).collect::<Vec<_>>(), ["development", "test", "production", "staging"]);
    s.dispatch(Command::RunDialog(DialogCommand::PickerChoose(Some(3))));
    assert_eq!(field(&s, FieldId::Environment).value, "staging");
    assert!(dialog(&s).picker.is_none(), "choosing closes the list");
    // The folders: the project first, then its folders as a tree; typing narrows them to paths.
    s.dispatch(Command::RunDialog(DialogCommand::OpenPicker(FieldId::Cwd)));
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
    assert_eq!(field(&s, FieldId::Cwd).value, "engines/billing/lib");
    // Anything else done closes an open list.
    s.dispatch(Command::RunDialog(DialogCommand::OpenPicker(FieldId::Cwd)));
    s.dispatch(Command::RunDialog(DialogCommand::SetField(FieldId::Port, "3001".into())));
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
    s.dispatch(Command::StopLaunch);
    wait(&mut s, "the debugger's end", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Ended));
    s.dispatch(Command::StopLaunch);
    if let Some(p) = s.state().terminal().prompt() { let ticket = p.ticket; s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true })); }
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
    use crate::session::{run_debug::row_expression, PaneRow, VarSource};
    let v = |depth: u16, name: &str, source: VarSource| PaneRow::Variable { depth, name: name.into(), value: "x".into(), kind: Some("T".into()), fold: debug_core::Fold::Leaf, key: vec![], source };
    let rows = vec![
        PaneRow::Variable { depth: 0, name: "Local variables".into(), value: String::new(), kind: None, fold: debug_core::Fold::Open, key: vec![], source: VarSource::Scope },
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
    let e = |at| row_expression(&rows, at);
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
