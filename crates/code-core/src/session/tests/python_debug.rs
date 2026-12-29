//! Python programs and tests under debugpy, whose adapter the tests play: when the program gets its tab, what each of the
//! two is given, and how both end.

use super::*;
use super::test_runs::tests_ended;
use super::{python_tests::python_project, run_debug::{at, lines, run_tabs, said, wait}};
use crate::session::{DebugCommand, On, PaneRow, RunScope};
use serde_json::{Value, json};
use std::{fs::File, io::BufReader, os::unix::fs::PermissionsExt, sync::Mutex};

const SEED: &str = "def main():\n    total = 1\n    print(total)\n\nmain()\n";

/// The Python project with a configuration `seed`. Its Python stands in for debugpy's adapter, whose input and output the
/// test has ([`Debugpy`]), and for the program: it notes what it was given, reports what the file `out` holds and ends
/// with what the file `code` says.
pub(super) fn debug_project(root: &Path, more: &[(&str, &str)]) -> Session {
    let run = "[[configuration]]\nname = \"seed\"\nkind = \"python\"\nscript = \"seed.py\"\ncwd = \"api\"\nenv = { TOKEN = \"secret\" }\n";
    let mut files = vec![(crate::run_config::FILE, run), ("api/seed.py", SEED)];
    files.extend(more);
    let s = python_project(root, &files);
    stand_in(root, &root.join("api/.venv/bin/python"));
    s
}

/// A Python at `python` that stands in for debugpy's adapter and for the program, as [`debug_project`] says.
pub(super) fn stand_in(root: &Path, python: &Path) { stands_in(root, python, "-c", "*/launcher") }

/// The same for any debugger: `adapter` and `tab` are how the first argument of each looks to a shell.
pub(super) fn stands_in(root: &Path, program: &Path, adapter: &str, tab: &str) {
    std::fs::write(program, format!("#!/bin/sh
case \"$1\" in
{adapter})
  [ ! -e '{0}/broken' ] || {{ cat '{0}/broken' >&2; exit 1; }}
  echo $$ >> '{0}/adapters'; pwd > '{0}/adapter-at'; env > '{0}/adapter-env'
  for a in \"$@\"; do echo \"$a\" >> '{0}/adapter-args'; done
  exec 3<> '{0}/asked'
  cat '{0}/says' &
  cat >&3; kill $! 2> /dev/null; exit 0 ;;
{tab})
  for a in \"$@\"; do echo \"$a\" >> '{0}/tab'; done; env > '{0}/tab-env'
  [ ! -e '{0}/out' ] || cat '{0}/out' > \"$LENZ_TEST_REPORT\"
  echo .
  until [ -s '{0}/code' ]; do sleep 0.02; done
  code=$(cat '{0}/code'); rm '{0}/code'; exit \"$code\" ;;
*)
  env > '{0}/plain-env' ;;
esac
", root.display())).unwrap();
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
    pipes(root);
}

/// The two pipes of the next session: one that is ending still reads its own.
fn pipes(root: &Path) {
    let both = ["says", "asked"].map(|f| root.join(f));
    for pipe in &both { let _ = std::fs::remove_file(pipe); }
    assert!(std::process::Command::new("mkfifo").args(both).status().unwrap().success());
}

/// debugpy's adapter, for one session: it answers as the real one does, asks for the program's tab and notes what it is
/// asked.
pub(super) struct Debugpy {
    asked: Arc<Mutex<Vec<Value>>>,
    says: Arc<Mutex<Option<(File, i64)>>>,
    root: PathBuf,
}

impl Debugpy {
    pub(super) fn serve(root: &Path) -> Self {
        pipes(root);
        Self::answers(root)
    }

