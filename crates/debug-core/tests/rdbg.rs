//! The client against Ruby's real debug gem. Opt-in: `LENZ_RDBG_TESTS=1 cargo test -p debug-core --test rdbg`, with
//! `rdbg` on PATH (the `debug` gem, Ruby 2.7 or later). Without it the test says so and passes.
#![cfg(unix)]

use std::{
    path::Path,
    process::{Child, Command, Stdio},
    sync::{atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

use debug_core::{Adapter, Connection, ConsoleKind, Debugger, Fold, Incoming, Paths, Spec, Status, Step};

static GEM: Adapter = Adapter {
    id: "rdbg", begin: "launch", launch: |_| serde_json::json!({}), lingers: false, attach: || serde_json::json!({"nonstop": true}), name: "debug gem",
    update: "update it (gem \"debug\")", threads: "it is not paused in Ruby code", terminal: false, no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
};

fn paths() -> Paths {
    Paths { opened: "/".into(), real: "/".into() }
}

const SCRIPT: &str = "def add(a, b)\n  sum = a + b\n  sum\nend\nx = add(1, 2)\nputs \"x=#{x}\"\n";

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Driver {
    d: Debugger,
    c: Connection,
    rx: mpsc::Receiver<Incoming>,
    closed: bool,
    /// Lines the reader skipped before frames (the gem's console output when connecting early).
    stray: usize,
}

impl Driver {
    fn flush(&mut self) {
        for m in self.d.take_outbox() {
            let _ = self.c.send(&m);
        }
    }

    /// Feed messages until `done` holds; panics after ten seconds.
    fn until(&mut self, what: &str, done: impl Fn(&Debugger) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        self.flush();
        while !done(&self.d) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(Incoming::Message(m)) => self.d.handle(&m),
                Ok(Incoming::Closed { stray, .. }) => { self.closed = true; self.stray = stray; self.d.closed() }
                Err(_) => panic!("timed out waiting for {what}; console: {:?}", self.d.console().collect::<Vec<_>>()),
            }
            self.flush();
        }
    }
}

