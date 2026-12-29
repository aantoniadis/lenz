//! Go programs and tests under Delve, whose part the tests play: what it is started and told with, and how it ends.

use super::*;
use super::{go_tests::{go_project, go_says, marks, open_go}, run_debug::{Adapter, at, lines, run_tabs, said, spoken, wait, wait_for}};
use crate::session::{DebugCommand, DebugListRow, On, PaneRow};
use serde_json::{Value, json};
use std::{io::BufReader, os::unix::fs::PermissionsExt};

const SHOP: &str = "package main\n\nfunc main() {\n\tprintln(1)\n}\n";

/// A program at `path` that anyone may run.
pub(super) fn tool(path: &Path, script: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A stand-in `dlv` in `tools` that notes its arguments in `told`, writes what it was asked to build and waits until
/// [`Delve`] was told to go; it then ends with 0, as the real one does.
pub(super) fn dlv(root: &Path) {
    tool(&root.join("tools/dlv"), &format!("for a in \"$@\"; do\n  echo \"$a\" >> '{0}/told'\n  case \"$a\" in --listen=unix:*) sock=${{a#--listen=unix:}} ;; --output=*) echo built > \"${{a#--output=}}\" ;; esac\ndone\n[ ! -e '{0}/out' ] || cat '{0}/out'\nwhile [ ! -e \"$sock.done\" ]; do [ ! -e \"$sock.kill\" ] || kill -9 $$; sleep 0.02; done", root.display()));
}

/// The Go project with its program `api: shop`, and [`dlv`].
pub(super) fn debug_project(root: &Path, more: &[(&str, &str)]) -> Session {
    dlv(root);
    let mut files = vec![("api/cmd/shop/main.go", SHOP)];
    files.extend(more);
    let mut s = go_project(root, &files);
    wait(&mut s, "the program", |s| s.state().runs.has("api: shop"));
    s
}

/// The other end of the socket: Delve, saying the events it is told to and noting what it is asked.
pub(super) struct Delve {
    requests: Arc<std::sync::Mutex<Vec<Value>>>,
    tell: std::sync::mpsc::Sender<(&'static str, Value)>,
    socket: PathBuf,
}

impl Delve {
    /// Serves the session just started, which stops where a `stopped` event says (`file` and `line` in its body).
    pub(super) fn serve(s: &Session) -> Self {
        let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        Self::at(PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--listen=unix:")).unwrap_or_else(|| panic!("{args:?}"))))
    }

    pub(super) fn at(socket: PathBuf) -> Self {
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (tell, told) = std::sync::mpsc::channel::<(&'static str, Value)>();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let (seen, done) = (requests.clone(), PathBuf::from(format!("{}.done", socket.display())));
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut a = Adapter { input: BufReader::new(stream.try_clone().unwrap()), output: stream, seq: 0 };
            let mut stop = json!({});
            loop {
                if let Ok((event, body)) = told.try_recv() {
                    if event == "stopped" { stop = body.clone() }
                    a.send(json!({"type": "event", "event": event, "body": body}));
                }
                if !spoken(&mut a.input) { continue }
                let r = match debug_core::wire::read_message(&mut a.input, &mut 0) {
                    debug_core::wire::Read::Message(m) => m,
                    debug_core::wire::Read::Malformed => continue,
                    debug_core::wire::Read::End => return,
                };
                seen.lock().unwrap().push(r.clone());
                let body = match r["command"].as_str().unwrap() {
                    "initialize" => json!({"supportsConditionalBreakpoints": true, "supportsHitConditionalBreakpoints": true, "supportsLogPoints": true}),
                    "attach" => { a.send(json!({"type": "event", "event": "initialized"})); Value::Null }
                    "threads" => json!({"threads": [{"id": 1, "name": "* [Go 1] main.main (Thread 7)"}, {"id": 19, "name": "[Go 19] time.Sleep"}]}),
                    "stackTrace" => json!({"stackFrames": [{"id": 1000, "name": "main.main", "line": stop["line"], "source": {"path": stop["file"]}},
                        {"id": 1001, "name": "http.HandlerFunc.ServeHTTP", "line": 3, "source": {"path": "/usr/lib/go/src/net/http/server.go"}}], "totalFrames": 2}),
                    "scopes" => json!({"scopes": [{"name": "Locals", "variablesReference": 1000}]}),
                    "variables" => json!({"variables": match r["arguments"]["variablesReference"].as_i64() {
                        Some(1000) => json!([
                            {"name": "v", "value": "*main.visitor {name: \"Ada  L\"}", "type": "*main.visitor", "evaluateName": "v", "variablesReference": 1001},
                            {"name": "total", "value": "3.75", "type": "float64", "evaluateName": "total", "variablesReference": 0},
                            {"name": "~r0", "value": "\"\"", "type": "string", "variablesReference": 0},
                        ]),
                        Some(1001) => json!([{"name": "", "value": "main.visitor {name: \"Ada  L\"}", "type": "main.visitor", "evaluateName": "(*v)", "variablesReference": 1002}]),
                        _ => json!([{"name": "name", "value": "\"Ada  L\"", "type": "string", "evaluateName": "(*v).name", "variablesReference": 0}]),
                    }}),
                    "setBreakpoints" => json!({"breakpoints": r["arguments"]["breakpoints"].as_array().unwrap().iter().map(|b| match b["condition"].as_str() {
                        Some("nope &&") => json!({"verified": false, "message": "1:8: expected operand, found 'EOF'"}),
                        _ => json!({"verified": true, "line": b["line"]}),
                    }).collect::<Vec<_>>()}),
                    "disconnect" => { a.reply(&r, Value::Null); std::fs::write(&done, "").unwrap(); return }
                    _ => Value::Null,
                };
                a.reply(&r, body);
            }
        });
        Self { requests, tell, socket }
    }

    pub(super) fn says(&self, event: &'static str, body: Value) { self.tell.send((event, body)).unwrap() }

    /// The program ends itself with `code`; Delve stays.
    pub(super) fn exits(&self, code: i32) {
        self.says("exited", json!({"exitCode": code}));
        self.says("terminated", json!({}));
    }

    /// The arguments of each `command` it was sent.
    pub(super) fn asked(&self, command: &str) -> Vec<Value> {
        self.requests.lock().unwrap().iter().filter(|r| r["command"] == command).map(|r| r["arguments"].clone()).collect()
    }

    /// The files whose breakpoints it was sent, from `root`.
    pub(super) fn breakpoint_files(&self, root: &Path) -> Vec<String> {
        let mut files: Vec<String> = self.asked("setBreakpoints").iter().map(|a| Path::new(a["source"]["path"].as_str().unwrap()).strip_prefix(root).unwrap().display().to_string()).collect();
        files.sort();
        files
    }

    /// What it built is there, or the socket.
    pub(super) fn left(&self) -> bool {
        self.socket.exists() || PathBuf::from(format!("{}.bin", self.socket.display())).exists()
    }
}

/// Debugs `name` and waits until its program runs.
pub(super) fn debug(s: &mut Session, name: &str) -> Delve {
    s.dispatch(Command::Launch { name: name.into(), debug: true });
    running(s)
}

fn running(s: &mut Session) -> Delve {
    let delve = Delve::serve(s);
    wait(s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    delve
}

pub(super) fn over(s: &Session) -> bool {
    s.disabled(CommandId::StopLaunch) == Some("Nothing is running")
}

#[test]
fn a_folder_opened_through_a_link_says_where_it_is() {
    let d = tempfile::tempdir().unwrap();
    let [plain, real, link] = ["plain", "real", "link"].map(|name| d.path().canonicalize().unwrap().join(name));
    for folder in [&plain, &real] { std::fs::create_dir_all(folder).unwrap() }
    std::os::unix::fs::symlink(&real, &link).unwrap();
    for (root, paths) in [(&plain, None), (&link, Some(json!([{"from": link, "to": real}])))] {
        let mut s = debug_project(root, &[]);
        let main = root.join("api/cmd/shop/main.go");
        open_go(&mut s, &main);
        s.dispatch(Command::ToggleBreakpoint { line: Some(3) });
        let delve = debug(&mut s, "api: shop");
        let begin = &delve.asked("attach")[0];
        assert_eq!((begin["mode"].as_str(), begin.get("substitutePath")), (Some("remote"), paths.as_ref()));
        assert_eq!(delve.asked("setBreakpoints")[0]["source"]["path"].as_str(), main.to_str());
        delve.says("stopped", json!({"reason": "breakpoint", "threadId": 1, "file": main, "line": 4}));
        wait(&mut s, "the stop", |s| at(s, &main, 4));
        assert_eq!(s.state().tabs.iter().filter(|t| t.source.ends_with("main.go")).count(), 1);
    }
}

#[test]
fn a_debugged_program_says_its_own_exit() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    let delve = debug(&mut s, "api: shop");
    delve.exits(3);
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug api: shop ended: Exited with status 3");
    assert_eq!(s.state().terminal().active().unwrap().exit.unwrap().code, Some(3), "its tab");
    let session = s.state().debug().unwrap();
    assert_eq!((session.debugger.exit_code(), session.debugger.console().next_back().unwrap().text.as_str()), (Some(3), "Debug api: shop ended: Exited with status 3"));
    // A program that is stopped did not end by itself.
    s.dispatch(Command::Relaunch(On::Focus));
    let _delve = running(&mut s);
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug api: shop ended: Exited");
}

#[test]
fn what_delve_built_is_deleted() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    for how in ["its end", "Stop", "a kill"] {
        let delve = debug(&mut s, "api: shop");
        wait(&mut s, "what it builds", |_| delve.left());
        match how {
            "its end" => delve.exits(0),
            "Stop" => { s.dispatch(Command::StopLaunch(On::Focus)); }
            _ => std::fs::write(format!("{}.kill", delve.socket.display()), "").unwrap(),
        }
        wait(&mut s, how, over);
        assert!(!delve.left(), "after {how}");
    }
}

#[test]
fn a_session_gets_only_its_debuggers_breakpoints() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    tool(&root.join("bin/app"), "true");
    tool(&root.join("tools/rdbg"), "exec sleep 30");
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    let run = format!("[[configuration]]\nname = \"App\"\nkind = \"command\"\nprogram = \"bin/app\"\nenv = {{ PATH = \"{path}\" }}\n");
    let mut s = debug_project(&root, &[(crate::run_config::FILE, &run), ("app.rb", "a = 1\nputs a\n"), ("bin/worker", "#!/usr/bin/env ruby\nputs 1\n"), ("app.py", "a = 1\nprint(a)\n"), ("Cart.java", "class Cart {\n    int n = 1;\n}\n")]);
    for (file, line) in [("app.rb", 1), ("bin/worker", 1), ("app.py", 1), ("Cart.java", 1), ("api/cmd/shop/main.go", 3)] {
        open_go(&mut s, &root.join(file));
        let tab = s.state().active().unwrap().id();
        assert!(s.state().has_debug_column(tab) && s.disabled(CommandId::ToggleBreakpoint).is_none(), "{file}");
        s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
    }
    let delve = debug(&mut s, "api: shop");
    assert_eq!(delve.breakpoint_files(&root), ["api/cmd/shop/main.go"]);
    s.dispatch(Command::Launch { name: "App".into(), debug: true });
    let args: Vec<String> = s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let ruby = run_debug::AutoAdapter::serve(PathBuf::from(args.iter().find_map(|a| a.strip_prefix("--sock-path=")).unwrap()), root.join("app.rb"), true);
    wait(&mut s, "Ruby's", |_| ruby.commands().iter().any(|c| c == "configurationDone"));
    assert_eq!(ruby.breakpoint_lines(), [vec![2], vec![2]], "app.rb and bin/worker");

    // The switch is Ruby's: Go's own stops stay.
    let filters = || delve.asked("setExceptionBreakpoints").iter().map(|a| a["filters"].clone()).collect::<Vec<_>>();
    let always = json!(["unrecovered-panic", "runtime-fatal-throw"]);
    assert_eq!((s.disabled(CommandId::StopOnExceptions), filters()), (None, vec![always.clone()]));
    s.dispatch(Command::SetStopOnExceptions(true));
    wait(&mut s, "Ruby's filter", |_| ruby.commands().iter().filter(|c| *c == "setExceptionBreakpoints").count() == 2);
    assert_eq!(filters(), std::slice::from_ref(&always));
    s.dispatch(Command::SetBreakpointsMuted(true));
    wait(&mut s, "the program to run past them", |_| filters() == [always.clone(), json!([])]);
}

#[test]
fn panics_stop_whatever_the_switch_says() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    assert_eq!(s.disabled(CommandId::StopOnExceptions), Some("Go always stops at a panic that ends the program"));
    let delve = debug(&mut s, "api: shop");
    assert_eq!(delve.asked("setExceptionBreakpoints"), [json!({"filters": ["unrecovered-panic", "runtime-fatal-throw"]})]);
}

