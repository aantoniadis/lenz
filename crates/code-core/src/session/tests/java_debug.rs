//! Java under the debugger: with a JDT LS and a java-debug that the tests play, and with the real ones, Maven and Gradle.
use super::*;
use super::{java_tests::java_project, run_debug::{at, choices, lines, run_tabs, said, wait, wait_for}};
use crate::{semantics::{Status, java_debug::StandIn}, session::{DebugCommand, DebugListRow, DebugMark, On, RunScope}};
use debug_core::Status as Now;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, io::BufReader, os::unix::net::UnixStream, sync::Mutex};

const RUN: &str = "[[configuration]]\nname = \"Web\"\nkind = \"maven\"\ncwd = \"api/app\"\ngoals = [\"spring-boot:run\"]\n\n[[configuration]]\nname = \"Jobs\"\nkind = \"gradle\"\ncwd = \"jobs\"\ntasks = [\"run\"]\n\n[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Web\", \"Jobs\"]\n";
const PAGE: &str = "package web;\n\nclass Page {\n    int total() {\n        int n = 1;\n        return n;\n    }\n}\n";

/// The Java project with configurations, whose build tools run while there is a file `wait`, and a JDT LS for each build.
pub(super) fn debug_project(root: &Path, more: &[(&str, &str)]) -> (Session, Jdtls, Jdtls) {
    let mut files = vec![(crate::run_config::FILE, RUN), ("wait", ""), ("api/app/src/main/java/web/Page.java", PAGE)];
    files.extend(more);
    let mut s = java_project(root, &files);
    java_debug_set(&mut s, root, json!("/java-debug.jar"));
    let (api, jobs) = (Jdtls::serve(&mut s, &root.join("api"), Status::Ready), Jdtls::serve(&mut s, &root.join("jobs"), Status::Ready));
    (s, api, jobs)
}

pub(super) fn java_debug_set(s: &mut Session, root: &Path, jar: Value) {
    let file = root.join("config/lenz-code/providers.json");
    let mut settings: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    settings["providers"]["jdtls"]["debugger"] = jar;
    std::fs::write(file, settings.to_string()).unwrap();
    s.state.semantics.reload_runtime("jdtls");
}

/// Eclipse JDT LS for one build, as far as debugging needs it.
pub(super) struct Jdtls {
    server: StandIn,
    tx: async_channel::Sender<Completion>,
    asked: RefCell<Vec<Value>>,
}

impl Jdtls {
    fn serve(s: &mut Session, root: &Path, status: Status) -> Self {
        Self { server: s.state.semantics.stand_in(root, status), tx: s.tx.clone(), asked: RefCell::default() }
    }

    /// The debuggers it was asked for, each with the file or folder of its program, below `root`.
    pub(super) fn asked(&self, root: &Path) -> Vec<String> {
        self.asked.borrow_mut().extend(self.server.sent().into_iter().filter(|m| ["workspace/executeCommand", "$/cancelRequest", "java/classFileContents"].contains(&m["method"].as_str().unwrap_or_default())));
        self.asked.borrow().iter().map(|m| match m["params"]["arguments"][1].as_str() {
            Some(at) => at.strip_prefix(&format!("file://{}/", root.display())).unwrap().to_owned(),
            None => m["params"]["uri"].as_str().unwrap_or("cancelled").into(),
        }).collect()
    }

    fn answer(&self, n: usize, what: &str, answer: Value) {
        let message = json!({ "jsonrpc": "2.0", "id": self.asked.borrow()[n]["id"], what: answer });
        self.tx.send_blocking(Completion::Semantic(semantics::Event::Message { session: self.server.session, message })).unwrap();
    }

    /// It opens the debugger it was asked for as the `n`th, at `port`.
    pub(super) fn opens(&self, root: &Path, n: usize, port: u16) -> JavaDebug {
        let asked = self.asked(root);
        assert!(n < asked.len(), "{asked:?}");
        let java = JavaDebug::serve(Path::new(self.asked.borrow()[n]["params"]["arguments"][0].as_str().unwrap()));
        self.answer(n, "result", json!({ "port": port, "project": "app" }));
        java
    }
}

/// java-debug, for one session: it answers as the real one does and notes what it is asked.
pub(super) struct JavaDebug {
    asked: Arc<Mutex<Vec<Value>>>,
    says: Arc<Mutex<(UnixStream, i64)>>,
    /// Where each thread stopped.
    places: Arc<Mutex<BTreeMap<i64, (PathBuf, u32)>>>,
}

impl JavaDebug {
    fn serve(socket: &Path) -> Self {
        let stream = UnixStream::connect(socket).unwrap();
        let me = Self { asked: Arc::default(), says: Arc::new(Mutex::new((stream.try_clone().unwrap(), 0))), places: Arc::default() };
        let (asked, says, places) = (me.asked.clone(), me.says.clone(), me.places.clone());
        std::thread::spawn(move || {
            let mut input = BufReader::new(stream);
            while let debug_core::wire::Read::Message(m) = debug_core::wire::read_message(&mut input, &mut 0) {
                asked.lock().unwrap().push(m.clone());
                let place = m["arguments"]["threadId"].as_i64().and_then(|t| places.lock().unwrap().get(&t).cloned());
                let body = match m["command"].as_str().unwrap() {
                    "initialize" => json!({"supportsConditionalBreakpoints": true}),
                    // Until a program comes.
                    "attach" => continue,
                    "setBreakpoints" => json!({"breakpoints": m["arguments"]["breakpoints"].as_array().unwrap().iter().map(|b| json!({"verified": true, "line": b["line"]})).collect::<Vec<_>>()}),
                    "threads" => json!({"threads": [{"id": 1, "name": "Thread [main]"}, {"id": 2, "name": "Thread [http-1]"}, {"id": 3, "name": "Thread [Cleaner]"}]}),
                    "stackTrace" => { let (path, line) = place.unwrap(); json!({"stackFrames": [{"id": 1, "name": "Page.total()", "line": line, "source": {"path": path}}], "totalFrames": 1}) }
                    "scopes" => json!({"scopes": [{"name": "Local", "variablesReference": 2}]}),
                    "variables" => json!({"variables": [{"name": "n", "value": "1", "type": "int", "evaluateName": "n", "variablesReference": 0}]}),
                    _ => Value::Null,
                };
                Self::reply(&says, &m, body);
            }
        });
        me
    }

    fn reply(says: &Mutex<(UnixStream, i64)>, r: &Value, body: Value) { Self::say(says, json!({"type": "response", "request_seq": r["seq"], "command": r["command"], "success": true, "body": body})) }

    fn say(says: &Mutex<(UnixStream, i64)>, mut v: Value) {
        let mut says = says.lock().unwrap();
        says.1 += 1;
        v["seq"] = json!(says.1);
        // Lenz may have closed it.
        let _ = debug_core::wire::write_message(&mut says.0, &v);
    }

    fn event(&self, event: &str, body: Value) { Self::say(&self.says, json!({"type": "event", "event": event, "body": body})) }

    /// A program connects to the port, and runs once Lenz told of its breakpoints.
    pub(super) fn comes(&self, s: &mut Session) {
        wait(s, "attach", |_| !self.asked("attach").is_empty());
        let attach = self.asked.lock().unwrap().iter().find(|r| r["command"] == "attach").unwrap().clone();
        Self::reply(&self.says, &attach, Value::Null);
        self.event("initialized", json!({}));
        wait(s, "the configuration", |_| !self.asked("configurationDone").is_empty());
    }

    /// `thread` stops at `line` of `file`, and only that one.
    pub(super) fn stops(&self, thread: i64, file: &Path, line: u32) {
        self.places.lock().unwrap().insert(thread, (file.to_owned(), line));
        self.event("stopped", json!({"reason": "breakpoint", "threadId": thread, "allThreadsStopped": false}));
    }

    /// The program is over.
    pub(super) fn ends(&self) {
        self.event("exited", json!({"exitCode": 0}));
        self.event("terminated", json!({}));
    }

    /// The arguments of each `command` it was sent.
    pub(super) fn asked(&self, command: &str) -> Vec<Value> {
        self.asked.lock().unwrap().iter().filter(|r| r["command"] == command).map(|r| r["arguments"].clone()).collect()
    }
}

fn now(s: &Session) -> Now { s.state().debug().unwrap().debugger.status().clone() }

fn over(s: &Session) -> bool { s.disabled(CommandId::StopLaunch).is_some() }

pub(super) fn console(s: &Session) -> Vec<String> { s.state().debug().unwrap().debugger.console().map(|l| l.text.clone()).collect() }