    /// [`Self::serve`] for an adapter that waits at its pipes already.
    fn answers(root: &Path) -> Self {
        let _ = std::fs::remove_file(root.join("tab"));
        let me = Self { asked: Arc::default(), says: Arc::default(), root: root.to_owned() };
        let (asked, says, root) = (me.asked.clone(), me.says.clone(), root.to_owned());
        std::thread::spawn(move || {
            // Each waits for the adapter to open the other end.
            *says.lock().unwrap() = Some((File::options().write(true).open(root.join("says")).unwrap(), 0));
            let mut input = BufReader::new(File::open(root.join("asked")).unwrap());
            let (mut launch, mut stop) = (Value::Null, json!({}));
            let say = |v: Value| Self::say(&says, v);
            let reply = |r: &Value, body: Value| say(json!({"type": "response", "request_seq": r["seq"], "command": r["command"], "success": true, "body": body}));
            while let debug_core::wire::Read::Message(m) = debug_core::wire::read_message(&mut input, &mut 0) {
                asked.lock().unwrap().push(m.clone());
                if m["type"] == "response" {
                    if m["success"] == true { say(json!({"type": "event", "event": "initialized"})) }
                    continue;
                }
                let body = match m["command"].as_str().unwrap() {
                    "initialize" => json!({"supportsConditionalBreakpoints": true}),
                    "launch" => {
                        launch = m.clone();
                        let a = &m["arguments"];
                        if root.join("refuses").exists() {
                            say(json!({"type": "response", "request_seq": m["seq"], "command": "launch", "success": false, "message": std::fs::read_to_string(root.join("refuses")).unwrap()}));
                            continue;
                        }
                        // LLDB's: its launcher, before the program that is built already.
                        if !a["initCommands"].is_null() {
                            let args = [json!(root.join("tools/lldb-dap")), "--comm-file".into(), "/a b/it's".into(), "--launch-target".into(), a["program"].clone()];
                            say(json!({"type": "request", "command": "runInTerminal", "arguments": {"kind": "integrated", "args": args, "cwd": a["cwd"]}}));
                            continue;
                        }
                        // js-debug's and Bun's: the command as it is, with a variable and without another.
                        if a["python"].is_null() {
                            let args: Vec<Value> = if a["args"].is_null() { std::iter::once(a["runtimeExecutable"].clone()).chain(a["runtimeArgs"].as_array().unwrap().clone()).collect() } else { a["args"].as_array().unwrap().clone() };
                            let options = format!("{} --require=its-own", a["env"]["NODE_OPTIONS"].as_str().unwrap_or_default());
                            say(json!({"type": "request", "command": "runInTerminal", "arguments": {"kind": "integrated", "args": args, "cwd": a["cwd"], "env": {"NODE_OPTIONS": options.trim(), "GONE": null}}}));
                            continue;
                        }
                        let python: Vec<Value> = a["python"].as_array().unwrap().clone();
                        let what = if a["module"].is_null() { vec![a["program"].clone()] } else { vec!["-m".into(), a["module"].clone()] };
                        let args: Vec<Value> = python.into_iter().chain(["/debugpy/launcher".into(), "9".into(), "--".into()]).chain(what).chain(a["args"].as_array().unwrap().clone()).collect();
                        say(json!({"type": "request", "command": "runInTerminal", "arguments": {"kind": "integrated", "args": args, "cwd": a["cwd"]}}));
                        continue;
                    }
                    // It stops at the first it was sent.
                    "setBreakpoints" => {
                        if stop["path"].is_null() { stop = json!({"path": m["arguments"]["source"]["path"], "line": m["arguments"]["breakpoints"][0]["line"]}) }
                        json!({"breakpoints": m["arguments"]["breakpoints"].as_array().unwrap().iter().map(|b| json!({"verified": true, "line": b["line"]})).collect::<Vec<_>>()})
                    }
                    "configurationDone" => { reply(&launch, Value::Null); Value::Null }
                    "threads" => json!({"threads": [{"id": 1, "name": "MainThread"}]}),
                    "stackTrace" => json!({"stackFrames": [{"id": 1, "name": "main", "line": stop["line"], "source": {"path": stop["path"]}}], "totalFrames": 1}),
                    "scopes" => json!({"scopes": [{"name": "Locals", "variablesReference": 2}]}),
                    "variables" if m["arguments"]["variablesReference"] == 3 => json!({"variables": [{"name": "0", "value": "'tea'", "type": "str", "evaluateName": "items[0]", "variablesReference": 0},
                        {"name": "len()", "value": "1", "type": "int", "evaluateName": "len(items)", "variablesReference": 0}]}),
                    "variables" => json!({"variables": [{"name": "total", "value": "1", "type": "int", "evaluateName": "total", "variablesReference": 0},
                        {"name": "items", "value": "['tea']", "type": "list", "evaluateName": "items", "variablesReference": 3}]}),
                    "disconnect" => {
                        reply(&m, Value::Null);
                        if m["arguments"]["terminateDebuggee"] == true {
                            std::fs::write(root.join("code"), "247").unwrap();
                            say(json!({"type": "event", "event": "exited", "body": {"exitCode": 247}}));
                            say(json!({"type": "event", "event": "terminated"}));
                        }
                        continue;
                    }
                    _ => Value::Null,
                };
                reply(&m, body);
            }
        });
        me
    }