#[test]
fn run_to_cursor_is_refused_where_the_debugger_does_not_read() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[("app.rb", "a = 1\nputs a\n")]);
    let main = root.join("api/cmd/shop/main.go");
    let delve = debug(&mut s, "api: shop");
    delve.says("stopped", json!({"reason": "pause", "threadId": 1, "file": main, "line": 4}));
    wait(&mut s, "the stop", |s| at(s, &main, 4));
    open_go(&mut s, &root.join("app.rb"));
    s.dispatch(Command::Debug(DebugCommand::RunToCursor));
    assert_eq!(said(&s), "Delve does not stop in this kind of file");
    assert!(s.disabled(CommandId::Resume).is_none(), "still paused");
    open_go(&mut s, &main);
    s.dispatch(Command::Debug(DebugCommand::RunToCursor));
    wait(&mut s, "it to go on", |_| delve.asked("continue").len() == 1);
}

#[test]
fn debugged_go_tests_report_their_results() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    go_says(&root, "API server listening at: /run/1.sock
>=== RUN   TestTotal
>=== RUN   TestTotal/two_prices
    cart_test.go:5: got 1, want 3
>--- FAIL: TestTotal/two_prices (0.00s)
>--- FAIL: TestTotal (0.00s)
>FAIL
");
    s.dispatch(Command::DebugTests(RunScope::Line(3)));
    let delve = running(&mut s);
    wait(&mut s, "its arguments", |_| lines(&root.join("told")).len() == 10);
    assert_eq!(lines(&root.join("told"))[..3], ["test", "./store", "--headless"]);
    assert_eq!(lines(&root.join("told"))[5..], ["--", "-test.v=test2json", "-test.count=1", "-test.run", "^TestTotal$/^two_prices$"]);
    delve.exits(1);
    settle(&mut s, |s| over(s) && !s.state().test_results().running());
    assert_eq!(marks(&s).iter().filter(|(_, c)| *c == '✗').map(|(l, _)| *l).collect::<Vec<_>>(), [2, 3]);
    assert!(s.state().messages.iter().any(|m| m.ends_with("go test: TestTotal/two_prices: 0 passed, 1 failed")), "{:?}", s.state().messages);
    // The folder's tests are several packages'.
    s.dispatch(Command::Launch { name: "api: go test".into(), debug: true });
    assert_eq!(said(&s), "Run Tests: Delve debugs the tests of one package: name it in the configuration");
    assert_eq!(run_tabs(&s).len(), 1, "no tab for it");
}