const AGENT: &str = "-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:";

#[test]
fn a_java_program_gets_its_tab_when_the_debugger_is_ready() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, jobs) = debug_project(&root, &[]);
    let page = root.join("api/app/src/main/java/web/Page.java");
    java_tests::open(&mut s, &page);
    s.dispatch(Command::ToggleBreakpoint { line: Some(4) });
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: "Both".into(), debug: true });
    assert_eq!(said(&s), "debugging Web · debugging Jobs");
    assert_eq!((api.asked(&root), jobs.asked(&root)), (vec!["api/app".to_owned()], vec!["jobs".to_owned()]));
    assert_eq!((run_tabs(&s), s.disabled(CommandId::ShowRunWindow)), (vec![], Some("The program is starting")));
    assert!(s.state().debug_sessions().iter().all(|r| r.title == "Starting…"), "{:?}", s.state().debug_sessions());
    // Typing, and what an editor asks meanwhile, cancel nothing.
    let tab = s.state().active().unwrap().id();
    for text in ["i", "n"] {
        let expected = s.state().view(tab).unwrap().snapshot().key();
        s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: text.into() }], kind: crate::text::EditKind::Paste });
    }
    s.dispatch(Command::Documentation);
    s.dispatch(Command::Definition { peek: false });
    assert_eq!((api.asked(&root).len(), jobs.asked(&root).len()), (1, 1));
    // The one that answers first starts first, with its own port.
    let gradle = jobs.opens(&root, 0, 40002);
    wait(&mut s, "its tab", |s| run_tabs(s).len() == 1);
    assert_eq!(run_tabs(&s)[0].1, "Debug Jobs");
    wait(&mut s, "its arguments", |_| lines(&root.join("ran")).last().is_some_and(|l| l == "-Dlenz.debug=40002"));
    let maven = api.opens(&root, 0, 40001);
    wait(&mut s, "the other tab", |s| run_tabs(s).len() == 2);
    wait(&mut s, "its arguments", |_| lines(&root.join("ran")).last().is_some_and(|l| *l == format!("-Dspring-boot.run.jvmArguments={AGENT}40001")));
    // Neither says that it runs before its program came.
    assert!(s.state().debug_sessions().iter().all(|r| r.title == "Starting…"), "{:?}", s.state().debug_sessions());
    maven.comes(&mut s);
    gradle.comes(&mut s);
    let attach = &maven.asked("attach")[0];
    assert_eq!((&attach["projectName"], &attach["hostName"], &attach["port"]), (&json!("app"), &json!("127.0.0.1"), &json!(40001)));
    assert_eq!((maven.asked("setBreakpoints")[0]["source"]["path"].as_str(), maven.asked("setExceptionBreakpoints")[0]["filters"].clone()), (page.to_str(), json!(["uncaught"])));
    // Only the first thread's stop is shown; the other's waits its turn.
    maven.stops(1, &page, 5);
    maven.stops(2, &page, 6);
    wait(&mut s, "the stop", |s| at(s, &page, 5) && now(s) == Now::Stopped);
    wait(&mut s, "the other thread's", |s| s.state().debug().unwrap().debugger.waiting().len() == 1);
    s.dispatch(Command::Debug(DebugCommand::Resume));
    wait(&mut s, "the next stop", |s| at(s, &page, 6));
    // Stop ends the program in its tab: java-debug would only let go of it.
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| over(s) && run_tabs(s).iter().all(|t| !t.2));
    assert_eq!((maven.asked("disconnect"), gradle.asked("disconnect")), (vec![], vec![]));
}

#[test]
fn a_java_program_is_stopped_before_it_came() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, _) = debug_project(&root, &[]);
    // Before the debugger is ready there is no tab, and none opens later.
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    api.asked(&root);
    s.dispatch(Command::StopLaunch(On::Chosen));
    assert!(over(&s));
    assert_eq!(said(&s), "Debug Web ended");
    assert_eq!(api.asked(&root), ["api/app", "cancelled"]);
    api.answer(0, "result", json!({ "port": 40001, "project": "app" }));
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    // While the build still runs, Stop ends it: java-debug hears nothing before a program came.
    let java = { api.asked(&root); api.opens(&root, 2, 40003) };
    wait(&mut s, "its tab", |s| run_tabs(s).len() == 1);
    wait(&mut s, "attach", |_| !java.asked("attach").is_empty());
    wait(&mut s, "its arguments", |_| lines(&root.join("ran")).last().is_some_and(|l| l.ends_with(":40003")));
    assert!(!lines(&root.join("ran")).iter().any(|l| l.ends_with(":40001")));
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "its end", over);
    assert!(java.asked("disconnect").is_empty() && !console(&s).iter().any(|l| l.contains("No Java program")), "{:?}", console(&s));
}

#[test]
fn waiting_threads_are_seen_and_chosen() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, _) = debug_project(&root, &[]);
    let page = root.join("api/app/src/main/java/web/Page.java");
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    api.asked(&root);
    let java = api.opens(&root, 0, 40001);
    java.comes(&mut s);
    java.stops(1, &page, 5);
    wait(&mut s, "the stop", |s| at(s, &page, 5));
    let resume = |s: &Session| (s.find_tooltip(CommandId::Resume), s.tooltip_on(CommandId::Resume, &On::Session));
    assert!(!resume(&s).0.contains("thread"), "{:?}", resume(&s));
    java.stops(2, &page, 6);
    wait(&mut s, "the other's", |s| resume(s).0.ends_with(" · 1 more thread is stopped"));
    assert_eq!(resume(&s).0, resume(&s).1);
    assert_eq!(s.state().results().unwrap().hits()[0].text.trim(), "Thread main   ▸ 1 more stopped · 3 threads: choose another");
    // Its list marks both, and the other's frames are a choice away.
    let threads = |s: &Session| (0..).map_while(|i| s.state().debug_list_row(i)).filter(|r| matches!(r, DebugListRow::Threads { .. } | DebugListRow::Thread { .. })).collect::<Vec<_>>();
    s.dispatch(Command::Debug(DebugCommand::ToggleThreads));
    assert_eq!(threads(&s), [DebugListRow::Threads { name: "main".into(), detail: "1 more stopped · 3 threads".into(), open: true }, DebugListRow::Thread { name: "http-1".into(), stopped: true }, DebugListRow::Thread { name: "Cleaner".into(), stopped: false }]);
    let texts: Vec<String> = s.state().results().unwrap().hits().iter().map(|h| h.text.trim().to_owned()).take(3).collect();
    assert_eq!(texts, ["Thread main   ▾ 1 more stopped · 3 threads", "http-1   stopped here", "Cleaner"]);
    assert_eq!(choices(&mut s, crate::navigation::Scope::Threads).iter().map(|r| r.detail.clone()).collect::<Vec<_>>(), ["thread 1 · stopped here", "thread 2 · stopped here", "thread 3"]);
    s.dispatch(Command::CloseSearchEverywhere);
    s.dispatch(Command::Debug(DebugCommand::SelectThread(2)));
    wait(&mut s, "its frames", |s| at(s, &page, 6));
    assert!(threads(&s).contains(&DebugListRow::Thread { name: "main".into(), stopped: true }) || threads(&s).len() == 1, "{:?}", threads(&s));
    // A step that waits for what the other one holds does not come back: the other is not to be looked for.
    s.dispatch(Command::Debug(DebugCommand::Step(debug_core::Step::Over)));
    assert_eq!(s.state().debug_headline(), Some(("Running".into(), "1 more thread is stopped: Pause shows it".into())));
    assert_eq!(s.state().results().unwrap().hits()[0].text.trim(), "Running: 1 more thread is stopped, and Pause shows it");
    s.dispatch(Command::Debug(DebugCommand::Pause));
    wait(&mut s, "the other's frames", |s| at(s, &page, 5));
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "its end", over);
}

#[test]
fn java_frames_say_their_library() {
    let place = |path: &str, line: u32| crate::session::run_debug::frame_place(Some(Path::new(path)), line, Some(Path::new("/shop")), crate::run_config::java::JAVA_DEBUG.library);
    assert_eq!(place("/shop/src/main/java/shop/Cart.java", 5), "Cart.java:5");
    assert_eq!(place("jdt://contents/spring-web-6.2.7.jar/org.springframework.web/X.class?=app/%5C/home%5C/m2%3Corg.springframework.web(X.class", 12), "spring-web-6.2.7 · X.java:12");
    assert_eq!(place("jdt://contents/java.base/java.lang/Thread.class?=app/%3Cjava.lang(Thread.class", 1583), "java.base · Thread.java:1583");
    assert_eq!(place("jdt://contents/a%2Bb-1.jar/a/Out$In.class?x", 1), "a+b-1 · Out.java:1");
    assert_eq!(place("jdt://contents/gson-2.jar/a/$Gson$Types.class?x", 1), "gson-2 · $Gson$Types.java:1");
    assert_eq!(crate::session::run_debug::frame_place(None, 0, None, crate::run_config::java::JAVA_DEBUG.library), "", "a generated one");
}