    fn say(says: &Mutex<Option<(File, i64)>>, mut v: Value) {
        let mut says = says.lock().unwrap();
        let (out, seq) = says.as_mut().unwrap();
        *seq += 1;
        v["seq"] = json!(*seq);
        // Lenz may have closed it.
        let _ = debug_core::wire::write_message(out, &v);
    }

    pub(super) fn event(&self, event: &str, body: Value) { Self::say(&self.says, json!({"type": "event", "event": event, "body": body})) }

    /// The program ends itself with `code`; the adapter stays.
    pub(super) fn exits(&self, code: i32) {
        self.event("exited", json!({"exitCode": code}));
        self.event("terminated", json!({}));
        std::fs::write(self.root.join("code"), code.to_string()).unwrap();
    }

    /// The arguments of each `command` it was sent.
    pub(super) fn asked(&self, command: &str) -> Vec<Value> {
        self.asked.lock().unwrap().iter().filter(|r| r["command"] == command && r["type"] == "request").map(|r| r["arguments"].clone()).collect()
    }
}

/// Debugs `name` and waits until its program runs.
pub(super) fn debug(s: &mut Session, root: &Path, name: &str) -> Debugpy {
    let debugpy = Debugpy::serve(root);
    s.dispatch(Command::Launch { name: name.into(), debug: true });
    running(s);
    debugpy
}

fn running(s: &mut Session) {
    wait(s, "the configuration", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
}

pub(super) fn over(s: &Session) -> bool {
    s.disabled(CommandId::StopLaunch) == Some("Nothing is running")
}

/// Whether one of the adapters started is there still.
pub(super) fn left(root: &Path) -> bool {
    lines(&root.join("adapters")).iter().any(|pid| Path::new("/proc").join(pid).exists())
}

pub(super) fn all_go(s: &mut Session, root: &Path) {
    wait(s, "the adapters to go", |_| !left(root));
}

pub(super) fn holds(root: &Path, file: &str, line: &str) -> bool {
    lines(&root.join(file)).iter().any(|l| l == line)
}

#[test]
fn the_program_gets_its_tab_when_the_adapter_asks() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    s.dispatch(Command::Launch { name: "seed".into(), debug: true });
    assert_eq!(said(&s), "Debugging seed (Python: api/.venv/bin/python)");
    wait(&mut s, "the adapter", |_| lines(&root.join("adapters")).len() == 1);
    assert!(run_tabs(&s).is_empty() && s.running("seed").is_some());
    s.dispatch(Command::Launch { name: "seed".into(), debug: true });
    assert_eq!(said(&s), "“seed” is already running");
    // Stopped before that, it is over, and so is one whose window closes.
    s.dispatch(Command::StopLaunch(On::Focus));
    assert!(over(&s) && run_tabs(&s).is_empty());
    assert_eq!(said(&s), "Debug seed ended");
    all_go(&mut s, &root);
    s.dispatch(Command::Relaunch(On::Focus));
    wait(&mut s, "the adapter", |_| lines(&root.join("adapters")).len() == 2);
    // Rerun does not wait for a tab that never was.
    s.dispatch(Command::Relaunch(On::Focus));
    // The window closes before it hears of the connection.
    let until = std::time::Instant::now() + Duration::from_secs(5);
    let soon = |what: &str, done: &dyn Fn() -> bool| while !done() {
        assert!(std::time::Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    };
    soon("the next adapter", &|| lines(&root.join("adapters")).len() == 3 && !s.rx.is_empty());
    drop(s);
    soon("an adapter is left", &|| !left(&root));

    let _ = ["tab", "adapters"].map(|f| std::fs::remove_file(root.join(f)));
    let mut s = project(&root);
    let file = root.join("api/seed.py");
    open(&mut s, &file);
    let tab = s.state().active().unwrap().id();
    assert!(s.state().has_debug_column(tab));
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    let debugpy = debug(&mut s, &root, "seed");
    wait(&mut s, "the program", |s| run_tabs(s).iter().map(|(_, label, running)| (label.as_str(), *running)).collect::<Vec<_>>() == [("Debug seed", true)]);
    let script = file.to_string_lossy().into_owned();
    wait(&mut s, "its arguments", |_| lines(&root.join("tab")).len() == 4);
    assert_eq!(lines(&root.join("tab")), ["/debugpy/launcher", "9", "--", &script]);
    // The variables go to both, and are not said to the adapter.
    wait(&mut s, "its variables", |_| holds(&root, "tab-env", "TOKEN=secret"));
    assert!(holds(&root, "adapter-env", "TOKEN=secret"));
    let launch = &debugpy.asked("launch")[0];
    assert!(!launch.to_string().contains("secret") && launch.get("env").is_none(), "{launch}");
    assert_eq!((launch["program"].as_str(), launch.get("pathMappings")), (Some(&*script), None));
    assert_eq!(lines(&root.join("adapter-at")), [root.join("api").to_string_lossy()]);
    // Its output is the Debug window's, and it stops where it is told.
    assert!(s.state().debug_tabs(true).contains(&crate::session::DebugTab::Output));
    debugpy.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "the stop", |s| at(s, &file, 2));
}