#[test]
fn a_go_program_without_delve_says_what_to_install() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    std::fs::remove_file(root.join("tools/dlv")).unwrap();
    let none = root.join("none");
    test_runs::provider_env(&mut s, &root, "gopls", json!({"PATH": root.join("tools"), "GOBIN": none, "GOPATH": none, "HOME": none}));
    s.dispatch(Command::Launch { name: "api: shop".into(), debug: true });
    assert_eq!(said(&s), "Debugging Go needs Delve");
    assert!(run_tabs(&s).is_empty() && s.state().debug().is_none());
}

/// A Go project without Delve, which Lenz could install.
fn without_delve(root: &Path) -> Session {
    let mut s = debug_project(root, &[]);
    std::fs::remove_file(root.join("tools/dlv")).unwrap();
    tool(&root.join("tools/curl"), &format!("echo fetched >> '{}/fetched'\nexit 1", root.display()));
    let none = root.join("none");
    test_runs::provider_env(&mut s, root, "gopls", json!({"PATH": root.join("tools"), "GOBIN": none, "GOPATH": none, "HOME": none}));
    s
}

#[test]
fn debugging_go_without_delve_offers_it() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = without_delve(&root);
    let before = s.language_server_control();
    assert!(before.action == CommandId::LanguageServer && s.disabled(CommandId::InstallMissing).is_some());
    assert!(!s.actions().iter().any(|a| a.id == CommandId::InstallMissing));
    for tests in [false, true] {
        s.dispatch(if tests { Command::DebugTests(RunScope::Line(3)) } else { Command::Launch { name: "api: shop".into(), debug: true } });
        assert_eq!(said(&s), if tests { "Run Tests: Debugging Go needs Delve" } else { "Debugging Go needs Delve" });
        let control = s.language_server_control();
        assert_eq!((control.label.as_str(), control.action, control.attention), ("Install Delve…", CommandId::InstallMissing, true));
        assert_eq!(s.disabled(CommandId::InstallMissing), None);
        assert!(s.actions().iter().any(|a| a.id == CommandId::InstallMissing), "in the menu while it is offered");
    }
    let crate::actions::CatalogAction::Command(open) = s.action(CommandId::InstallMissing) else { panic!() };
    s.dispatch(open);
    settle(&mut s, |s| s.state().tools().is_some_and(|page| !page.looking));
    let page = s.state().tools().unwrap();
    assert_eq!((page.rows[page.at].tool.id, s.installing()), ("delve", None));
    assert!(!root.join("fetched").exists(), "nothing is fetched before a press");
}