#[test]
fn a_library_frame_opens_its_source() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, _) = debug_project(&root, &[]);
    let page = root.join("api/app/src/main/java/web/Page.java");
    java_tests::open(&mut s, &page);
    s.dispatch(Command::Pin(s.state().active().unwrap().id()));
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    api.asked(&root);
    let java = api.opens(&root, 0, 40001);
    java.comes(&mut s);
    java.stops(1, &page, 5);
    wait(&mut s, "the stop", |s| at(s, &page, 5));
    let tabs = |s: &Session| s.state().tabs().iter().map(|t| t.source.clone()).collect::<Vec<_>>();
    let library = |class: &str| PathBuf::from(format!("jdt://contents/spring-web-6.2.7.jar/org.springframework.web/{class}.class?=app/%3Corg.springframework.web({class}.class"));
    let (filter, handler) = (library("Filter"), library("Handler"));
    java.stops(1, &filter, 3);
    wait(&mut s, "its source to be asked for", |_| api.asked(&root).len() == 2);
    assert_eq!(api.asked(&root)[1], filter.to_str().unwrap());
    api.answer(1, "result", json!("package org.springframework.web;\nclass Filter {\n    void run() {\n        next();\n    }\n}\n"));
    wait(&mut s, "its source", |s| at(s, &filter, 3));
    assert_eq!((tabs(&s), s.disabled(CommandId::Paste)), (vec![page.clone(), filter.clone()], Some("Retrieved sources are read-only")));
    assert_eq!(s.state().debug_headline().unwrap().1, "Page.total() · spring-web-6.2.7 · Filter.java:3");
    // It reads as the Java file it stands for, and takes no breakpoint, which the debugger would not get.
    let (active, crumbs) = (s.state().active().unwrap(), s.state().breadcrumbs_for(0).unwrap().crumbs);
    assert_eq!((active.title().to_string(), active.language), ("Filter.java (Eclipse JDT LS)".into(), Some(Some(Language::Java))));
    assert!(matches!(&crumbs[..], [crate::breadcrumbs::Crumb::File { name }, ..] if &**name == "Filter.java"), "{crumbs:?}");
    assert_eq!(s.disabled(CommandId::ToggleBreakpoint), Some("A library's source takes no breakpoints yet"));
    let tab = s.state().active().unwrap().id();
    assert!(s.state().has_debug_column(tab) && matches!(s.state().debug_marks(tab, 0..9)[..], [(2, DebugMark::Execution { .. })]));
    // Another line of the same class is there already; another class takes its place.
    java.stops(1, &filter, 4);
    wait(&mut s, "the next line", |s| at(s, &filter, 4));
    java.stops(1, &handler, 2);
    wait(&mut s, "the other source to be asked for", |_| api.asked(&root).len() == 3);
    api.answer(2, "result", json!("package org.springframework.web;\nclass Handler {}\n"));
    wait(&mut s, "the other source", |s| at(s, &handler, 2));
    assert_eq!(tabs(&s), [page.clone(), handler.clone()]);
    // A frame of the project, and one whose source JDT LS cannot give.
    java.stops(1, &page, 6);
    wait(&mut s, "the project's own", |s| at(s, &page, 6));
    java.stops(1, &filter, 3);
    wait(&mut s, "the source to be asked for", |_| api.asked(&root).len() == 4);
    api.answer(3, "error", json!({ "message": "no such class" }));
    wait(&mut s, "why not", |s| said(s).contains("no such class"));
    assert_eq!(said(&s), "Library source: Eclipse JDT LS failed: no such class");
    assert!(at(&s, &page, 6));
}

#[test]
fn java_offers_the_server_first_then_the_debugger() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, _api, _jobs) = debug_project(&root, &[]);
    let bin = root.join("bin");
    super::go_debug::tool(&bin.join("curl"), "exit 1");
    test_runs::provider_env(&mut s, &root, "jdtls", json!({"PATH": bin, "HOME": root, "JAVA_HOME": ""}));
    test_runs::provider(&mut s, &root, "jdtls", "executable", Value::Null);
    java_debug_set(&mut s, &root, Value::Null);
    let offered = |s: &mut Session, status: Status| {
        let _served = Jdtls::serve(s, &root.join("api"), status);
        s.dispatch(Command::Launch { name: "Web".into(), debug: true });
        (said(s).to_owned(), s.state().tool_offer().map(|(id, label)| format!("{id}: {label}")))
    };
    let missing = "Java and Kotlin are debugged through Eclipse JDT LS, which is not installed".to_owned();
    assert_eq!(offered(&mut s, Status::Missing("no".into())), (missing, Some("jdtls: Install Eclipse JDT LS…".to_owned())));
    super::go_debug::tool(&bin.join("jdtls"), "exit 1");
    assert_eq!(offered(&mut s, Status::Ready), ("Debugging Java or Kotlin needs java-debug".to_owned(), Some("java-debug: Install java-debug…".to_owned())));
    // What no install mends is not offered one.
    assert_eq!(offered(&mut s, Status::Restricted("x")).1, None);
    assert_eq!(offered(&mut s, Status::Failed("x".into())).1, None);
}

#[test]
fn why_java_cannot_be_debugged_is_said() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, _api, _jobs) = debug_project(&root, &[]);
    let refused = |s: &mut Session, status: Status| {
        let served = Jdtls::serve(s, &root.join("api"), status);
        s.dispatch(Command::Launch { name: "Web".into(), debug: true });
        let program = said(s).to_owned();
        s.dispatch(Command::DebugTests(RunScope::Line(5)));
        assert_eq!(said(s), format!("Run Tests: {program}"));
        assert!(over(s) && run_tabs(s).is_empty() && !s.state().test_results().running() && s.state().debug().is_none());
        assert_eq!(served.asked(&root), Vec::<String>::new());
        program
    };
    assert_eq!(refused(&mut s, Status::Starting), "Eclipse JDT LS is still starting: debug again when it is ready");
    assert_eq!(refused(&mut s, Status::Restricted("x")), "Java and Kotlin are debugged through Eclipse JDT LS, which runs only in a folder you trust");
    java_debug_set(&mut s, &root, Value::Null);
    assert_eq!(refused(&mut s, Status::Ready), "Debugging Java or Kotlin needs java-debug");
    java_debug_set(&mut s, &root, json!("/java-debug.jar"));
    // Known only from the answer: still no tab.
    let api = Jdtls::serve(&mut s, &root.join("api"), Status::Ready);
    for (n, tests) in [false, true].into_iter().enumerate() {
        s.dispatch(if tests { Command::DebugTests(RunScope::Line(5)) } else { Command::Launch { name: "Web".into(), debug: true } });
        assert_eq!(api.asked(&root), &["api/app", "api/core/src/test/java/shop/CartTest.java"][..=n]);
        api.answer(n, "error", json!({ "message": "No delegateCommandHandler for lenz.java.debug" }));
        wait(&mut s, "the refusal", |s| over(s) && !s.state().test_results().running());
        let why = "Eclipse JDT LS did not load java-debug: use Restart Language Server, or install version 0.53.1";
        assert_eq!(said(&s), if tests { format!("Debug JUnit: CartTest.prices: no results reported ({why})") } else { why.to_owned() });
        assert!(run_tabs(&s).is_empty());
    }
    // No Java file was opened.
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("x.rb", "x = 1\n"), ("api/pom.xml", "<project/>"), ("api/app/pom.xml", "<project/>"), (crate::run_config::FILE, RUN)], "x.rb");
    java_debug_set(&mut s, d.path(), json!("/java-debug.jar"));
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    assert_eq!((said(&s), run_tabs(&s).len()), ("Java and Kotlin are debugged through Eclipse JDT LS, which starts now: debug again when it is ready", 0));
}

