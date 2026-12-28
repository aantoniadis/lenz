//! The client against Python's real debugger, debugpy, whose adapter it starts as Lenz does. Opt-in:
//! `LENZ_PYTHON_TESTS=<an interpreter with debugpy, pytest, pytest-xdist, pytest-cov and Django> cargo test -p debug-core
//! --test debugpy`. Without it the tests say so and pass.
#![cfg(unix)]

use std::{
    ffi::OsString,
    io::{BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

use debug_core::{Adapter, Answer, Connection, ConsoleKind, Debugger, Incoming, Paths, Slot, Spec, Status, Step, wire};
use serde_json::{Value, json};

static DEBUGPY: Adapter = Adapter {
    id: "debugpy", begin: "launch", attach: || json!({}), lingers: true, name: "debugpy", update: "update it", threads: "it is running", terminal: true, no_errors: Some(&["SystemExit", "Skipped", "SkipTest", "XFailed", "CancelledError"]), one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    launch: |p| {
        let shown = json!({"special": "hide", "function": "hide", "class": "hide", "protected": "inline"});
        let mut args = json!({"console": "integratedTerminal", "subProcess": false, "redirectOutput": false, "justMyCode": false, "variablePresentation": shown});
        if p.opened != p.real { args["pathMappings"] = json!([{"localRoot": p.opened, "remoteRoot": p.real}]) }
        args
    },
};
/// Lenz's own lines.
const ADAPTER: &str = include_str!("../../code-core/src/run_config/debugpy_adapter.py");
const PLUGIN: &str = concat!(include_str!("../../code-core/src/test_report/lenz_python.py"), include_str!("../../code-core/src/test_report/lenz_pytest.py"));

const APP: &str = "import json
import sys
import time


class Visitor:
    def __init__(self, name):
        self.name = name
        self.tags = {\"a\": 1}


def greet(v, n):
    line = \"hello \" + v.name
    return line


def main():
    v = Visitor(\"Ada\")
    for i in range(5):
        greet(v, i)
    if \"boom\" in sys.argv:
        json.loads(\"[1\")
    while \"serve\" in sys.argv:
        time.sleep(0.02)
    print(json.dumps([v.name]))
    sys.exit(3)


main()
";

struct Run {
    d: Debugger,
    c: Option<Connection>,
    rx: mpsc::Receiver<Incoming>,
    /// What the adapter asked a terminal for.
    program: Option<Child>,
    dir: tempfile::TempDir,
    /// The project's folder as it was opened: a link to the real one.
    root: PathBuf,
    env: Vec<(&'static str, OsString)>,
}

impl Run {
    /// `launch` of a project of `files` with the variables `env`; `None` unless asked for.
    fn start(files: &[(&str, &str)], launch: Value, env: impl FnOnce(&Path) -> Vec<(&'static str, OsString)>, prepare: impl FnOnce(&mut Debugger, &Path)) -> Option<Self> {
        let Some(python) = std::env::var_os("LENZ_PYTHON_TESTS") else {
            eprintln!("skipped: set LENZ_PYTHON_TESTS to an interpreter with debugpy");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap().join("real");
        let root = real.with_file_name("link");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &root).unwrap();
        for (file, text) in files {
            let file = real.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let env: Vec<(&str, OsString)> = env(&root).into_iter().chain([("LENZ_PROCESS_OF", dir.path().into())]).collect();
        let (tx, rx) = mpsc::channel();
        let mut adapter = Command::new(&python);
        adapter.args(["-c", ADAPTER]).current_dir(&root).envs(env.iter().cloned());
        let c = Connection::spawn(adapter, move |m| { let _ = tx.send(m); }).unwrap();
        let mut program = json!({"python": [python.to_string_lossy()], "cwd": root, "args": []});
        for (key, value) in launch.as_object().unwrap() { program[key] = value.clone() }
        if let Some(script) = launch["program"].as_str() { program["program"] = json!(root.join(script)) }
        let mut d = Debugger::new(&DEBUGPY, &Paths { opened: root.clone(), real }, program);
        d.set_exception_filters(vec!["userUnhandled".into()]);
        prepare(&mut d, &root);
        Some(Self { d, c: Some(c), rx, program: None, dir, root, env })
    }

    /// `app.py` with argument `arg`, and `at` its breakpoints.
    fn app(arg: &str, at: Vec<Spec>) -> Option<Self> {
        Self::start(&[("app.py", APP)], json!({"program": "app.py", "args": [arg]}), |_| Vec::new(), |d, root| d.set_breakpoints(&root.join("app.py"), at))
    }

    fn until(&mut self, what: &str, done: impl Fn(&Debugger) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        self.flush();
        while !done(&self.d) {
            match self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Incoming::Message(m)) => self.d.handle(&m),
                Ok(Incoming::Closed { said, .. }) => { eprintln!("the adapter said: {said}"); self.d.closed() }
                Err(_) => panic!("timed out waiting for {what}; status {:?}, console: {:?}", self.d.status(), self.d.console().collect::<Vec<_>>()),
            }
            if let Some(run) = self.d.take_run() {
                let mut args = run.args.into_iter();
                let program = Command::new(args.next().unwrap()).args(args).current_dir(run.cwd.unwrap()).envs(self.env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
                self.program = Some(program.unwrap());
                self.d.ran(Ok(None));
            }
            self.flush();
        }
    }

    fn flush(&mut self) {
        for m in self.d.take_outbox() { let _ = self.c.as_ref().unwrap().send(&m); }
    }

    fn stops_at(&mut self, file: &str, line: u32) {
        self.until(&format!("the stop at line {line} of {file}"), |d| d.selected_frame().is_some_and(|f| f.line == line) && d.variable_rows().iter().any(|r| r.depth > 0));
        assert_eq!(self.d.selected_frame().unwrap().path.as_deref(), Some(self.root.join(file).as_path()), "the file as it was opened");
    }

    /// The value of `expression` where it is stopped.
    fn value(&mut self, expression: &str) -> String {
        self.d.inspect(Slot::Line, expression);
        self.until(expression, |d| d.inspected(Slot::Line).is_some_and(|i| i.answer != Answer::Asking));
        match &self.d.inspected(Slot::Line).unwrap().answer { Answer::Value { value, .. } => value.clone(), other => panic!("{expression}: {other:?}") }
    }

    /// The program ends with `code`; then the adapter goes with its connection, and nothing is left of either.
    fn ends(mut self, code: Option<i32>) {
        self.until("its end", |d| *d.status() == Status::Ended);
        if let Some(code) = code {
            assert_eq!(self.d.exit_code(), Some(i64::from(code)));
            assert_eq!(self.program.as_mut().unwrap().wait().unwrap().code(), Some(code), "the tab says the same");
        }
        self.c = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(program) = &mut self.program { let _ = program.try_wait(); }
            let left = processes(self.dir.path());
            if left.is_empty() { return }
            assert!(Instant::now() < deadline, "left: {left:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The processes that have the variable [`Run::start`] gives them all.
fn processes(of: &Path) -> Vec<String> {
    let mark = format!("LENZ_PROCESS_OF={}", of.display());
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    all.filter(|pid| std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|env| env.split(|b| *b == 0).any(|v| v == mark.as_bytes()))).collect()
}

/// The ports of this computer that processes `pids` listen on.
fn ports(pids: &[String]) -> Vec<u16> {
    let sockets: Vec<String> = pids.iter().flat_map(|pid| std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten())
        .filter_map(|fd| std::fs::read_link(fd.path()).ok()?.to_str()?.strip_prefix("socket:[")?.strip_suffix(']').map(str::to_owned)).collect();
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().flat_map(|table| std::fs::read_to_string(table).unwrap_or_default().lines().skip(1).filter_map(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        (f[3] == "0A" && sockets.iter().any(|s| s == f[9])).then(|| u16::from_str_radix(f[1].rsplit(':').next().unwrap(), 16).unwrap())
    }).collect::<Vec<_>>()).collect()
}

fn at(line: u32) -> Spec {
    Spec { line, ..Spec::default() }
}

#[test]
fn a_python_program_stops_steps_shows_its_values_and_says_its_own_exit() {
    let Some(mut run) = Run::app("", vec![at(13)]) else { return };
    let app = run.root.join("app.py");
    run.stops_at("app.py", 13);
    assert_eq!(run.d.breakpoints(&app)[0].verified, Some(true));
    let v = run.d.variable_rows().into_iter().find(|r| r.name == "v").unwrap();
    assert_eq!((v.kind.as_deref(), v.expression.as_deref()), (Some("Visitor"), Some("v")));
    run.d.toggle(&v.key);
    run.until("its fields", |d| d.variable_rows().iter().any(|r| r.name == "tags"));
    let tags = run.d.variable_rows().into_iter().find(|r| r.name == "tags").unwrap();
    // What the row says reads it is read again.
    assert_eq!((tags.expression.as_deref(), run.value("v.tags").as_str()), (Some("v.tags"), "{'a': 1}"));
    run.d.evaluate("nothing");
    run.until("the refusal", |d| d.console().any(|l| l.kind == ConsoleKind::Error));
    assert_eq!(run.d.console().next_back().unwrap().text, "NameError: name 'nothing' is not defined");
    run.d.evaluate("n = 41");
    run.until("the change", |d| d.variable_rows().iter().any(|r| r.name == "n" && r.value == "41"));
    run.d.add_watch("n + 1");
    run.until("the watch", |d| d.watches()[0].value.is_some());
    assert_eq!(run.d.watches()[0].value, Some(Ok("42".into())));

    assert!(run.d.step(Step::Over));
    run.stops_at("app.py", 14);
    assert!(run.d.variable_rows().iter().any(|r| r.name == "line" && r.value == "'hello Ada'"));
    run.d.set_breakpoints(&app, vec![at(20)]);
    assert!(run.d.step(Step::Out));
    run.until("the caller", |d| d.selected_frame().is_some_and(|f| f.name == "main"));
    assert!(run.d.resume());
    run.stops_at("app.py", 20);
    assert!(run.d.step(Step::Into));
    run.stops_at("app.py", 13);
    // Into a library, whose lines are shown as they are.
    run.d.set_breakpoints(&app, vec![at(25)]);
    assert!(run.d.resume());
    run.stops_at("app.py", 25);
    assert!(run.d.step(Step::Into));
    run.until("the library", |d| d.selected_frame().is_some_and(|f| f.name == "dumps"));
    assert!(run.d.selected_frame().unwrap().path.as_ref().unwrap().ends_with("json/__init__.py"));
    // `sys.exit` is no error to stop at.
    assert!(run.d.resume());
    run.ends(Some(3));
}

#[test]
fn a_condition_and_a_log_point_do_what_they_say() {
    let Some(mut run) = Run::app("", vec![Spec { condition: Some("n == 2".into()), ..at(13) }, Spec { log_message: Some("n is {n}".into()), ..at(14) }]) else { return };
    run.stops_at("app.py", 13);
    assert_eq!(run.value("n"), "2");
    assert_eq!(run.d.console().filter(|l| l.text.contains("n is")).count(), 2);
    // Stop while paused.
    run.d.disconnect(true);
    run.ends(None);
}

/// As the prompt for them says: `3` is the third hit only, `% 4` every fourth, `>= 5` from the fifth on.
#[test]
fn hit_counts_do_what_their_prompt_says() {
    let hits = |line, text: &str| Spec { hit_condition: Some(text.into()), ..at(line) };
    let Some(mut run) = Run::app("", vec![hits(13, "3"), hits(14, "% 4"), hits(20, ">= 5")]) else { return };
    let mut stops = Vec::new();
    for _ in 0..3 {
        run.until("a stop", |d| *d.status() == Status::Stopped && d.selected_frame().is_some());
        stops.push((run.d.selected_frame().unwrap().line, run.value(if run.d.selected_frame().unwrap().line == 20 { "i" } else { "n" })));
        assert!(run.d.resume());
        run.flush();
    }
    assert_eq!(stops, [(13, "2".into()), (14, "3".into()), (20, "4".into())]);
    run.ends(Some(3));
}

#[test]
fn an_error_shows_the_programs_own_frame() {
    let Some(mut run) = Run::app("boom", Vec::new()) else { return };
    run.stops_at("app.py", 22);
    assert!(run.d.selected_index() > 0 && run.d.frames()[0].subtle, "the library's come first");
    let stop = run.d.stop().unwrap();
    assert_eq!((stop.reason.as_str(), stop.description.as_deref()), ("exception", Some("JSONDecodeError: Expecting ',' delimiter: line 1 column 3 (char 2)")));
    assert!(run.d.resume());
    run.ends(Some(1));
}

#[test]
fn a_running_program_takes_breakpoints_pauses_and_stops() {
    let Some(mut run) = Run::app("serve", Vec::new()) else { return };
    let app = run.root.join("app.py");
    run.until("it to run", |d| *d.status() == Status::Running);
    run.d.set_breakpoints(&app, vec![at(24)]);
    run.stops_at("app.py", 24);
    run.d.set_breakpoints(&app, Vec::new());
    assert!(run.d.resume());
    run.flush();
    std::thread::sleep(Duration::from_millis(100));
    assert!(run.d.pause());
    run.until("the pause", |d| d.selected_frame().is_some());
    assert_eq!(run.d.selected_frame().unwrap().path, Some(app));
    assert!(run.d.resume());
    run.flush();
    // Stop while running.
    run.d.disconnect(true);
    run.ends(None);
}

#[test]
fn no_other_program_is_answered() {
    let Some(mut run) = Run::app("", vec![at(13)]) else { return };
    run.stops_at("app.py", 13);
    let all = processes(run.dir.path());
    if cfg!(target_os = "linux") { assert!(all.len() >= 3, "the adapter, the launcher and the program: {all:?}") }
    for port in ports(&all) {
        let Ok(mut stranger) = TcpStream::connect(("127.0.0.1", port)) else { continue };
        stranger.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let _ = wire::write_message(&mut stranger, &json!({"seq": 1, "type": "request", "command": "initialize", "arguments": {"adapterID": "x"}}));
        let mut heard = BufReader::new(stranger);
        while let wire::Read::Message(m) = wire::read_message(&mut heard, &mut 0) { assert!(m["type"] != "response" || m["success"] == false, "port {port}: {m}") }
    }
    assert!(run.d.failure().is_none());
    run.d.set_breakpoints(&run.root.join("app.py"), Vec::new());
    assert!(run.d.resume());
    run.ends(Some(3));
}

#[test]
fn a_project_whose_files_are_named_like_pythons_own_is_debugged() {
    let files = [("app.py", "word = \"mine\"\n\nprint(word)\n"), ("queue.py", "mine = 1\n"), ("json.py", "mine = 1\n"), ("socket.py", "mine = 1\n"), ("threading.py", "mine = 1\n")];
    let Some(mut run) = Run::start(&files, json!({"program": "app.py"}), |_| Vec::new(), |d, root| d.set_breakpoints(&root.join("app.py"), vec![at(3)])) else { return };
    run.stops_at("app.py", 3);
    assert_eq!(run.value("word"), "'mine'");
    assert!(run.d.resume());
    run.ends(Some(0));
}

#[test]
fn a_debugged_test_stops_whatever_the_projects_settings_turn_on() {
    let files = [("pytest.ini", "[pytest]\naddopts = -n2 --cov\n"), ("lenz/lenz_pytest.py", PLUGIN), ("shop.py", "def total(prices):\n    return sum(prices)\n"),
        ("tests/test_shop.py", "from shop import total\n\n\ndef test_total():\n    assert total([1, 2]) == 3\n\n\ndef test_wrong():\n    assert total([1, 2]) == 4\n")];
    let env = |root: &Path| vec![("PYTHONPATH", root.join("lenz").into()), ("PYTEST_PLUGINS", "lenz_pytest".into()), ("LENZ_TEST_DEBUG", "1".into()), ("LENZ_TEST_REPORT", root.join("report").into())];
    let Some(mut run) = Run::start(&files, json!({"module": "pytest", "args": ["tests/test_shop.py"]}), env, |d, root| d.set_breakpoints(&root.join("shop.py"), vec![at(2)])) else { return };
    run.stops_at("shop.py", 2);
    run.d.set_breakpoints(&run.root.join("shop.py"), Vec::new());
    assert!(run.d.resume());
    // The assertion that fails, in words without colours.
    run.stops_at("tests/test_shop.py", 9);
    assert_eq!(run.d.stop().unwrap().description.as_deref().map(|d| d.starts_with("AssertionError: assert 3 == 4")), Some(true), "{:?}", run.d.stop());
    assert!(run.d.resume());
    let report = run.root.join("report");
    run.until("its end", |d| *d.status() == Status::Ended);
    let results: Vec<Value> = std::fs::read_to_string(report).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).filter(|v: &Value| v["event"] == "example").collect();
    assert_eq!(results.iter().map(|r| (r["name"].as_str().unwrap(), r["status"].as_str().unwrap())).collect::<Vec<_>>(), [("test_total", "passed"), ("test_wrong", "failed")]);
    run.ends(Some(1));
}

#[test]
fn a_django_view_stops_and_answers() {
    let manage = "import sys

from django.conf import settings
from django.http import HttpResponse
from django.urls import path


def hello(request):
    word = \"hello\"
    return HttpResponse(word)


urlpatterns = [path(\"\", hello)]

if __name__ == \"__main__\":
    from django.core.management import execute_from_command_line

    settings.configure(DEBUG=True, ROOT_URLCONF=__name__, ALLOWED_HOSTS=[\"*\"], SECRET_KEY=\"x\")
    execute_from_command_line(sys.argv)
";
    let has = |python: OsString| Command::new(python).args(["-c", "import django"]).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if std::env::var_os("LENZ_PYTHON_TESTS").is_some_and(|python| !has(python)) { return eprintln!("skipped: this interpreter has no Django") }
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let launch = json!({"program": "manage.py", "args": ["runserver", port.to_string(), "--noreload"]});
    let Some(mut run) = Run::start(&[("manage.py", manage)], launch, |_| Vec::new(), |d, root| d.set_breakpoints(&root.join("manage.py"), vec![at(10)])) else { return };
    let page = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut server = loop {
            if let Ok(server) = TcpStream::connect(("127.0.0.1", port)) { break server }
            assert!(Instant::now() < deadline, "the server does not listen");
            std::thread::sleep(Duration::from_millis(50));
        };
        server.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
        let mut page = String::new();
        server.read_to_string(&mut page).unwrap();
        page
    });
    run.stops_at("manage.py", 10);
    assert_eq!(run.value("word"), "'hello'");
    assert!(run.d.resume());
    run.flush();
    assert!(page.join().unwrap().ends_with("hello"));
    run.d.disconnect(true);
    run.ends(None);
}