#[test]
fn python_frames_say_their_library() {
    let root = Path::new("/work/shop");
    let place = |path: &str, line| crate::session::run_debug::frame_place(Some(Path::new(path)), line, Some(root), crate::run_config::python::DEBUGPY.library);
    for (path, line, shown) in [
        ("/work/shop/.venv/lib/python3.14/site-packages/django/core/handlers/base.py", 12, "django · base.py:12"),
        ("/usr/lib/python3/dist-packages/yaml.py", 4, "yaml · yaml.py:4"),
        ("/opt/py/lib/python3.14/json/decoder.py", 3, "json · decoder.py:3"),
        ("/opt/py/lib/python3.14/runpy.py", 88, "runpy · runpy.py:88"),
        ("/work/shop/cart.py", 2, "cart.py:2"),
        ("/work/shop/lib/python3.14/x.py", 2, "x.py:2"),
        ("/tmp/other/main.py", 5, "main.py:5"),
    ] { assert_eq!(place(path, line), shown, "{path}") }
}

#[test]
fn copy_name_uses_what_debugpy_calls_it() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    let file = root.join("api/seed.py");
    open(&mut s, &file);
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    let debugpy = debug(&mut s, &root, "seed");
    debugpy.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    let row = |s: &Session, wanted: &str| s.state().debug_pane().iter().position(|r| matches!(r, PaneRow::Variable { name, .. } if name == wanted));
    wait(&mut s, "its variables", |s| row(s, "items").is_some());
    let at = row(&s, "items").unwrap();
    let PaneRow::Variable { key, tidy, .. } = s.state().debug_pane()[at].clone() else { unreachable!() };
    assert!(!tidy);
    s.dispatch(Command::Debug(DebugCommand::Toggle(key)));
    wait(&mut s, "its first", |s| row(s, "0").is_some());
    let mut name = |wanted: &str| { let at = row(&s, wanted).unwrap(); s.dispatch(Command::Debug(DebugCommand::PaneSelect(at))); s.selected_debug_variable() };
    assert_eq!(name("0"), Some(("items[0]".into(), Some("items[0]".into()))));
    assert_eq!(name("len()"), Some(("len(items)".into(), Some("len(items)".into()))));
    assert_eq!(name("Locals"), None);
    // Its words for Evaluate are Python's.
    s.dispatch(Command::SearchEverywhere { scope: crate::navigation::Scope::Evaluate, query: String::new() });
    let hint = s.navigation_status();
    assert!(hint.ends_with("in the selected frame (`x = 1` changes a variable)"), "{hint}");
}

/// The project of [`debug_project`], opened again.
fn project(root: &Path) -> Session {
    project_with(root, &[], "x.rb")
}