#[test]
fn a_failed_build_ends_its_session() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, _jobs) = debug_project(&root, &[]);
    std::fs::remove_file(root.join("wait")).unwrap();
    std::fs::write(root.join("code"), "3").unwrap();
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    api.asked(&root);
    let java = api.opens(&root, 0, 40001);
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug Web ended: Exited with status 3 · No Java program of this run came to the debugger");
    assert_eq!((now(&s), console(&s).last().unwrap().as_str()), (Now::Ended, said(&s)));
    assert_eq!(s.state().terminal().tabs().iter().find(|t| t.label() == "Debug Web").unwrap().exit().unwrap().to_string(), "Exited with status 3");
    assert!(java.asked("configurationDone").is_empty());
    // Rerun debugs it again; this time its program comes, and its own end is told by the tab.
    std::fs::write(root.join("wait"), "").unwrap();
    s.dispatch(Command::Relaunch(On::Focus));
    assert_eq!(api.asked(&root), ["api/app", "api/app"]);
    let java = api.opens(&root, 1, 40002);
    java.comes(&mut s);
    wait(&mut s, "the program", |s| now(s) == Now::Running);
    java.ends();
    wait(&mut s, "the debugger's end", |s| now(s) == Now::Ended);
    assert!(!over(&s), "the tab still runs, and its next test process may come");
    // Also while another program is debugged.
    s.dispatch(Command::Launch { name: "Jobs".into(), debug: true });
    assert_eq!(said(&s), "Debugging Jobs");
    assert_eq!(s.state.debug.iter().map(|d| (d.label.as_str(), d.connection.is_some())).collect::<Vec<_>>(), [("Web", true), ("Jobs", false)]);
    s.dispatch(Command::StopLaunch(On::Focus));
    std::fs::remove_file(root.join("wait")).unwrap();
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug Web ended: Exited with status 3");
}

#[test]
fn debugged_java_tests_report_their_results() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, _) = debug_project(&root, &[]);
    let test = root.join("api/core/src/test/java/shop/CartTest.java");
    s.dispatch(Command::DebugTests(RunScope::Line(9)));
    assert_eq!(api.asked(&root), ["api/core/src/test/java/shop/CartTest.java"], "its own module's, not the build's");
    assert!(s.state().test_results().running() && run_tabs(&s).is_empty());
    let java = api.opens(&root, 0, 40001);
    java.comes(&mut s);
    wait(&mut s, "its arguments", |_| lines(&root.join("ran")).iter().any(|w| w.starts_with("-Dmaven.surefire.debug=")));
    let words = lines(&root.join("ran"));
    for word in ["-Dtest=shop.CartTest#total", "-DforkCount=1", "-DreuseForks=true", &format!("-Dmaven.surefire.debug={AGENT}40001")] { assert!(words.iter().any(|w| w == word), "{word}: {words:?}") }
    java.stops(1, &test, 11);
    wait(&mut s, "the stop", |s| at(s, &test, 11));
    s.dispatch(Command::Debug(DebugCommand::Resume));
    java.ends();
    // What Surefire writes, before the build says that it is over.
    let reports = root.join("api/core/target/surefire-reports");
    std::fs::create_dir_all(&reports).unwrap();
    std::fs::write(reports.join("TEST-shop.CartTest.xml"), "<testsuite name=\"shop.CartTest\" tests=\"1\"><testcase name=\"total\" classname=\"shop.CartTest\" time=\"0.1\"/></testsuite>").unwrap();
    std::fs::remove_file(root.join("wait")).unwrap();
    wait(&mut s, "the results", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug JUnit: CartTest.total: 1 passed, 0 failed");
}

/// A session on `files`, whose Java file `open` has started JDT LS, with java-debug.
fn debugging(root: &Path, files: &[(&str, &str)], open: &str) -> Session {
    let mut s = opened(root, files, open);
    wait_for(&mut s, 90, "JDT LS", |s| s.state().provider().is_some_and(|v| v.status == semantics::Status::Ready));
    s
}

/// The same before any server is ready.
fn opened(root: &Path, files: &[(&str, &str)], open: &str) -> Session {
    for (name, text) in files {
        std::fs::create_dir_all(root.join("project").join(name).parent().unwrap()).unwrap();
        std::fs::write(root.join("project").join(name), text).unwrap();
    }
    let project = root.join("project");
    let mut s = session(root);
    let jdtls = serde_json::json!({ "debugger": std::env::var("LENZ_JAVA_DEBUG").expect("java-debug's jar"),
        "args": [format!("--java-executable={}", std::env::var("LENZ_JDTLS_JAVA").expect("the Java that JDT LS runs on")), format!("--jvm-arg=-Duser.home={}", std::env::var("HOME").unwrap())],
        // It would take any Java 21 of this computer, by chance.
        "settings": { "settings": { "java": { "configuration": { "runtimes": [{ "name": "JavaSE-21", "path": std::env::var("JAVA_HOME").expect("Java 21"), "default": true }] } } } } });
    std::fs::write(root.join("config/lenz-code/providers.json"), serde_json::json!({ "providers": { "jdtls": jdtls }, "trusted": [std::fs::canonicalize(root).unwrap()] }).to_string()).unwrap();
    s.state.semantics.reload_runtime("jdtls");
    s.dispatch(Command::OpenRoot(project.clone()));
    wait_for(&mut s, 10, "the project", |s| s.state().project().is_some());
    java_tests::open(&mut s, &project.join(open));
    s
}

/// The addresses and ports where the process groups of the language servers listen, as Linux lists them.
fn listening(s: &Session) -> Vec<String> {
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    let groups: Vec<String> = s.state.semantics.groups().iter().map(|(_, pid)| pid.to_string()).collect();
    let owned: Vec<String> = std::fs::read_dir("/proc").unwrap().flatten().map(|e| e.path())
        .filter(|p| read(p.join("stat")).rsplit(')').next().and_then(|rest| rest.split_whitespace().nth(2)).is_some_and(|group| groups.iter().any(|g| g == group)))
        .flat_map(|p| std::fs::read_dir(p.join("fd")).into_iter().flatten().flatten().filter_map(|f| Some(std::fs::read_link(f.path()).ok()?.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.to_owned())).collect::<Vec<_>>()).collect();
    ["tcp", "tcp6"].iter().flat_map(|name| read(Path::new("/proc/net").join(name)).lines().skip(1).filter_map(|line| {
        let at: Vec<&str> = line.split_whitespace().collect();
        (at[3] == "0A" && owned.iter().any(|inode| inode == at[9])).then(|| at[1].to_owned())
    }).collect::<Vec<_>>()).collect()
}

const POM: &str = "<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version><properties><maven.compiler.release>21</maven.compiler.release></properties></project>";

/// While a program is awaited there is one port, on this computer only, and none once Lenz let go: java-debug's own
/// port, which takes requests from the whole network, is never opened. `LENZ_JAVA_TESTS=1` with `jdtls`, `java` and `mvn`
/// on `PATH`, `LENZ_JAVA_DEBUG` (its jar), `LENZ_JDTLS_JAVA` (the Java that JDT LS runs on) and `JAVA_HOME` (Java 21, with
/// its `src.zip` and without).
#[test]
fn no_port_of_java_debug_is_open() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let app = "src/main/java/shop/App.java";
    let mut s = debugging(d.path(), &[("pom.xml", POM), (app, "package shop;\n\nclass App {\n    public static void main(String[] args) {}\n}\n")], app);
    assert_eq!(listening(&s), Vec::<String>::new());
    let socket = d.path().join("s");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    s.state.semantics.open_debugger(&d.path().join("project").join(app), &socket, 1).unwrap();
    let (mut lenz, _) = listener.accept().unwrap();
    wait_for(&mut s, 30, "the port", |s| !listening(s).is_empty());
    let at = listening(&s);
    let port = at[0].strip_prefix("0000000000000000FFFF00000100007F:").expect("127.0.0.1 only");
    assert_eq!(at.len(), 1);
    // One that comes to it and says nothing does not keep the program out; one that says nonsense is let go.
    use std::io::{Read, Write};
    let port = u16::from_str_radix(port, 16).unwrap();
    for (n, command, arguments) in [(1, "initialize", json!({"adapterID": "java"})), (2, "attach", json!({"hostName": "127.0.0.1", "port": port, "projectName": ""}))] {
        debug_core::wire::write_message(&mut lenz, &json!({"type": "request", "seq": n, "command": command, "arguments": arguments})).unwrap();
    }
    let come = || { let c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap(); c.set_read_timeout(Some(Duration::from_secs(20))).unwrap(); c };
    let (_silent, mut program, mut said) = (come(), come(), [0; 14]);
    program.write_all(b"JDWP-Handshake").unwrap();
    program.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"JDWP-Handshake");
    let mut asked = [0; 11];
    program.read_exact(&mut asked).unwrap();
    assert_ne!(asked[9..], [1, 6], "it is let go of");
    program.write_all(&[0x7F, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1, 0x80, 0, 0]).unwrap();
    program.read_to_end(&mut Vec::new()).expect("closed");
    drop(lenz);
    wait_for(&mut s, 10, "no port", |s| listening(s).is_empty());
}