#[test]
fn a_breakpoint_stops_a_ruby_script_and_its_state_can_be_read_and_stepped() {
    if std::env::var_os("LENZ_RDBG_TESTS").is_none() {
        eprintln!("skipped: set LENZ_RDBG_TESTS=1 with rdbg on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("add.rb");
    std::fs::write(&script, SCRIPT).unwrap();
    let sock = dir.path().join("dap.sock");
    let _program = Program(Command::new("rdbg").arg("--open").arg(format!("--sock-path={}", sock.display())).arg("-c").arg("--")
        .arg("ruby").arg(&script).current_dir(dir.path()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("rdbg on PATH"));
    let (tx, rx) = mpsc::channel();
    let started = Instant::now();
    // As soon as the socket accepts: the reader tolerates the gem's console lines before the first frame.
    let c = Connection::connect(&sock, Duration::from_secs(20), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
    let mut d = Debugger::new(&GEM, &paths(), serde_json::json!({}));
    d.set_breakpoints(&script, vec![Spec { line: 2, ..Spec::default() }]);
    let mut run = Driver { d, c, rx, closed: false, stray: 0 };

    run.until("the stop at line 2", |d| d.selected_frame().is_some() && d.variable_rows().iter().any(|r| r.name == "a"));
    eprintln!("stopped {:?} after launch", started.elapsed());
    let top = run.d.selected_frame().unwrap().clone();
    assert_eq!((top.line, top.path.as_deref()), (2, Some(script.as_path())));
    assert_eq!(run.d.stop().unwrap().reason, "breakpoint");
    let rows = run.d.variable_rows();
    // The gem lets any object be opened, an Integer too (its `#class`).
    let value = |name: &str| rows.iter().find(|r| r.name == name).map(|r| (r.value.clone(), r.kind.clone(), r.fold));
    assert_eq!(value("a"), Some(("1".into(), Some("Integer".into()), Fold::Closed)));
    assert_eq!(value("b"), Some(("2".into(), Some("Integer".into()), Fold::Closed)));
    assert_eq!(run.d.breakpoints(&script)[0].verified, Some(true));

    run.d.evaluate("a + b");
    run.until("the evaluation", |d| d.console().any(|l| l.kind == ConsoleKind::Result));
    assert_eq!(run.d.console().find(|l| l.kind == ConsoleKind::Result).unwrap().text, "3");

    run.d.add_watch("a * 10");
    run.until("the watch", |d| d.watches()[0].value.is_some());
    assert_eq!(run.d.watches()[0].value, Some(Ok("10".into())));

    assert!(run.d.step(Step::Over));
    // Frames arrive first; the variables follow from their scopes.
    run.until("the step to line 3 and its variables", |d| d.selected_frame().is_some_and(|f| f.line == 3) && d.variable_rows().iter().any(|r| r.name == "sum"));
    assert!(run.d.variable_rows().iter().any(|r| r.name == "sum" && r.value == "3"));

    assert!(run.d.step(Step::Out));
    run.until("the step out", |d| *d.status() == Status::Stopped && d.selected_frame().is_some());
    assert!(run.d.frames().iter().any(|f| f.path.as_deref() == Some(Path::new(&script))));

    assert!(run.d.resume());
    run.until("the program's end", |d| *d.status() == Status::Ended);
    assert!(run.closed || *run.d.status() == Status::Ended);
}

/// `GET path` on localhost `port`: the response's status code, or `None` when nothing answers.
fn http_get(port: u16, path: &str) -> Option<u16> {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(60))).ok()?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").ok()?;
    let mut answer = String::new();
    s.read_to_string(&mut answer).ok()?;
    answer.split_whitespace().nth(1)?.parse().ok()
}

/// A Rails server under the debugger, through this crate's client exactly as Lenz uses it, connecting the moment the
/// socket accepts, `LENZ_RDBG_RAILS_RUNS` times (default 10). Opt-in: `LENZ_RDBG_RAILS_APP` names a Rails app whose
/// `PostsController#index` assigns `count` on line 7 (docs/research/ruby-debugger-dap.md), with its bundle installed.
#[test]
fn a_rails_server_stops_at_a_breakpoint_answers_and_ends_every_time() {
    let Some(app) = std::env::var_os("LENZ_RDBG_RAILS_APP").map(std::path::PathBuf::from) else {
        eprintln!("skipped: set LENZ_RDBG_RAILS_APP to a Rails app (see the doc comment)");
        return;
    };
    let runs: usize = std::env::var("LENZ_RDBG_RAILS_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(10);
    let controller = app.join("app/controllers/posts_controller.rb");
    let mut strays = Vec::new();
    for run_no in 0..runs {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("dap.sock");
        let port = 3990 + run_no as u16;
        let started = Instant::now();
        let mut program = Program(Command::new("bundle").args(["exec", "rdbg", "--open"]).arg(format!("--sock-path={}", sock.display()))
            .args(["-c", "--", "bin/rails", "server", "-p", &port.to_string()]).env("DISABLE_SPRING", "1")
            .current_dir(&app).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("bundle on PATH"));
        let (tx, rx) = mpsc::channel();
        let c = Connection::connect(&sock, Duration::from_secs(60), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
        let mut d = Debugger::new(&GEM, &paths(), serde_json::json!({}));
        d.set_breakpoints(&controller, vec![Spec { line: 7, ..Spec::default() }]);
        let mut run = Driver { d, c, rx, closed: false, stray: 0 };
        run.until("the configuration", |d| *d.status() == Status::Running);
        let deadline = Instant::now() + Duration::from_secs(60);
        while http_get(port, "/up").is_none() {
            assert!(Instant::now() < deadline, "run {run_no}: Rails did not answer");
            std::thread::sleep(Duration::from_millis(50));
        }
        let request = std::thread::spawn(move || http_get(port, "/posts"));
        run.until("the stop in PostsController#index", |d| d.variable_rows().iter().any(|r| r.name == "count"));
        let stopped = started.elapsed();
        assert_eq!(run.d.selected_frame().map(|f| (f.line, f.path.clone())), Some((7, Some(controller.clone()))));
        run.d.evaluate("count + 1");
        run.until("the evaluation", |d| d.console().any(|l| l.kind == ConsoleKind::Result));
        assert!(run.d.resume());
        run.flush();
        assert_eq!(request.join().unwrap(), Some(200), "run {run_no}: the request completes after Resume");
        run.d.disconnect(true);
        run.until("the end", |d| *d.status() == Status::Ended);
        let ended = Instant::now();
        while program.0.try_wait().unwrap().is_none() && ended.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(20)); }
        assert!(program.0.try_wait().unwrap().is_some(), "run {run_no}: the server exits after disconnect");
        // The reader's count of stray lines arrives with the connection's end.
        while !run.closed {
            match run.rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Incoming::Closed { stray, .. }) => { run.closed = true; run.stray = stray }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        eprintln!("run {run_no}: stopped {stopped:?} after the launch; {} stray lines before the first frame", run.stray);
        strays.push(run.stray);
    }
    eprintln!("{runs} runs passed; {} began with stray lines", strays.iter().filter(|&&n| n > 0).count());
}

/// Attach to Debugger: a program already running under `rdbg --open --nonstop` keeps running after the attach,
/// stops at a breakpoint set through it, and goes on after the client detaches.
#[test]
fn attaching_to_a_running_program_stops_it_at_a_breakpoint_and_detaching_lets_it_run() {
    if std::env::var_os("LENZ_RDBG_TESTS").is_none() {
        eprintln!("skipped: set LENZ_RDBG_TESTS=1 with rdbg on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("loop.rb");
    // Line 2 runs every 20 ms; the file `ticks` counts the loop.
    std::fs::write(&script, "def tick(n)\n  File.write(\"ticks\", n.to_s)\nend\nn = 0\nloop { n += 1; tick(n); sleep 0.02 }\n").unwrap();
    let sock = dir.path().join("rdbg-attach.sock");
    let mut program = Program(Command::new("rdbg").args(["--open", "--nonstop"]).arg(format!("--sock-path={}", sock.display())).arg("-c").arg("--")
        .arg("ruby").arg(&script).current_dir(dir.path()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("rdbg on PATH"));
    let ticks = || std::fs::read_to_string(dir.path().join("ticks")).ok().and_then(|t| t.parse::<u64>().ok()).unwrap_or(0);
    let deadline = Instant::now() + Duration::from_secs(20);
    while ticks() < 3 { assert!(Instant::now() < deadline, "the program runs before anything attaches"); std::thread::sleep(Duration::from_millis(20)) }
    let (tx, rx) = mpsc::channel();
    let c = Connection::connect(&sock, Duration::from_secs(20), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
    let mut d = Debugger::attach(&GEM, &paths());
    d.set_breakpoints(&script, vec![Spec { line: 2, ..Spec::default() }]);
    let mut run = Driver { d, c, rx, closed: false, stray: 0 };
    run.until("the stop in tick", |d| d.variable_rows().iter().any(|r| r.name == "n"));
    assert_eq!(run.d.selected_frame().map(|f| f.line), Some(2));
    let stopped_at = ticks();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(ticks(), stopped_at, "stopped: the loop waits");
    // Detach: the breakpoint goes with the client and the loop goes on.
    run.d.set_breakpoints(&script, Vec::new());
    assert!(run.d.resume());
    run.d.disconnect(false);
    run.flush();
    let deadline = Instant::now() + Duration::from_secs(10);
    while ticks() < stopped_at + 5 { assert!(Instant::now() < deadline, "the program goes on after the detach"); std::thread::sleep(Duration::from_millis(20)) }
    assert!(program.0.try_wait().unwrap().is_none(), "detaching does not end the program");
}

/// A hit count goes to the gem as DAP's `hitCondition`: `3` stops on the third call only.
#[test]
fn a_hit_count_stops_on_that_hit() {
    if std::env::var_os("LENZ_RDBG_TESTS").is_none() {
        eprintln!("skipped: set LENZ_RDBG_TESTS=1 with rdbg on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("hits.rb");
    std::fs::write(&script, "def tick(n)\n  n * 2\nend\n5.times { |i| tick(i + 1) }\n").unwrap();
    let sock = dir.path().join("dap.sock");
    let _program = Program(Command::new("rdbg").arg("--open").arg(format!("--sock-path={}", sock.display())).arg("-c").arg("--")
        .arg("ruby").arg(&script).current_dir(dir.path()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("rdbg on PATH"));
    let (tx, rx) = mpsc::channel();
    let c = Connection::connect(&sock, Duration::from_secs(20), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
    let mut d = Debugger::new(&GEM, &paths(), serde_json::json!({}));
    d.set_breakpoints(&script, vec![Spec { line: 2, hit_condition: Some("3".into()), ..Spec::default() }]);
    let mut run = Driver { d, c, rx, closed: false, stray: 0 };
    run.until("the configuration", |d| *d.status() != Status::Starting);
    if !run.d.capabilities().hits {
        // An older gem (Ruby 3.3's bundled 1.9) has no hit counts: the breakpoint is not sent, and nothing stops.
        eprintln!("this debug gem has no hit counts");
        assert!(run.d.breakpoints(&script)[0].message.as_deref().is_some_and(|m| m.contains("no hit counts")));
        run.until("the program's end", |d| *d.status() == Status::Ended || d.stop().is_some());
        assert!(run.d.stop().is_none(), "nothing stopped");
        return;
    }
    run.until("the third call", |d| d.variable_rows().iter().any(|r| r.name == "n"));
    assert_eq!(run.d.variable_rows().iter().find(|r| r.name == "n").map(|r| r.value.clone()).as_deref(), Some("3"));
    assert!(run.d.resume());
    run.until("the program's end", |d| *d.status() == Status::Ended);
}

/// Every thread stops with the one at the breakpoint: another one's stack can be read where it waits.
#[test]
fn another_thread_shows_where_it_waits() {
    if std::env::var_os("LENZ_RDBG_TESTS").is_none() {
        eprintln!("skipped: set LENZ_RDBG_TESTS=1 with rdbg on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("threads.rb");
    // `busy` keeps running Ruby (the debugger pauses it on its next line); `waiter` blocks in a queue.
    std::fs::write(&script, "def busy\n  i = 0\n  loop { i += 1; break if $done }\nend\ndef waiter(q)\n  q.pop\nend\nq = Queue.new\nb = Thread.new { busy }\nw = Thread.new { waiter(q) }\nsleep 0.3\nx = 1\n$done = true\nq << x\nb.join\nw.join\n").unwrap();
    let sock = dir.path().join("dap.sock");
    let _program = Program(Command::new("rdbg").arg("--open").arg(format!("--sock-path={}", sock.display())).arg("-c").arg("--")
        .arg("ruby").arg(&script).current_dir(dir.path()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("rdbg on PATH"));
    let (tx, rx) = mpsc::channel();
    let c = Connection::connect(&sock, Duration::from_secs(20), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
    let mut d = Debugger::new(&GEM, &paths(), serde_json::json!({}));
    d.set_breakpoints(&script, vec![Spec { line: 12, ..Spec::default() }]);
    let mut run = Driver { d, c, rx, closed: false, stray: 0 };
    run.until("the stop and the threads", |d| d.selected_frame().is_some_and(|f| f.line == 12) && d.threads().len() >= 3);
    let main = run.d.selected_thread().unwrap();
    let others: Vec<i64> = run.d.threads().iter().map(|t| t.id).filter(|&t| t != main).collect();
    let (mut busy, mut blocked) = (false, false);
    for t in others {
        assert!(run.d.select_thread(t));
        run.until("the thread's frames or the reason they cannot be read", |d| !d.frames().is_empty() || d.thread_unreadable());
        busy |= run.d.frames().iter().any(|f| f.name.contains("busy") && f.line == 3);
        blocked |= run.d.thread_unreadable() && run.d.console().any(|l| l.text.contains("cannot read thread"));
    }
    // debug 1.9 (Ruby 3.3's bundled gem, without hit counts either) reads only the thread that stopped.
    let older = !run.d.capabilities().hits;
    if older { eprintln!("an older debug gem: no other thread's stack") } else { assert!(busy, "the thread running Ruby shows its stack in `busy`") }
    assert!(blocked, "the thread blocked in the queue says why it has no stack");
    assert!(run.d.select_thread(main));
    run.until("the main thread's frames", |d| d.selected_frame().is_some_and(|f| f.line == 12));
    assert!(run.d.resume());
    run.until("the program's end", |d| *d.status() == Status::Ended);
}

/// Hover and inline values read instance, class and global variables quietly, without echo, and a failure is
/// kept as such.
#[test]
fn values_are_read_quietly_for_hover() {
    if std::env::var_os("LENZ_RDBG_TESTS").is_none() {
        eprintln!("skipped: set LENZ_RDBG_TESTS=1 with rdbg on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("quiet.rb");
    std::fs::write(&script, "$hits = 7\nclass Cart\n  @@made = 2\n  def initialize\n    @items = [1, 2]\n    total = @items.sum\n    total\n  end\nend\nCart.new\n").unwrap();
    let sock = dir.path().join("dap.sock");
    let _program = Program(Command::new("rdbg").arg("--open").arg(format!("--sock-path={}", sock.display())).arg("-c").arg("--")
        .arg("ruby").arg(&script).current_dir(dir.path()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("rdbg on PATH"));
    let (tx, rx) = mpsc::channel();
    let c = Connection::connect(&sock, Duration::from_secs(20), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
    let mut d = Debugger::new(&GEM, &paths(), serde_json::json!({}));
    d.set_breakpoints(&script, vec![Spec { line: 7, ..Spec::default() }]);
    let mut run = Driver { d, c, rx, closed: false, stray: 0 };
    run.until("the stop", |d| d.local("total").is_some());
    assert_eq!(run.d.local("total").map(|(v, _)| v), Some("3"));
    let said = run.d.console().len();
    for e in ["@items", "@@made", "$hits", "self", "@nothing_here"] { assert!(run.d.ask_quietly(e)) }
    run.until("the values", |d| ["@items", "@@made", "$hits", "self", "@nothing_here"].iter().all(|e| !matches!(d.peek(e), debug_core::Peek::Asking)));
    let shown: Vec<String> = ["@items", "@@made", "$hits", "self", "@nothing_here"].iter().map(|e| format!("{e}: {:?}", run.d.peek(e))).collect();
    eprintln!("{shown:?}");
    assert_eq!(run.d.peek("@items"), debug_core::Peek::Value("[1, 2]"), "{shown:?}");
    assert_eq!(run.d.peek("$hits"), debug_core::Peek::Value("7"), "{shown:?}");
    assert_eq!(run.d.peek("@@made"), debug_core::Peek::Value("2"), "{shown:?}");
    assert!(matches!(run.d.peek("self"), debug_core::Peek::Value(v) if v.contains("Cart")), "{shown:?}");
    assert!(matches!(run.d.peek("@nothing_here"), debug_core::Peek::Value("nil") | debug_core::Peek::Failed(_)), "{shown:?}");
    assert_eq!(run.d.console().len(), said, "nothing said in the console");
    // The Evaluate window's code: a method defined and called, many lines, in the frame; its answer a tree.
    run.d.inspect(debug_core::Slot::Window, "def twice(x)\n  x * 2\nend\ntwice(total) + @items.size");
    run.until("the code's answer", |d| d.inspected(debug_core::Slot::Window).is_some_and(|i| i.answer != debug_core::Answer::Asking));
    assert!(matches!(&run.d.inspected(debug_core::Slot::Window).unwrap().answer, debug_core::Answer::Value { value, .. } if value == "8"), "{:?}", run.d.inspected(debug_core::Slot::Window));
    run.d.inspect(debug_core::Slot::Line, "@items");
    run.until("the line's answer", |d| matches!(d.inspected(debug_core::Slot::Line).map(|i| &i.answer), Some(debug_core::Answer::Value { .. })));
    let rows = run.d.inspect_rows(debug_core::Slot::Line);
    assert_eq!(rows[0].fold, Fold::Closed, "an array opens: {rows:?}");
    run.d.toggle(&rows[0].key.clone());
    run.until("its elements", |d| d.inspect_rows(debug_core::Slot::Line).len() >= 3);
    let rows = run.d.inspect_rows(debug_core::Slot::Line);
    assert_eq!(rows.iter().skip(1).map(|r| r.value.as_str()).collect::<Vec<_>>(), ["1", "2"], "its elements: {rows:?}");
    assert!(run.d.resume());
    run.until("the program's end", |d| *d.status() == Status::Ended);
}
