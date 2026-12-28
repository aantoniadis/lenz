//! The client against Go's real debugger, Delve. Opt-in: `LENZ_GO_TESTS=1 cargo test -p debug-core --test delve`, with
//! `go` and `dlv` on PATH. Without it the tests say so and pass.
#![cfg(unix)]

use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

use debug_core::{Adapter, Answer, Connection, ConsoleKind, Debugger, Incoming, Paths, Slot, Spec, Status, Step};
use serde_json::json;

static DLV: Adapter = Adapter {
    id: "go", begin: "attach", attach: || json!({"mode": "remote"}), lingers: true, name: "Delve", update: "update it", threads: "it is running", terminal: false, no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    launch: |p| {
        let mut args = json!({"mode": "remote", "hideSystemGoroutines": true});
        if p.opened != p.real { args["substitutePath"] = json!([{"from": p.opened, "to": p.real}]) }
        args
    },
};

const MAIN: &str = "package main

import (
	\"fmt\"
	\"os\"
	\"time\"
)

type visitor struct {
	name string
	tags map[string]int
}

func greet(v *visitor, n int) string {
	line := \"hello \" + v.name
	return line
}

func main() {
	v := &visitor{name: \"Ada\", tags: map[string]int{\"a\": 1}}
	for i := 0; i < 5; i++ {
		fmt.Println(greet(v, i))
	}
	if len(os.Args) > 1 && os.Args[1] == \"panic\" {
		var none *visitor
		fmt.Println(none.name)
	}
	for len(os.Args) > 1 && os.Args[1] == \"serve\" {
		time.Sleep(20 * time.Millisecond)
	}
	os.Exit(3)
}
";

struct Run {
    d: Debugger,
    c: Connection,
    rx: mpsc::Receiver<Incoming>,
    dlv: Child,
    dir: tempfile::TempDir,
    main: PathBuf,
}

impl Run {
    /// The program under Delve with argument `arg`, its folder opened through a link; `None` unless asked for.
    fn start(arg: &str, prepare: impl FnOnce(&mut Debugger, &Path)) -> Option<Self> {
        if std::env::var_os("LENZ_GO_TESTS").is_none() {
            eprintln!("skipped: set LENZ_GO_TESTS=1 with go and dlv on PATH");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap().join("real");
        let opened = real.with_file_name("link");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &opened).unwrap();
        std::fs::write(real.join("go.mod"), "module example.com/hello\n\ngo 1.21\n").unwrap();
        std::fs::write(real.join("main.go"), MAIN).unwrap();
        let sock = dir.path().join("dap.sock");
        let dlv = Command::new("dlv").args(["debug", ".", "--headless"]).arg(format!("--listen=unix:{}", sock.display())).arg(format!("--output={}", dir.path().join("built").display()))
            .args(["--", arg]).current_dir(&opened).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().expect("dlv on PATH");
        let (tx, rx) = mpsc::channel();
        let c = Connection::connect(&sock, Duration::from_secs(60), &AtomicBool::new(false), move |m| { let _ = tx.send(m); }).unwrap();
        let mut d = Debugger::new(&DLV, &Paths { opened: opened.clone(), real }, serde_json::json!({}));
        d.set_exception_filters(vec!["unrecovered-panic".into(), "runtime-fatal-throw".into()]);
        let main = opened.join("main.go");
        prepare(&mut d, &main);
        Some(Self { d, c, rx, dlv, dir, main })
    }

    fn until(&mut self, what: &str, done: impl Fn(&Debugger) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        self.flush();
        while !done(&self.d) {
            match self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Incoming::Message(m)) => self.d.handle(&m),
                Ok(Incoming::Closed { .. }) => self.d.closed(),
                Err(_) => panic!("timed out waiting for {what}; console: {:?}", self.d.console().collect::<Vec<_>>()),
            }
            self.flush();
        }
    }

    fn flush(&mut self) {
        for m in self.d.take_outbox() { let _ = self.c.send(&m); }
    }

    fn stops_at(&mut self, line: u32) {
        self.until(&format!("the stop at line {line}"), |d| d.selected_frame().is_some_and(|f| f.line == line) && d.variable_rows().len() > 1);
        assert_eq!(self.d.selected_frame().unwrap().path.as_deref(), Some(self.main.as_path()), "the file as it was opened");
    }

    /// Delve goes, and leaves neither the program it built nor a process.
    fn gone(mut self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.dlv.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "dlv waits on");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!self.dir.path().join("built").exists());
        let group = Command::new("pgrep").args(["-g", &self.dlv.id().to_string()]).output().unwrap();
        assert!(group.stdout.is_empty(), "left: {}", String::from_utf8_lossy(&group.stdout));
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.dlv.kill();
        let _ = self.dlv.wait();
    }
}

fn at(line: u32) -> Spec {
    Spec { line, ..Spec::default() }
}