#[test]
fn an_offer_goes_with_its_message() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = without_delve(&root);
    let before = s.language_server_control().label;
    s.dispatch(Command::Launch { name: "api: shop".into(), debug: true });
    assert!(s.state().tool_offer().is_some());
    s.dispatch(Command::Notice("Something else".into()));
    assert_eq!((s.state().tool_offer(), s.language_server_control().label), (None, before.clone()));
    s.dispatch(Command::Launch { name: "api: shop".into(), debug: true });
    assert!(s.state().tool_offer().is_some());
    s.state.messages.clear();
    assert_eq!((s.state().tool_offer(), s.language_server_control().label), (None, before));
    // Without Go, Delve alone does not help, and what Lenz cannot fetch it explains.
    std::fs::remove_file(root.join("tools/curl")).unwrap();
    s.dispatch(Command::Launch { name: "api: shop".into(), debug: true });
    assert_eq!(s.state().tool_offer().map(|(id, label)| (id, label.to_owned())), Some(("delve", "How to install Delve…".to_owned())));
}

#[test]
fn a_go_programs_values_read_as_go() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let source = "package main\n\nfunc greet(v *visitor) string {\n\ttotal := price(v.name, \"total\") // self, v\n\treturn self.total(total)\n}\n";
    let mut s = debug_project(&root, &[("api/cmd/shop/greet.go", source)]);
    let greet = root.join("api/cmd/shop/greet.go");
    let delve = debug(&mut s, "api: shop");
    delve.says("stopped", json!({"reason": "breakpoint", "threadId": 1, "file": greet, "line": 4}));
    wait(&mut s, "the stop", |s| at(s, &greet, 4) && s.state().debug_pane().len() == 4);
    let tab = s.state().active().unwrap().id();

    // Beside the line, the names the frame has, as Delve wrote their values; asking is not needed.
    assert_eq!(s.state().inline_debug_values(tab, 3).as_deref(), Some("total = 3.75  v = *main.visitor {name: \"Ada  L\"}"));
    let line = |s: &Session, n: usize| s.state().current_source().unwrap().line_range(n).unwrap().start;
    let (at4, at5) = (line(&s, 3), line(&s, 4));
    assert!(s.state().debug_name_at(tab, at5 + 9).is_none(), "no name of the frame's");
    assert!(delve.asked("evaluate").is_empty());
    s.dispatch(Command::DocumentationAt { tab, offset: at4 + 2 });
    let shown = s.state().documentation().expect("total's value");
    assert!(shown.debug && format!("{:?}", shown.preview).contains("3.75"));

    // Its rows: the type only where the value does not say it, and the words that read a field.
    let row = |s: &Session, wanted: &str| s.state().debug_pane().iter().position(|r| matches!(r, PaneRow::Variable { name, .. } if name == wanted)).unwrap();
    let v = row(&s, "v");
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(v)));
    let PaneRow::Variable { key, tidy, .. } = s.state().debug_pane()[v].clone() else { unreachable!() };
    assert!(!tidy);
    s.dispatch(Command::Debug(DebugCommand::Toggle(key)));
    wait(&mut s, "its fields", |s| s.state().debug_pane().len() == 5);
    let name = row(&s, "name");
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(name)));
    assert_eq!(s.selected_debug_variable(), Some(("(*v).name".into(), Some("(*v).name".into()))));
    let result = row(&s, "~r0");
    s.dispatch(Command::Debug(DebugCommand::PaneSelect(result)));
    assert_eq!(s.selected_debug_variable(), Some(("~r0".into(), None)));
    assert!(s.disabled(CommandId::WatchDebugValue).is_some());

    // Its goroutines and frames.
    let rows: Vec<_> = (0..s.state().results().unwrap().hits().len()).filter_map(|i| s.state().debug_list_row(i)).collect();
    assert!(rows.iter().any(|r| matches!(r, DebugListRow::Threads { name, detail, .. } if name == "Go 1 main.main" && detail == "2 threads")), "{rows:?}");
    assert!(rows.iter().any(|r| matches!(r, DebugListRow::Frame { place, library: true, .. } if place == "net/http · server.go:3")), "{rows:?}");
}