fn open(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path) && s.state.active().is_some_and(|t| t.highlights.is_some()));
}

#[test]
fn a_missing_debugpy_is_said_and_no_tab_opens() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    for (words, why) in [
        ("ModuleNotFoundError: No module named 'debugpy'\n", "Debugging Python needs debugpy: run api/.venv/bin/python -m pip install debugpy"),
        ("AttributeError: module 'debugpy.adapter.clients' has no attribute 'serve'\n", debug_core::OPEN_PORT),
        ("Traceback (most recent call last):\nMemoryError\n\n", "debugpy did not start: MemoryError"),
        ("", "debugpy did not start"),
    ] {
        std::fs::write(root.join("broken"), words).unwrap();
        s.dispatch(Command::Launch { name: "seed".into(), debug: true });
        wait(&mut s, why, over);
        assert_eq!(said(&s), why);
        assert!(run_tabs(&s).is_empty(), "{why}");
        assert_eq!(s.state().debug().unwrap().debugger.console().filter(|l| l.text == why).count(), 1);
    }
    // Nor do tests stay marked as running.
    s.dispatch(Command::DebugTests(RunScope::File));
    wait(&mut s, "the tests", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug pytest: tests/shop/test_cart.py: no results reported (debugpy did not start)");
    assert!(run_tabs(&s).is_empty());
}

#[test]
fn a_version_of_debugpy_that_opens_a_port_is_stopped() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    let debugpy = debug(&mut s, &root, "seed");
    debugpy.event("debugpySockets", json!({"sockets": [{"host": "127.0.0.1", "port": 1, "internal": false}]}));
    wait(&mut s, "its end", over);
    assert_eq!(s.state().messages.iter().filter(|m| *m == debug_core::OPEN_PORT).count(), 1, "{:?}", s.state().messages);
    assert!(!run_tabs(&s)[0].2);
    all_go(&mut s, &root);
}

#[test]
fn a_tab_that_cannot_open_ends_the_session() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    // A program of the same name runs in that tab by the time the adapter asks.
    s.dispatch(Command::Launch { name: "seed".into(), debug: true });
    wait(&mut s, "the adapter", |_| lines(&root.join("adapters")).len() == 1);
    let sleeps = crate::terminal::Program { program: "sleep".into(), args: vec!["30".into()], env: Vec::new(), cwd: root.clone(), label: "seed".into(), tap: None };
    let (tab, _) = s.run_in_terminal(sleeps, &format!("lenz-run:{}:seed", root.display()), crate::terminal::Panel::Run).unwrap();
    let debugpy = Debugpy::answers(&root);
    wait(&mut s, "the refusal", over);
    assert_eq!(s.state().messages.iter().filter(|m| m.contains("seed is still running; stop it first")).count(), 1, "{:?}", s.state().messages);
    all_go(&mut s, &root);
    drop(debugpy);
    s.stop_terminal(tab);
    settle(&mut s, |s| !run_tabs(s)[0].2 && s.terminal_over(tab, 1).is_some());
    let _debugpy = Debugpy::serve(&root);
    s.dispatch(Command::Relaunch(On::Focus));
    running(&mut s);
    assert_eq!(run_tabs(&s).len(), 1);
}

#[test]
fn the_adapter_goes_when_the_program_ends() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    let debugpy = debug(&mut s, &root, "seed");
    debugpy.exits(3);
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug seed ended: Exited with status 3");
    all_go(&mut s, &root);
    // One that is stopped has no code of its own.
    let debugpy = Debugpy::serve(&root);
    s.dispatch(Command::Relaunch(On::Focus));
    running(&mut s);
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "its end", over);
    assert_eq!(debugpy.asked("disconnect")[0]["terminateDebuggee"], true);
    assert_eq!(said(&s), "Debug seed ended: Exited");
    all_go(&mut s, &root);
    // Nor does one whose tab closes keep its adapter.
    let _debugpy = debug(&mut s, &root, "seed");
    s.dispatch(Command::Terminal(crate::terminal::Command::Activate(run_tabs(&s)[0].0)));
    s.dispatch(Command::Terminal(crate::terminal::Command::Close));
    let ticket = s.state().terminal().prompt().unwrap().ticket;
    s.dispatch(Command::Terminal(crate::terminal::Command::Confirm { ticket, accept: true }));
    wait(&mut s, "its end", over);
    all_go(&mut s, &root);
}