const CART: &str = "package shop;

public class Cart {
    public static int total(int price, int count) {
        int sum = price * count;
        return sum;
    }
}
";
const CART_TEST: &str = "package shop;

import static org.junit.jupiter.api.Assertions.assertEquals;
import org.junit.jupiter.api.Test;

class CartTest {
    @Test void adds() {
        int six = Cart.total(2, 3);
        assertEquals(6, six);
    }
    @Test void fails() { assertEquals(7, Cart.total(2, 3)); }
}
";
const OTHER_TEST: &str = "package shop;\n\nimport org.junit.jupiter.api.Test;\n\nclass OtherTest { @Test void other() {} }\n";
const MAIN: &str = "package shop;

import java.util.List;

public class Main {
    public static void main(String[] args) throws Exception {
        int all = 0; Runtime.getRuntime().addShutdownHook(new Thread(() -> write(\"hooked\")));
        for (int i = 1; i <= 5; i++) {
            all += Cart.total(i, 2);
        }
        List<String> names = List.of(\"tea\", \"milk\");
        String upper = names.get(0).toUpperCase();
        System.out.println(upper + all); write(\"ran\");
        Thread a = new Thread(Main::both, \"a\"), b = new Thread(Main::both, \"b\");
        a.start(); b.start(); a.join(); b.join();
        System.out.println(\"joined\");
        if (args.length > 0) throw new IllegalStateException(\"no \" + args[0]);
        while (true) Thread.sleep(20);
    }

    static void both() {
        String me = Thread.currentThread().getName();
        System.out.println(\"both \" + me);
    }

    static void write(String name) {
        try { java.nio.file.Files.writeString(java.nio.file.Path.of(name), name); } catch (java.io.IOException e) { throw new java.io.UncheckedIOException(e); }
    }
}
";

pub(super) fn slow(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) { wait_for(s, 45, what, done) }

/// A breakpoint on the 1-based `line` of `file`, changed by `change`.
pub(super) fn mark(s: &mut Session, file: &Path, line: usize, change: impl FnOnce(&mut crate::breakpoints::Breakpoint)) {
    java_tests::open(s, file);
    s.dispatch(Command::ToggleBreakpoint { line: Some(line - 1) });
    s.state.breakpoints.update(file, line - 1, change);
}

pub(super) fn stopped(s: &mut Session, file: &Path, line: usize) {
    slow(s, &format!("the stop at {}:{line}", file.display()), |s| over(s) || at(s, file, line) && s.state().debug().is_some_and(|d| *d.debugger.status() == Now::Stopped && d.debugger.variable_rows().iter().any(|r| r.depth > 0)));
    assert!(!over(s), "it ended before {}:{line}: {} {:?} {:?}", file.display(), tab_text(s), s.state().messages, console(s));
}

pub(super) fn value(s: &Session, name: &str) -> Option<String> {
    s.state().debug().unwrap().debugger.variable_rows().into_iter().find(|r| r.name == name).map(|r| r.value.clone())
}

/// What `expression` is in the shown frame.
pub(super) fn evaluate(s: &mut Session, expression: &str) -> String {
    let before = s.state().debug().unwrap().debugger.console_count();
    s.dispatch(Command::Debug(DebugCommand::Evaluate(expression.into())));
    let answered = |s: &Session| { let d = &s.state().debug().unwrap().debugger; (d.console_count() > before).then(|| d.console().last().unwrap().clone()).filter(|l| matches!(l.kind, debug_core::ConsoleKind::Result | debug_core::ConsoleKind::Error)) };
    slow(s, expression, |s| answered(s).is_some());
    answered(s).unwrap().text
}

pub(super) fn go(s: &mut Session, step: DebugCommand) { s.dispatch(Command::Debug(step)); }

/// The programs that run with something of the project in their command.
fn left(root: &Path) -> Vec<String> {
    let project = root.join("project").display().to_string();
    std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| std::fs::read(e.path().join("cmdline")).ok()).map(|c| String::from_utf8_lossy(&c).replace('\0', " ")).filter(|c| c.contains(&project)).collect()
}

fn all_gone(s: &mut Session, root: &Path) { slow(s, "nothing left", |s| over(s) && left(root).is_empty()) }

/// What the shown Run tab's screen says.
pub(super) fn tab_text(s: &Session) -> String {
    let view = s.state().terminal().view(crate::terminal::Panel::Run);
    view.active().and_then(|t| t.frame()).map(|f| f.cells.iter().map(|c| c.text.as_str()).collect()).unwrap_or_default()
}

/// The steps of a debugger through `Main`, started as `name` with the argument `room`, and its uncaught exception.
fn through_main(s: &mut Session, root: &Path, name: &str, cart: &Path, main: &Path) {
    mark(s, cart, 5, |b| b.condition = Some("price == 4".into()));
    mark(s, cart, 6, |b| b.log_message = Some("sum {sum}".into()));
    mark(s, main, 9, |b| b.hit_condition = Some("5".into()));
    mark(s, main, 12, |_| {});
    mark(s, main, 23, |_| {});
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: name.into(), debug: true });
    stopped(s, cart, 5);
    assert_eq!((value(s, "price").as_deref(), value(s, "count").as_deref()), (Some("4"), Some("2")));
    assert_eq!(evaluate(s, "price * 10 + Cart.total(1, 1)"), "41");
    evaluate(s, "count = 3");
    go(s, DebugCommand::Step(debug_core::Step::Over));
    stopped(s, cart, 6);
    assert_eq!(value(s, "sum").as_deref(), Some("12"));
    go(s, DebugCommand::Step(debug_core::Step::Out));
    stopped(s, main, 9);
    go(s, DebugCommand::Resume);
    slow(s, "the fifth time", |s| at(s, main, 9) && value(s, "i").as_deref() == Some("5"));
    go(s, DebugCommand::Resume);
    stopped(s, main, 12);
    // Java's own classes are gone past.
    go(s, DebugCommand::Step(debug_core::Step::Into));
    stopped(s, main, 13);
    assert_eq!(value(s, "upper").as_deref(), Some("\"TEA\""));
    go(s, DebugCommand::Resume);
    // Two threads at one breakpoint: the other waits.
    slow(s, "two threads", |s| at(s, main, 23) && s.state().debug().unwrap().debugger.waiting().len() == 1 && value(s, "me").is_some());
    let first = value(s, "me").unwrap();
    go(s, DebugCommand::Resume);
    slow(s, "the other thread", |s| s.state().debug().unwrap().debugger.waiting().is_empty() && value(s, "me").is_some_and(|me| me != first));
    go(s, DebugCommand::Resume);
    slow(s, "the exception", |s| s.state().debug_headline().is_some_and(|(title, _)| title == "Paused on an exception: java.lang.IllegalStateException: no room"));
    assert!(console(s).iter().any(|l| l.trim() == "sum 2"), "{:?}", console(s));
    go(s, DebugCommand::Resume);
    slow(s, "its end", over);
    let text = tab_text(s);
    assert!(text.contains("TEA34") && text.contains("joined") && text.contains("IllegalStateException: no room"), "{text}");
    s.set_stop_on_exceptions(false);
    s.clear_breakpoints();
    all_gone(s, root);
}

/// Stop while `name` runs, while it is paused, and before it came. One that runs ends as in a terminal, with what it has to do
/// at its end; one that is paused does nothing more.
fn stops_at_any_time(s: &mut Session, root: &Path, name: &str, main: &Path) {
    let folders = [root.join("project"), root.join("project/app")];
    let wrote = |name: &str| folders.iter().any(|f| f.join(name).exists());
    for when in ["before", "running", "paused", "all held"] {
        if when == "paused" { mark(s, main, 13, |_| {}) }
        for file in folders.iter().flat_map(|f| [f.join("ran"), f.join("hooked")]) { let _ = std::fs::remove_file(file); }
        s.dispatch(Command::Launch { name: name.into(), debug: true });
        match when {
            "before" => slow(s, "its tab", |s| run_tabs(s).iter().any(|t| t.2)),
            "running" => slow(s, "the program", |s| tab_text(s).contains("joined")),
            _ => stopped(s, main, 13),
        }
        if when == "all held" { go(s, DebugCommand::Step(debug_core::Step::Over)); go(s, DebugCommand::Pause); slow(s, "Pause", |s| now(s) == Now::Stopped); }
        s.dispatch(Command::StopLaunch(On::Focus));
        slow(s, &format!("its end, stopped {when}"), over);
        all_gone(s, root);
        match when { "running" => assert!(wrote("hooked"), "{name}"), "paused" => assert!(!wrote("ran"), "{name}: it ran on past the stop"), _ => {} }
    }
    s.clear_breakpoints();
}

pub(super) fn test_marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

/// With the installed tools and JDT LS, as [`no_port_of_java_debug_is_open`] needs them: a build of two modules whose tests
/// run in processes of their own.
#[test]
fn the_installed_java_debug_debugs_a_maven_build() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let parent = "<parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version></parent><modelVersion>4.0.0</modelVersion>";
    let top = "<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version><packaging>pom</packaging><modules><module>core</module><module>app</module></modules>
        <properties><maven.compiler.release>21</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
        <dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency></dependencies>
        <build><plugins><plugin><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version><configuration><forkCount>2</forkCount><reuseForks>false</reuseForks></configuration></plugin></plugins></build></project>";
    let run = "[[configuration]]\nname = \"Shop\"\nkind = \"java\"\ncwd = \"app\"\nmain_class = \"shop.Main\"\nargs = [\"room\"]\n\n[[configuration]]\nname = \"Shop on\"\nkind = \"java\"\ncwd = \"app\"\nmain_class = \"shop.Main\"\n";
    let files = [(crate::run_config::FILE, run.to_owned()), ("pom.xml", top.to_owned()), ("core/pom.xml", format!("<project>{parent}<artifactId>core</artifactId></project>")),
        ("app/pom.xml", format!("<project>{parent}<artifactId>app</artifactId><dependencies><dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1</version></dependency></dependencies></project>")),
        ("core/src/main/java/shop/Cart.java", CART.into()), ("core/src/test/java/shop/CartTest.java", CART_TEST.into()), ("core/src/test/java/shop/OtherTest.java", OTHER_TEST.into()), ("app/src/main/java/shop/Main.java", MAIN.into())];
    let mut s = debugging(&root, &files.each_ref().map(|(name, text)| (*name, text.as_str())), "app/src/main/java/shop/Main.java");
    let at_project = |rel: &str| root.join("project").join(rel);
    let (cart, main, test) = (at_project("core/src/main/java/shop/Cart.java"), at_project("app/src/main/java/shop/Main.java"), at_project("core/src/test/java/shop/CartTest.java"));
    through_main(&mut s, &root, "Shop", &cart, &main);
    stops_at_any_time(&mut s, &root, "Shop on", &main);
    // One test, then a folder of them: the first process is debugged, and the others run on.
    mark(&mut s, &test, 9, |_| {});
    s.dispatch(Command::DebugTests(RunScope::Line(6)));
    stopped(&mut s, &test, 9);
    assert_eq!(value(&s, "six").as_deref(), Some("6"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug JUnit: CartTest.adds: 1 passed, 0 failed");
    s.clear_breakpoints();
    java_tests::open(&mut s, &test);
    s.test_runs.debug_next = true;
    s.dispatch(Command::RunTests(RunScope::Directory));
    s.test_runs.debug_next = false;
    slow(&mut s, "their end", |s| over(s) && !s.state().test_results().running());
    assert!(said(&s).ends_with(": 2 passed, 1 failed"), "{}", said(&s));
    assert_eq!(test_marks(&s), [(5, '✗'), (6, '✓'), (10, '✗')]);
    all_gone(&mut s, &root);
}

/// As above, with Gradle: tests in processes of their own, and the configuration cache on.
#[test]
fn the_installed_java_debug_debugs_a_gradle_build() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let build = "plugins { id 'application' }\nrepositories { mavenCentral() }\ndependencies {\n    testImplementation 'org.junit.jupiter:junit-jupiter:5.11.4'\n    testRuntimeOnly 'org.junit.platform:junit-platform-launcher'\n}\napplication { mainClass = 'shop.Main' }\ntest { useJUnitPlatform(); maxParallelForks = 4; forkEvery = 1 }\n";
    let run = "[[configuration]]\nname = \"Shop\"\nkind = \"java\"\nmain_class = \"shop.Main\"\nargs = [\"room\"]\n\n[[configuration]]\nname = \"Shop on\"\nkind = \"gradle\"\ntasks = [\"run\"]\n";
    let files = [(crate::run_config::FILE, run), ("settings.gradle", "rootProject.name = 'shop'\n"), ("gradle.properties", "org.gradle.configuration-cache=true\n"), ("build.gradle", build),
        ("src/main/java/shop/Cart.java", CART), ("src/main/java/shop/Main.java", MAIN), ("src/test/java/shop/CartTest.java", CART_TEST), ("src/test/java/shop/OtherTest.java", OTHER_TEST)];
    let mut s = debugging(&root, &files, "src/main/java/shop/Main.java");
    let at_project = |rel: &str| root.join("project").join(rel);
    let (cart, main, test) = (at_project("src/main/java/shop/Cart.java"), at_project("src/main/java/shop/Main.java"), at_project("src/test/java/shop/CartTest.java"));
    through_main(&mut s, &root, "Shop", &cart, &main);
    stops_at_any_time(&mut s, &root, "Shop on", &main);
    // Twice: every run has its own port and its own results.
    mark(&mut s, &test, 9, |_| {});
    for _ in 0..2 {
        java_tests::open(&mut s, &test);
        s.dispatch(Command::DebugTests(RunScope::File));
        stopped(&mut s, &test, 9);
        assert_eq!(value(&s, "six").as_deref(), Some("6"));
        go(&mut s, DebugCommand::Resume);
        slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
        assert_eq!(said(&s), "Debug JUnit: CartTest: 1 passed, 1 failed");
        assert_eq!(test_marks(&s), [(5, '✗'), (6, '✓'), (10, '✗')]);
    }
    // All in one process under the debugger.
    s.clear_breakpoints();
    s.test_runs.debug_next = true;
    s.dispatch(Command::RunTests(RunScope::Directory));
    s.test_runs.debug_next = false;
    slow(&mut s, "their end", |s| over(s) && !s.state().test_results().running());
    assert!(said(&s).ends_with(": 2 passed, 1 failed"), "{}", said(&s));
    all_gone(&mut s, &root);
}

/// As above: a file that needs no build.
#[test]
fn the_installed_java_debug_debugs_a_lone_file() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let hello = "public class Hello {\n    public static void main(String[] args) throws Exception {\n        String who = args.length > 0 ? args[0] : \"you\";\n        System.out.println(\"Hello \" + who); java.nio.file.Files.writeString(java.nio.file.Path.of(\"said\"), who);\n    }\n}\n";
    let mut s = debugging(&root, &[("Hello.java", hello)], "Hello.java");
    let file = root.join("project/Hello.java");
    mark(&mut s, &file, 4, |_| {});
    s.dispatch(Command::LaunchFile { debug: true });
    stopped(&mut s, &file, 4);
    assert_eq!((value(&s, "who").as_deref(), evaluate(&mut s, "who.length()")), (Some("\"you\""), "3".to_owned()));
    evaluate(&mut s, "who = \"me\"");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("Hello me"), "{}", tab_text(&s));
    all_gone(&mut s, &root);
    // Lenz quits at a stop: the program does nothing more.
    let wrote = root.join("project/said");
    std::fs::remove_file(&wrote).unwrap();
    java_tests::open(&mut s, &file);
    s.dispatch(Command::LaunchFile { debug: true });
    stopped(&mut s, &file, 4);
    drop(s);
    let until = std::time::Instant::now();
    while !left(&root).is_empty() { assert!(until.elapsed().as_secs() < 20, "{:?}", left(&root)); std::thread::sleep(Duration::from_millis(50)) }
    assert!(!wrote.exists(), "it ran on past the stop");
}

/// As above: configurations at the top of a build, which is no Java project itself. Each module is evaluated in as itself, and
/// the first process of tests is debugged while those after it run, one by one.
#[test]
fn the_installed_java_debug_debugs_builds_of_several_modules() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let junit = "    testImplementation 'org.junit.jupiter:junit-jupiter:5.11.4'\n    testRuntimeOnly 'org.junit.platform:junit-platform-launcher'\n";
    let gradle = |plugin: &str, more: &str, end: &str| format!("plugins {{ id '{plugin}' }}\nrepositories {{ mavenCentral() }}\ndependencies {{\n{more}{junit}}}\ntest {{ useJUnitPlatform() }}\n{end}");
    let surefire = |forks: &str| format!("<build><plugins><plugin><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version><configuration>{forks}</configuration></plugin></plugins></build>");
    let of = |name: &str, more: &str| format!("<project><parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version></parent><modelVersion>4.0.0</modelVersion><artifactId>{name}</artifactId>{more}</project>");
    let top = format!("<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version><packaging>pom</packaging><modules><module>core</module><module>app</module></modules>
        <properties><maven.compiler.release>21</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
        <dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency></dependencies>{}</project>", surefire(""));
    let test = |class: &str| format!("package shop;\n\nimport org.junit.jupiter.api.Test;\n\nclass {class} {{\n    @Test void one() {{\n        int n = 1;\n        System.out.println(n);\n    }}\n}}\n");
    let run = "[[configuration]]\nname = \"Top\"\nkind = \"gradle\"\ntasks = [\"run\"]\n\n[[configuration]]\nname = \"All\"\nkind = \"junit\"\n";
    let sources = [("core/src/main/java/shop/Cart.java", CART.to_owned()), ("app/src/main/java/shop/Main.java", MAIN.to_owned()), ("core/src/test/java/shop/ATest.java", test("ATest")), ("core/src/test/java/shop/BTest.java", test("BTest")),
        ("app/src/test/java/shop/CTest.java", test("CTest")), (crate::run_config::FILE, run.to_owned())];
    let uses = "<dependencies><dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1</version></dependency></dependencies>";
    let builds = [
        vec![("settings.gradle", "rootProject.name = 'shop'\ninclude 'core', 'app'\n".to_owned()), ("core/build.gradle", gradle("java-library", "", "")), ("app/build.gradle", gradle("application", "    implementation project(':core')\n", "application { mainClass = 'shop.Main' }\n"))],
        vec![("pom.xml", top), ("core/pom.xml", of("core", &surefire("<reuseForks>false</reuseForks>"))), ("app/pom.xml", of("app", uses))],
    ];
    for build in builds {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let files: Vec<(&str, &str)> = build.iter().chain(&sources).map(|(name, text)| (*name, text.as_str())).collect();
        let mut s = debugging(&root, &files, "app/src/main/java/shop/Main.java");
        let cart = root.join("project/core/src/main/java/shop/Cart.java");
        if build[0].0 == "settings.gradle" {
            mark(&mut s, &cart, 5, |b| b.condition = Some("price == 4".into()));
            s.dispatch(Command::Launch { name: "Top".into(), debug: true });
            stopped(&mut s, &cart, 5);
            assert_eq!((value(&s, "price").as_deref(), evaluate(&mut s, "Cart.total(price, 10)")), (Some("4"), "40".to_owned()));
            go(&mut s, DebugCommand::SelectFrame(1));
            slow(&mut s, "the caller", |s| value(s, "i").is_some());
            assert_eq!(evaluate(&mut s, "Main.class.getSimpleName() + Cart.total(i, 1)"), "\"Main4\"");
            // A condition that is no Java stops, and is said to be none.
            java_tests::open(&mut s, &cart);
            s.state.breakpoints.update(&cart, 4, |b| b.condition = Some("prise == 5".into()));
            s.breakpoints_changed(std::slice::from_ref(&cart));
            go(&mut s, DebugCommand::Resume);
            slow(&mut s, "what is wrong with it", |s| console(s).iter().any(|l| l.contains("prise cannot be resolved")));
            stopped(&mut s, &cart, 5);
            s.dispatch(Command::StopLaunch(On::Focus));
            slow(&mut s, "its end", over);
            s.clear_breakpoints();
            all_gone(&mut s, &root);
        }
        let before = said(&s).to_owned();
        s.dispatch(Command::Launch { name: "All".into(), debug: true });
        slow(&mut s, "their end", |s| said(s) != before && over(s) && !s.state().test_results().running());
        assert_eq!(said(&s), "Debug All: 3 passed, 0 failed", "{}", tab_text(&s));
        all_gone(&mut s, &root);
    }
}

/// As above: a web application as itself and through its build's plugin, with Spring's restarts in place. It stops in a
/// request, and at no exception of Spring's own.
#[test]
fn the_installed_java_debug_debugs_a_spring_application() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let pom = "<project><modelVersion>4.0.0</modelVersion><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.5.0</version></parent>
        <groupId>shop</groupId><artifactId>web</artifactId><version>1</version><properties><java.version>21</java.version></properties>
        <dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency>
        <dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-devtools</artifactId><optional>true</optional></dependency></dependencies>
        <build><plugins><plugin><groupId>org.springframework.boot</groupId><artifactId>spring-boot-maven-plugin</artifactId></plugin></plugins></build></project>";
    let gradle = "plugins { id 'java'; id 'org.springframework.boot' version '3.5.0'; id 'io.spring.dependency-management' version '1.1.7' }\nrepositories { mavenCentral() }\ndependencies { implementation 'org.springframework.boot:spring-boot-starter-web'; developmentOnly 'org.springframework.boot:spring-boot-devtools' }\n";
    let web = "package shop;\n\nimport org.springframework.boot.SpringApplication;\nimport org.springframework.boot.autoconfigure.SpringBootApplication;\nimport org.springframework.web.bind.annotation.*;\n\n@SpringBootApplication\n@RestController\npublic class Web {\n    public static void main(String[] args) { SpringApplication.run(Web.class, args); }\n\n    @GetMapping(\"/orders/{number}\")\n    String order(@PathVariable(\"number\") int number) {\n        String text = \"order \" + number;\n        return text;\n    }\n}\n";
    let run = "[[configuration]]\nname = \"main\"\nkind = \"java\"\ncwd = \"m\"\nmain_class = \"shop.Web\"\n\n[[configuration]]\nname = \"plugin\"\nkind = \"maven\"\ncwd = \"m\"\ngoals = [\"spring-boot:run\"]\n\n[[configuration]]\nname = \"bootRun\"\nkind = \"gradle\"\ncwd = \"g\"\ntasks = [\"bootRun\"]\n";
    let files = [(crate::run_config::FILE, run), ("m/pom.xml", pom), ("m/src/main/java/shop/Web.java", web), ("m/src/main/resources/application.properties", "server.port=0\n"),
        ("g/settings.gradle", "rootProject.name = 'g'\n"), ("g/build.gradle", gradle), ("g/src/main/java/shop/Web.java", web), ("g/src/main/resources/application.properties", "server.port=0\n")];
    let mut s = debugging(&root, &files, "m/src/main/java/shop/Web.java");
    s.set_stop_on_exceptions(true);
    for (name, folder) in [("main", "m"), ("plugin", "m"), ("bootRun", "g")] {
        let file = root.join("project").join(folder).join("src/main/java/shop/Web.java");
        java_tests::open(&mut s, &file);
        slow(&mut s, "JDT LS", |s| s.state().provider().is_some_and(|v| v.status == semantics::Status::Ready));
        mark(&mut s, &file, 15, |_| {});
        s.dispatch(Command::Launch { name: name.into(), debug: true });
        let port = |s: &Session| tab_text(s).split("Tomcat started on port ").nth(1).and_then(|rest| rest.split(' ').next()?.parse::<u16>().ok());
        let tab = format!("Debug {name}");
        slow(&mut s, "the server", |s| run_tabs(s).last().is_some_and(|t| t.1 == tab) && port(s).is_some() || now(s) == Now::Stopped);
        assert_eq!(now(&s), Now::Running, "{:?}", s.state().debug_headline());
        let (port, asked) = (port(&s).unwrap(), std::sync::mpsc::channel::<String>());
        for number in [7, 8] {
            let tell = asked.0.clone();
            std::thread::spawn(move || {
                use std::io::{Read, Write};
                let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(c, "GET /orders/{number} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
                let mut text = String::new();
                let _ = c.read_to_string(&mut text);
                let _ = tell.send(text);
            });
        }
        // Two requests at once: each is looked at in its turn, and both are answered.
        slow(&mut s, "both requests", |s| at(s, &file, 15) && s.state().debug().unwrap().debugger.waiting().len() == 1 && value(s, "text").is_some());
        for _ in 0..2 {
            slow(&mut s, "a request", |s| now(s) == Now::Stopped && value(s, "text").is_some());
            go(&mut s, DebugCommand::Resume);
        }
        let mut answers: Vec<String> = (0..2).map(|_| asked.1.recv_timeout(Duration::from_secs(20)).unwrap()).map(|a| a.lines().last().unwrap().to_owned()).collect();
        answers.sort();
        assert_eq!(answers, ["order 7", "order 8"]);
        s.dispatch(Command::StopLaunch(On::Focus));
        slow(&mut s, "its end", over);
        s.clear_breakpoints();
        all_gone(&mut s, &root);
    }
}

/// As above: values with their own text, a list's elements, and library frames, whose lines are those of the text shown,
/// also where JDT LS has only the class.
#[test]
fn the_installed_java_debug_shows_values_and_library_sources() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let compiled = root.join("compiled");
    std::fs::create_dir_all(&compiled).unwrap();
    std::fs::write(compiled.join("Each.java"), "package tools;\n\npublic class Each {\n\n\n\n    /** Long ago. */\n\n\n    public static void run(Runnable todo) {\n\n\n        System.nanoTime();\n\n        todo.run();\n    }\n}\n").unwrap();
    // A repository with a jar and no sources.
    let held = compiled.join("tools/each/1.0");
    std::fs::create_dir_all(&held).unwrap();
    std::fs::write(held.join("each-1.0.pom"), "<project><modelVersion>4.0.0</modelVersion><groupId>tools</groupId><artifactId>each</artifactId><version>1.0</version></project>").unwrap();
    for command in [&["javac", "-g", "-d", "out", "Each.java"][..], &["jar", "--create", "--file", "tools/each/1.0/each-1.0.jar", "-C", "out", "."]] {
        assert!(std::process::Command::new(command[0]).args(&command[1..]).current_dir(&compiled).status().unwrap().success());
    }
    let pom = format!("<project><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version><properties><maven.compiler.release>21</maven.compiler.release></properties>
        <dependencies><dependency><groupId>tools</groupId><artifactId>each</artifactId><version>1.0</version></dependency></dependencies><repositories><repository><id>here</id><url>file://{}</url></repository></repositories></project>", compiled.display());
    let main = "package shop;\n\nimport java.util.*;\n\npublic class Main {\n    record Cart(int id, String name) {}\n    public static void main(String[] args) {\n        Integer five = 5;\n        Cart cart = new Cart(1, \"a\");\n        List<Cart> carts = new ArrayList<>(List.of(cart));\n        int[] ints = {1, 2};\n        carts.forEach(c -> {\n            tools.Each.run(() -> {\n                System.out.println(five + ints[0] + c.name());\n            });\n        });\n        System.out.println(ints);\n    }\n}\n";
    let run = "[[configuration]]\nname = \"Shop\"\nkind = \"java\"\nmain_class = \"shop.Main\"\n";
    let mut s = debugging(&root, &[(crate::run_config::FILE, run), ("pom.xml", &pom), ("src/main/java/shop/Main.java", main)], "src/main/java/shop/Main.java");
    let file = root.join("project/src/main/java/shop/Main.java");
    mark(&mut s, &file, 14, |_| {});
    mark(&mut s, &file, 17, |_| {});
    s.dispatch(Command::Launch { name: "Shop".into(), debug: true });
    stopped(&mut s, &file, 14);
    for (name, place, text) in [("Each.run", "each-1.0 · Each.java", "todo.run();"), ("ArrayList.forEach", "java.base · ArrayList.java", "accept(")] {
        let (n, f) = s.state().debug().unwrap().debugger.frames().iter().cloned().enumerate().find(|(_, f)| f.name.starts_with(name)).unwrap();
        go(&mut s, DebugCommand::SelectFrame(n));
        slow(&mut s, "its source", |s| at(s, f.path.as_ref().unwrap(), f.line as usize));
        let shown = s.state().view(s.state().active().unwrap().id()).unwrap().snapshot();
        let line = shown.range(shown.line_range(f.line as usize - 1).unwrap()).unwrap();
        assert!(line.contains(text) && s.state().debug_headline().unwrap().1.contains(&format!("{place}:{}", f.line)), "{line} {:?}", s.state().debug_headline());
    }
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &file, 17);
    slow(&mut s, "the values' texts", |s| value(s, "five").is_some_and(|v| v.ends_with(" \"5\"")) && value(s, "cart").is_some_and(|v| v.ends_with(" \"Cart[id=1, name=a]\"")) && value(s, "carts").is_some_and(|v| v.ends_with(" size=1")));
    let key = s.state().debug().unwrap().debugger.variable_rows().into_iter().find(|r| r.name == "carts").unwrap().key;
    go(&mut s, DebugCommand::Toggle(key));
    slow(&mut s, "the list's elements", |s| value(s, "0").is_some_and(|v| v.ends_with(" \"Cart[id=1, name=a]\"")));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    all_gone(&mut s, &root);
}

/// With the installed tools and JDT LS, as [`no_port_of_java_debug_is_open`] needs them: a build with no Java file open.
#[test]
fn the_installed_java_debug_debugs_kotlin() {
    if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
    for tool in ["m", "g"] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let project = root.join("project");
        crate::run_config::kotlin::tests::shop(&root);
        std::fs::rename(root.join(tool), &project).unwrap();
        let (main, test) = (project.join("src/main/kotlin/shop/Main.kt"), project.join("src/test/kotlin/CartTests.kt"));
        let mut s = opened(&root, &[], "src/main/kotlin/shop/Main.kt");
        mark(&mut s, &main, 7, |b| b.condition = Some("price == 2 && sum == 40".into()));
        mark(&mut s, &main, 5, |b| b.log_message = Some("of {prices.size()}".into()));
        mark(&mut s, &main, 26, |_| {});
        // No Java file is open: the first Debug starts JDT LS.
        s.dispatch(Command::LaunchFile { debug: true });
        assert!(said(&s).ends_with("which starts now: debug again when it is ready"), "{}", said(&s));
        wait_for(&mut s, 90, "JDT LS", |s| s.state.semantics.debugs_java());
        s.dispatch(Command::LaunchFile { debug: true });
        stopped(&mut s, &main, 7);
        let names: Vec<String> = s.state().debug().unwrap().debugger.variable_rows().iter().filter(|r| r.depth > 0).map(|r| r.name.clone()).collect();
        assert!(["price", "sum", "this"].iter().all(|n| names.iter().any(|m| m == n)) && !names.iter().any(|n| n.starts_with("$i$")), "{names:?}");
        assert_eq!((evaluate(&mut s, "price + sum").as_str(), evaluate(&mut s, "prices.size()").as_str(), evaluate(&mut s, "new Cart(prices).total()").as_str()), ("42", "2", "42"));
        // The loop is in Kotlin's own library: its lines count as the call's.
        let mut lines = Vec::new();
        while !at(&s, &main, 9) {
            go(&mut s, DebugCommand::Step(debug_core::Step::Over));
            slow(&mut s, "a step", |s| over(s) || now(s) == Now::Stopped && !s.state().debug().unwrap().debugger.frames().is_empty());
            assert!(lines.len() < 9 && !over(&s), "{lines:?}");
            lines.push(s.state().debug().unwrap().debugger.frames()[0].line);
        }
        assert!(lines.iter().all(|l| (6..=9).contains(l)), "{lines:?}");
        go(&mut s, DebugCommand::Resume);
        stopped(&mut s, &main, 26);
        assert_eq!((value(&s, "total").as_deref(), evaluate(&mut s, "total * 2").as_str()), (Some("42"), "84"));
        go(&mut s, DebugCommand::Resume);
        slow(&mut s, "its end", over);
        assert!(tab_text(&s).contains("42 euro") && console(&s).iter().any(|l| l.trim() == "of 2"), "{:?} {}", console(&s), tab_text(&s));
        s.clear_breakpoints();
        // A test whose name has spaces and a comma, and the file's other class.
        mark(&mut s, &test, 14, |_| {});
        s.dispatch(Command::DebugTests(RunScope::Line(13)));
        stopped(&mut s, &test, 14);
        go(&mut s, DebugCommand::Resume);
        slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
        assert_eq!(said(&s), "Debug JUnit: CartTest.Breaks (1) #x: 0 passed, 1 failed");
        s.clear_breakpoints();
        mark(&mut s, &test, 23, |_| {});
        s.dispatch(Command::DebugTests(RunScope::Line(22)));
        stopped(&mut s, &test, 23);
        go(&mut s, DebugCommand::Resume);
        slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
        assert_eq!(said(&s), "Debug JUnit: SecondTest.runs: 1 passed, 0 failed");
        s.clear_breakpoints();
        all_gone(&mut s, &root);
    }
}