#[test]
fn a_breakpoint_delve_refuses_says_why() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    open_go(&mut s, &root.join("api/cmd/shop/main.go"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(3) });
    let line = s.state().current_source().unwrap().line_range(3).unwrap().start;
    s.dispatch(Command::Select(Selection { anchor: line, head: line }));
    s.dispatch(Command::SetBreakpointCondition(Some("nope &&".into())));
    let _delve = debug(&mut s, "api: shop");
    let tab = s.state().active().unwrap().id();
    assert_eq!(s.state().debug_mark_tooltip(tab, 3).as_deref(), Some("Breakpoint when nope && (not set: 1:8: expected operand, found 'EOF'); click to remove"));
}

/// A module whose program ends itself with 3, and whose tests fail in one of two cases.
const MODULE: &[(&str, &str)] = &[
    ("go.mod", "module example.com/shop\n\ngo 1.21\n"),
    ("cmd/shop/main.go", "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t\"example.com/shop/store\"\n)\n\nvar version string\n\nfunc main() {\n\tfmt.Println(version, store.Total(2, 3))\n\tos.Exit(3)\n}\n"),
    ("store/store.go", "package store\n\nfunc Total(a, b int) int {\n\tsum := a + b\n\treturn sum\n}\n"),
    ("store/store_test.go", "package store\n\nimport \"testing\"\n\nfunc TestTotal(t *testing.T) {\n\tt.Run(\"right\", func(t *testing.T) {\n\t\tif Total(1, 2) != 3 {\n\t\t\tt.Error(\"no\")\n\t\t}\n\t})\n\tt.Run(\"wrong\", func(t *testing.T) {\n\t\tif got := Total(1, 2); got != 4 {\n\t\t\tt.Errorf(\"got %d\", got)\n\t\t}\n\t})\n}\n"),
];