#[test]
fn a_python_folder_opened_through_a_link_says_where_it_is() {
    let d = tempfile::tempdir().unwrap();
    let [real, link] = ["real", "link"].map(|name| d.path().canonicalize().unwrap().join(name));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut s = debug_project(&link, &[]);
    let seed = link.join("api/seed.py");
    open(&mut s, &seed);
    s.dispatch(Command::ToggleBreakpoint { line: Some(1) });
    let debugpy = debug(&mut s, &link, "seed");
    assert_eq!(debugpy.asked("launch")[0]["pathMappings"], json!([{"localRoot": link, "remoteRoot": real}]));
    assert_eq!(debugpy.asked("setBreakpoints")[0]["source"]["path"].as_str(), seed.to_str());
    debugpy.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "the stop", |s| at(s, &seed, 2));
    assert_eq!(s.state().tabs.iter().filter(|t| t.source.ends_with("seed.py")).count(), 1);
}

#[test]
fn debugged_python_tests_report_their_results() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    let result = |name: &str, status: &str| format!("{{\"event\":\"example\",\"file\":\"tests/shop/test_cart.py\",\"line\":8,\"name\":\"TestCart::{name}\",\"status\":\"{status}\"}}\n");
    std::fs::write(root.join("out"), result("test_total", "passed") + &result("test_tax", "failed")).unwrap();
    let debugpy = Debugpy::serve(&root);
    s.dispatch(Command::DebugTests(RunScope::Line(6)));
    assert!(s.state().test_results().running() && run_tabs(&s).is_empty());
    running(&mut s);
    wait(&mut s, "its arguments", |_| lines(&root.join("tab")).len() == 6);
    assert_eq!(lines(&root.join("tab")), ["/debugpy/launcher", "9", "--", "-m", "pytest", "tests/shop/test_cart.py::TestCart"]);
    // The plugin is told; the adapter has nothing of it.
    wait(&mut s, "its variables", |_| holds(&root, "tab-env", "LENZ_TEST_DEBUG=1"));
    assert!(holds(&root, "tab-env", "PYTEST_PLUGINS=lenz_pytest"));
    assert!(!lines(&root.join("adapter-env")).iter().any(|l| l.starts_with("LENZ_TEST") || l.contains("lenz_pytest") || l.contains("lenz-reporter")));
    debugpy.exits(1);
    settle(&mut s, |s| over(s) && !s.state().test_results().running());
    let tab = s.state().active().unwrap().id();
    let marks: Vec<(usize, char)> = s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect();
    assert_eq!(marks, [(3, '▶'), (6, '✗'), (7, '✓'), (10, '✗')]);
    assert!(s.state().messages.iter().any(|m| m == "Debug pytest: TestCart: 1 passed, 1 failed"), "{:?}", s.state().messages);
    all_go(&mut s, &root);
    // Run again, they are debugged again; stopped before their tab, they are over.
    s.dispatch(Command::Relaunch(On::Focus));
    wait(&mut s, "the adapter", |_| lines(&root.join("adapters")).len() == 2);
    assert!(s.state().test_results().running());
    s.dispatch(Command::StopTestRun);
    assert!(over(&s) && !s.state().test_results().running());
    all_go(&mut s, &root);
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    assert!(!lines(&root.join("plain-env")).iter().any(|l| l.starts_with("LENZ_TEST_DEBUG")) && holds(&root, "plain-env", "PYTEST_PLUGINS=lenz_pytest"));
}