#[test]
fn a_go_program_stops_steps_shows_its_values_and_says_its_own_exit() {
    let Some(mut run) = Run::start("", |d, main| d.set_breakpoints(main, vec![at(15)])) else { return };
    run.stops_at(15);
    assert_eq!(run.d.breakpoints(&run.main)[0].verified, Some(true));
    let rows = run.d.variable_rows();
    let v = rows.iter().find(|r| r.name == "v").unwrap();
    assert_eq!((v.kind.as_deref(), v.expression.as_deref()), (Some("*main.visitor"), Some("v")));
    run.d.toggle(&v.key.clone());
    run.until("its fields", |d| d.variable_rows().iter().any(|r| r.name == "name"));
    let name = run.d.variable_rows().into_iter().find(|r| r.name == "name").unwrap();
    // What the row says reads it is read again.
    run.d.inspect(Slot::Line, &name.expression.unwrap());
    run.until("the value", |d| d.inspected(Slot::Line).is_some_and(|i| i.answer != Answer::Asking));
    assert!(matches!(&run.d.inspected(Slot::Line).unwrap().answer, Answer::Value { value, .. } if value == "\"Ada\""), "{:?}", run.d.inspected(Slot::Line));
    run.d.evaluate("nothing");
    run.until("the refusal", |d| d.console().any(|l| l.kind == ConsoleKind::Error));
    assert_eq!(run.d.console().next_back().unwrap().text, "could not find symbol value for nothing");
    run.d.add_watch("v.tags[\"a\"]");
    run.until("the watch", |d| d.watches()[0].value.is_some());
    assert_eq!(run.d.watches()[0].value, Some(Ok("1".into())));

    assert!(run.d.step(Step::Over));
    run.stops_at(16);
    assert!(run.d.variable_rows().iter().any(|r| r.name == "line" && r.value == "\"hello Ada\""));
    assert!(run.d.step(Step::Out));
    run.stops_at(22);
    run.d.set_breakpoints(&run.main.clone(), vec![at(22)]);
    assert!(run.d.resume());
    run.stops_at(22);
    assert!(run.d.step(Step::Into));
    run.stops_at(14);
    run.d.set_breakpoints(&run.main.clone(), Vec::new());
    assert!(run.d.resume());
    run.until("its end", |d| *d.status() == Status::Ended);
    assert_eq!(run.d.exit_code(), Some(3));
    run.gone();
}

#[test]
fn a_hit_count_a_log_point_and_a_wrong_condition_do_what_they_say() {
    let Some(mut run) = Run::start("", |d, main| d.set_breakpoints(main, vec![
        Spec { hit_condition: Some("3".into()), ..at(15) },
        Spec { log_message: Some("n is {n}".into()), ..at(16) },
        Spec { condition: Some("nope &&".into()), ..at(22) },
    ])) else { return };
    run.stops_at(15);
    run.d.inspect(Slot::Line, "n");
    run.until("n", |d| d.inspected(Slot::Line).is_some_and(|i| i.answer != Answer::Asking));
    assert!(matches!(&run.d.inspected(Slot::Line).unwrap().answer, Answer::Value { value, .. } if value == "2"));
    assert_eq!(run.d.console().filter(|l| l.text.contains("n is")).count(), 2);
    let wrong = &run.d.breakpoints(&run.main)[2];
    assert_eq!((wrong.verified, wrong.message.as_deref()), (Some(false), Some("1:8: expected operand, found 'EOF'")));
    // Stop while paused.
    run.d.disconnect(true);
    run.until("its end", |d| *d.status() == Status::Ended);
    assert_eq!(run.d.exit_code(), None);
    run.gone();
}

#[test]
fn a_panic_shows_the_programs_own_frame() {
    let Some(mut run) = Run::start("panic", |_, _| {}) else { return };
    run.stops_at(26);
    assert!(run.d.selected_index() > 0 && run.d.frames()[0].subtle, "Go's own come first");
    assert_eq!(run.d.stop().unwrap().reason, "exception");
    assert!(run.d.resume());
    run.until("its end", |d| *d.status() == Status::Ended);
    assert_eq!(run.d.exit_code(), Some(2));
    run.gone();
}

#[test]
fn a_running_program_takes_breakpoints_pauses_and_stops() {
    let Some(mut run) = Run::start("serve", |_, _| {}) else { return };
    run.until("it to run", |d| *d.status() == Status::Running);
    run.d.set_breakpoints(&run.main.clone(), vec![at(29)]);
    run.stops_at(29);
    run.d.set_breakpoints(&run.main.clone(), Vec::new());
    assert!(run.d.resume());
    std::thread::sleep(Duration::from_millis(100));
    assert!(run.d.pause());
    run.until("the pause", |d| d.selected_frame().is_some());
    assert!(run.d.resume());
    // Stop while running.
    run.d.disconnect(true);
    run.until("its end", |d| *d.status() == Status::Ended);
    run.gone();
}