/// Go and Delve themselves: `LENZ_GO_TESTS=1` with `go` and `dlv` on `PATH`. The folder is opened through a link.
#[test]
fn the_delve_installed_debugs_a_program_and_its_tests() {
    if std::env::var_os("LENZ_GO_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let real = d.path().canonicalize().unwrap().join("real");
    let root = real.with_file_name("link");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    let run = "[[configuration]]\nname = \"Shop\"\nkind = \"go\"\npackage = \"./cmd/shop\"\nbuild_args = [\"-ldflags\", \"-X 'main.version=it is 2'\"]\n";
    let mut files = vec![("x.py", "def x(): pass\n"), (crate::run_config::FILE, run)];
    files.extend(MODULE);
    let mut s = project_with(&root, &files, "x.py");
    // As when the shell that Lenz was started from stands in the link.
    test_runs::provider_env(&mut s, &root, "gopls", json!({"PWD": root}));
    wait(&mut s, "the program", |s| s.state().runs.has("Shop"));
    let store = root.join("store/store.go");
    open_go(&mut s, &store);
    s.dispatch(Command::ToggleBreakpoint { line: Some(4) });
    let built = |s: &Session| s.launches.dir.as_ref().map_or(0, |dir| std::fs::read_dir(&dir.0).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("debug-")).count());
    // The first build of a machine takes long.
    let slow = |s: &mut Session, what: &str, done: &dyn Fn(&Session) -> bool| wait_for(s, 60, what, done);
    s.dispatch(Command::Launch { name: "Shop".into(), debug: true });
    slow(&mut s, "the stop", &|s| at(s, &store, 5) && s.state().debug().is_some_and(|d| d.debugger.variable_rows().iter().any(|r| r.name == "sum" && r.value == "5")));
    assert_eq!((s.state().tabs.iter().filter(|t| t.source.ends_with("store.go")).count(), built(&s)), (1, 1), "what it built");
    s.dispatch(Command::Debug(DebugCommand::Resume));
    slow(&mut s, "its end", &over);
    assert_eq!((said(&s), built(&s)), ("Debug Shop ended: Exited with status 3", 0));
    s.dispatch(Command::ToggleBreakpoint { line: Some(4) });
    // Its tests, from their buttons, at a breakpoint of theirs.
    let test = root.join("store/store_test.go");
    open_go(&mut s, &test);
    s.dispatch(Command::ToggleBreakpoint { line: Some(12) });
    s.dispatch(Command::DebugTests(RunScope::Line(4)));
    slow(&mut s, "the test's stop", &|s| at(s, &test, 13));
    s.dispatch(Command::Debug(DebugCommand::Resume));
    slow(&mut s, "its end", &|s| over(s) && !s.state().test_results().running());
    assert_eq!(marks(&s).iter().filter(|(_, c)| *c == '✗').map(|(l, _)| *l).collect::<Vec<_>>(), [4, 10]);
    assert!(s.state().messages.iter().any(|m| m.ends_with("1 passed, 1 failed")), "{:?}", s.state().messages);
    assert_eq!(built(&s), 0);
}