/// With the installed debugpy and pytest, in a real terminal.
#[test]
fn the_installed_debugpy_debugs_a_script_and_a_test() {
    let Some(python) = std::env::var_os("LENZ_PYTHON_TESTS") else { return };
    let d = tempfile::tempdir().unwrap();
    let real = d.path().canonicalize().unwrap().join("real");
    let root = real.with_file_name("link");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    std::os::unix::fs::symlink(Path::new(&python).ancestors().nth(2).unwrap(), real.join(".venv")).unwrap();
    let seed = "import os\nimport sys\n\n\ndef main():\n    total = 1\n    print(total, os.environ[\"TOKEN\"], os.isatty(0))\n    sys.exit(3)\n\n\nmain()\n";
    let run = "[[configuration]]\nname = \"seed\"\nkind = \"python\"\nscript = \"seed.py\"\nenv = { TOKEN = \"secret\" }\n";
    let files = [(crate::run_config::FILE, run), (".gitignore", ".venv\n"), ("pyproject.toml", "[tool.pytest.ini_options]\naddopts = \"-n2 --cov\"\n"), ("seed.py", seed),
        ("tests/test_seed.py", "def test_total():\n    total = 1\n    assert total == 1\n\n\ndef test_wrong():\n    assert 1 == 2\n")];
    let mut s = project_with(&root, &files, "seed.py");
    let stops = |s: &mut Session, file: &str, line: usize| wait(s, "the stop", |s| at(s, &root.join(file), line) && s.state().debug().is_some_and(|d| d.debugger.variable_rows().iter().any(|r| r.name == "total" && r.value == "1")));
    s.dispatch(Command::ToggleBreakpoint { line: Some(6) });
    s.dispatch(Command::Launch { name: "seed".into(), debug: true });
    stops(&mut s, "seed.py", 7);
    s.dispatch(Command::Debug(DebugCommand::Resume));
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug seed ended: Exited with status 3");
    let shown: String = s.state().terminal().view(crate::terminal::Panel::Run).active().unwrap().frame().unwrap().cells.iter().map(|c| c.text.as_str()).collect();
    assert!(shown.contains("1 secret True"), "{shown}");

    open(&mut s, &root.join("tests/test_seed.py"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(2) });
    s.dispatch(Command::DebugTests(RunScope::File));
    stops(&mut s, "tests/test_seed.py", 3);
    s.dispatch(Command::Debug(DebugCommand::Resume));
    wait(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert!(s.state().messages.iter().any(|m| m == "Debug pytest: tests/test_seed.py: 1 passed, 1 failed"), "{:?}", s.state().messages);
    // Stopped while it is paused.
    s.dispatch(Command::Relaunch(On::Focus));
    stops(&mut s, "tests/test_seed.py", 3);
    s.dispatch(Command::StopLaunch(On::Focus));
    wait(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
}

/// With the installed debugpy and pytest: Stop on Exceptions passes by how tests are skipped and how tasks end.
#[test]
fn the_installed_debugpy_stops_at_no_exception_that_is_no_error() {
    let Some(python) = std::env::var_os("LENZ_PYTHON_TESTS") else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::os::unix::fs::symlink(Path::new(&python).ancestors().nth(2).unwrap(), root.join(".venv")).unwrap();
    let test = "import asyncio\nimport unittest\n\nimport pytest\n\n\nclass TestLater(unittest.TestCase):\n    def test_a(self):\n        self.skipTest(\"later\")\n\n    def test_b(self):\n        raise unittest.SkipTest(\"later\")\n\n\n\
        async def slow():\n    await asyncio.sleep(9)\n\n\nasync def waits():\n    try:\n        await asyncio.wait_for(slow(), 0.01)\n    except asyncio.TimeoutError:\n        return 1\n\n\n\
        def test_times_out():\n    assert asyncio.run(waits()) == 1\n\n\ndef test_skips():\n    pytest.skip(\"later\")\n\n\ndef test_wrong():\n    raise NotImplementedError\n";
    let mut s = project_with(&root, &[(".gitignore", ".venv\n"), ("pyproject.toml", ""), ("test_ends.py", test)], "test_ends.py");
    let wrong = test.lines().count();
    s.dispatch(Command::SetStopOnExceptions(true));
    s.dispatch(Command::DebugTests(RunScope::File));
    wait(&mut s, "a stop", |s| s.state().debug().is_some_and(|d| d.debugger.stop().is_some()));
    assert_eq!(s.state().debug().unwrap().debugger.stop().unwrap().description.as_deref(), Some("NotImplementedError"));
    wait(&mut s, "its line", |s| at(s, &root.join("test_ends.py"), wrong));
    s.dispatch(Command::Debug(DebugCommand::Resume));
    wait(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert!(s.state().messages.iter().any(|m| m == "Debug pytest: test_ends.py: 1 passed, 1 failed, 3 skipped"), "{:?}", s.state().messages);
}

/// With the installed debugpy, and Django where there is one.
#[test]
fn the_installed_debugpy_debugs_unittest_and_django() {
    let Some(python) = std::env::var_os("LENZ_PYTHON_TESTS") else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::os::unix::fs::symlink(Path::new(&python).ancestors().nth(2).unwrap(), root.join(".venv")).unwrap();
    let test = |first: &str, base: &str| format!("{first}\n\nclass CartTest({base}):\n    def test_total(self):\n        total = 1\n        self.assertEqual(total, 1)\n\n    def test_wrong(self):\n        self.assertEqual(1, 2)\n");
    let (plain, django) = (test("import unittest", "unittest.TestCase"), test("from django.test import SimpleTestCase", "SimpleTestCase"));
    // Of two functions with the same text debugpy takes one for the other.
    let other = django.replace("total", "sum");
    let run = "[[configuration]]\nname = \"web\"\nkind = \"django-test\"\ncwd = \"web\"\nargs = [\"--parallel\", \"2\"]\n";
    let files = [(crate::run_config::FILE, run), (".gitignore", ".venv\n"), ("pyproject.toml", ""), ("tests/test_cart.py", &*plain),
        ("web/manage.py", super::python_tests::MANAGE), ("web/settings.py", "SECRET_KEY = 'x'\nINSTALLED_APPS = []\nDATABASES = {}\n"), ("web/shop/__init__.py", ""), ("web/shop/tests.py", &*other), ("web/shop/test_more.py", &*django)];
    let mut s = project_with(&root, &files, "tests/test_cart.py");
    super::python_tests::choose_runner(&mut s, &root, "unittest");
    let stops = |s: &mut Session, file: &str| wait(s, "the stop", |s| at(s, &root.join(file), 6) && s.state().debug().is_some_and(|d| d.debugger.variable_rows().iter().any(|r| r.name == "total" && r.value == "1")));
    let ends = |s: &mut Session, said: &str| {
        s.dispatch(Command::Debug(DebugCommand::Resume));
        wait(s, "its end", |s| over(s) && !s.state().test_results().running());
        assert!(s.state().messages.iter().any(|m| m == said), "{:?}", s.state().messages);
    };
    s.dispatch(Command::ToggleBreakpoint { line: Some(5) });
    s.dispatch(Command::DebugTests(RunScope::File));
    stops(&mut s, "tests/test_cart.py");
    ends(&mut s, "Debug unittest: tests/test_cart.py: 1 passed, 1 failed");
    if !Path::new(&python).with_file_name("django-admin").is_file() { return }
    // Without a process of its own for each file, where nothing would stop.
    open(&mut s, &root.join("web/shop/test_more.py"));
    s.dispatch(Command::ToggleBreakpoint { line: Some(5) });
    s.dispatch(Command::Launch { name: "web".into(), debug: true });
    stops(&mut s, "web/shop/test_more.py");
    ends(&mut s, "Debug web: 2 passed, 2 failed");
}

#[test]
fn a_debugger_that_starts_the_tests_itself_says_so() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root, &[]);
    // Not even one that is not there is in its way.
    super::run_tools::begins(&mut s, &root, "python", "pytest", "uvx pytest");
    let debugpy = Debugpy::serve(&root);
    s.dispatch(Command::DebugTests(RunScope::Line(6)));
    running(&mut s);
    wait(&mut s, "its arguments", |_| lines(&root.join("tab")).len() == 6);
    assert_eq!(lines(&root.join("tab"))[2..], ["--", "-m", "pytest", "tests/shop/test_cart.py::TestCart"]);
    assert!(s.state().messages.iter().any(|m| m == "Debugging starts pytest itself, without “uvx pytest”"), "{:?}", s.state().messages);
    debugpy.exits(0);
    wait(&mut s, "its end", over);
    all_go(&mut s, &root);
    let own: Vec<&str> = crate::run_config::frameworks().filter(|k| k.tests.is_some_and(|t| t.starts.is_some())).filter(|k| crate::run_config::for_kind(k, &s.state.found).is_ok_and(|d| !d.any_command)).map(|k| k.id).collect();
    assert_eq!(own, ["rspec", "minitest", "go-test", "pytest", "unittest", "django-test"]);
}