#[test]
fn a_rails_app_and_a_go_service_side_by_side() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    tool(&root.join("backend/bin/rails"), "exit 0");
    tool(&root.join("tools/rdbg"), &format!("while [ ! -e '{}/web.done' ]; do sleep 0.02; done", root.display()));
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    let run = format!("[[configuration]]\nname = \"Shop\"\nkind = \"go\"\ncwd = \"api\"\npackage = \"./cmd/shop\"\n\n[[configuration]]\nname = \"Web\"\nkind = \"rails-server\"\ncwd = \"backend\"\nenv = {{ PATH = \"{path}\" }}\n\n[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Web\", \"Shop\"]\n");
    let ruby_file = root.join("backend/app/post.rb");
    let mut s = debug_project(&root, &[(crate::run_config::FILE, &run), ("backend/config/application.rb", "module Backend; end\n"), ("backend/app/post.rb", "a = 1\nputs a\n")]);
    let main = root.join("api/cmd/shop/main.go");
    wait(&mut s, "both projects", |s| s.state().runs.has("backend: Rails console"));
    let listed: Vec<String> = run_debug::choices(&mut s, crate::navigation::Scope::Configurations).into_iter().map(|r| r.label).collect();
    for name in ["Shop", "Web", "Both", "api: shop", "backend: Rails console"] { assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}") }
    s.dispatch(Command::CloseSearchEverywhere);
    for (file, line) in [(&ruby_file, 1), (&main, 3)] {
        open_go(&mut s, file);
        s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
    }

    // One command debugs both, each under its own debugger with its own breakpoints.
    s.dispatch(Command::Launch { name: "Both".into(), debug: true });
    assert!(said(&s).starts_with("debugging Web · debugging Shop"), "{}", said(&s));
    wait(&mut s, "both sessions", |s| s.state().debug_sessions().len() == 2);
    let sockets: Vec<(String, PathBuf)> = s.state().terminal().tabs().iter().filter_map(|t| {
        let args: Vec<String> = t.program()?.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        Some((t.label().to_owned(), args.iter().find_map(|a| a.strip_prefix("--sock-path=").or(a.strip_prefix("--listen=unix:"))).map(PathBuf::from)?))
    }).collect();
    let [(web, web_socket), (shop, shop_socket)] = &sockets[..] else { panic!("{sockets:?}") };
    assert_eq!((web.as_str(), shop.as_str()), ("Debug Web", "Debug Shop"));
    let ruby = run_debug::AutoAdapter::serve(web_socket.clone(), ruby_file.clone(), true);
    let delve = Delve::at(shop_socket.clone());
    ruby.stops.send(2).unwrap();
    wait(&mut s, "Ruby's stop", |s| at(s, &ruby_file, 2));
    wait(&mut s, "Delve to have the breakpoints", |_| !delve.breakpoint_files(&root).is_empty());
    delve.says("stopped", json!({"reason": "breakpoint", "threadId": 1, "file": main, "line": 4}));
    wait(&mut s, "both paused", |s| s.state().debug_sessions().iter().all(|r| r.title.starts_with("Paused")));
    assert_eq!((ruby.breakpoint_lines(), delve.breakpoint_files(&root)), (vec![vec![2]], vec!["api/cmd/shop/main.go".to_owned()]));

    // The picker shows each where it is.
    let ids: Vec<(String, u64)> = s.state().debug_sessions().into_iter().map(|r| (r.label, r.id)).collect();
    for (label, id) in &ids {
        s.dispatch(Command::Debug(DebugCommand::ShowSession(*id)));
        let (file, line) = if label.contains("Shop") { (&main, 4) } else { (&ruby_file, 2) };
        wait(&mut s, label, |s| at(s, file, line));
    }
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both to be told", |_| ruby.commands().iter().any(|c| c == "disconnect") && delve.asked("disconnect").len() == 1);
    std::fs::write(root.join("web.done"), "").unwrap();
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2));
    assert!(!delve.left());
}
