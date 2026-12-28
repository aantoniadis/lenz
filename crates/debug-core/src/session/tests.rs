use super::*;

static GEM: Adapter = Adapter {
    id: "rdbg", begin: "launch", launch: |_| json!({}), lingers: false, attach: || json!({"nonstop": true}), name: "debug gem", update: "update it (gem \"debug\")",
    threads: "the debug gem reads a thread's stack only while it is paused in Ruby code", terminal: false, no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
};

fn paths() -> Paths {
    Paths { opened: "/link".into(), real: "/real".into() }
}

/// Answers requests as the Ruby debug gem did in the recorded Rails session (docs/research/ruby-debugger-dap.md),
/// one stop at a time.
struct Fake {
    seq: i64,
    /// Every request the debugger sent, by command.
    seen: Vec<String>,
    /// Requests whose answers the test holds back.
    held: Vec<Value>,
    hold: HashSet<&'static str>,
    /// Whether it says it has hit counts (Ruby 3.3's bundled debug 1.9 does not).
    hits: bool,
}

impl Fake {
    fn new() -> Self {
        Self { seq: 1000, seen: Vec::new(), held: Vec::new(), hold: HashSet::new(), hits: true }
    }

    fn reply(&mut self, d: &mut Debugger, request: &Value, success: bool, body: Value) {
        self.seq += 1;
        d.handle(&json!({"seq": self.seq, "type": "response", "request_seq": request["seq"], "command": request["command"], "success": success, "message": if success { "Success" } else { "boom" }, "body": body}));
    }

    fn event(&mut self, d: &mut Debugger, event: &str, body: Value) {
        self.seq += 1;
        d.handle(&json!({"seq": self.seq, "type": "event", "event": event, "body": body}));
    }

    /// Answer everything in the outbox (and what the answers ask next), except held commands.
    fn run(&mut self, d: &mut Debugger) {
        loop {
            let out = d.take_outbox();
            if out.is_empty() { break }
            for r in out {
                let command = r["command"].as_str().unwrap().to_owned();
                self.seen.push(command.clone());
                if self.hold.contains(command.as_str()) { self.held.push(r); continue }
                self.answer(d, &r);
            }
        }
    }

    fn answer(&mut self, d: &mut Debugger, r: &Value) {
        let args = &r["arguments"];
        match r["command"].as_str().unwrap() {
            "initialize" => {
                self.reply(d, r, true, json!({"supportsConfigurationDoneRequest": true, "supportsConditionalBreakpoints": true,
                    "supportsHitConditionalBreakpoints": self.hits, "supportsLogPoints": true, "exceptionBreakpointFilters": [
                    {"filter": "any", "label": "rescue any exception"}, {"filter": "RuntimeError", "label": "rescue RuntimeError"}]}));
                self.event(d, "initialized", Value::Null);
            }
            "setBreakpoints" => {
                let bps: Vec<Value> = args["breakpoints"].as_array().unwrap().iter().enumerate()
                    .map(|(i, b)| json!({"id": i as i64 + 1, "verified": false, "line": b["line"]})).collect();
                self.reply(d, r, true, json!({"breakpoints": bps}));
            }
            "threads" => self.reply(d, r, true, json!({"threads": [{"id": 1, "name": "#1 bin/rails"}, {"id": 6, "name": "#6 puma srv tp 001"}]})),
            "stackTrace" => {
                let start = args["startFrame"].as_u64().unwrap() as i64;
                let frames: Vec<Value> = (start..(start + 3).min(5)).map(|i| json!({"id": 10 + i, "name": format!("frame{i}"), "line": 7 + i,
                    "source": {"path": format!("/app/f{i}.rb")}})).collect();
                self.reply(d, r, true, json!({"stackFrames": frames, "totalFrames": 5}));
            }
            "scopes" => {
                let f = args["frameId"].as_i64().unwrap();
                self.reply(d, r, true, json!({"scopes": [{"name": "Local variables", "variablesReference": f * 100}, {"name": "Global variables", "variablesReference": 9}]}));
            }
            "variables" => {
                let reference = args["variablesReference"].as_i64().unwrap();
                let vars = if reference == 9 { json!([{"name": "$0", "value": "\"bin/rails\"", "type": "String", "variablesReference": 0}]) }
                    else if reference % 100 == 0 { json!([
                        {"name": "%self", "value": "#<PostsController>", "type": "PostsController", "variablesReference": reference + 1},
                        {"name": "count", "value": "1", "type": "Integer", "variablesReference": 0},
                        {"name": "greeting", "value": "nil", "type": "NilClass", "variablesReference": 0}]) }
                    else { json!([{"name": "@_action_name", "value": "\"index\"", "type": "String", "variablesReference": 0}]) };
                self.reply(d, r, true, json!({"variables": vars}));
            }
            "evaluate" if args["expression"] == "`set panics" => self.reply(d, r, true, json!({"result": "(lldb) set panics\nBreakpoint 7: 2 locations.", "variablesReference": 0})),
            "evaluate" => {
                let e = args["expression"].as_str().unwrap();
                if e == "no_such_name" { self.reply(d, r, false, Value::Null) }
                else { self.reply(d, r, true, json!({"result": format!("<{e}>"), "type": "Object", "variablesReference": if e.starts_with("user") { 777 } else { 0 }})) }
            }
            _ => self.reply(d, r, true, Value::Null),
        }
    }
}

fn started() -> (Debugger, Fake) {
    let mut d = Debugger::new(&GEM, &paths(), json!({}));
    let mut f = Fake::new();
    d.set_breakpoints(Path::new("/app/c.rb"), vec![Spec { line: 7, ..Spec::default() }]);
    f.run(&mut d);
    (d, f)
}

fn stop(d: &mut Debugger, f: &mut Fake) {
    f.event(d, "stopped", json!({"reason": "breakpoint", "threadId": 6, "text": " BP - Line /app/c.rb:7", "allThreadsStopped": true}));
    f.run(d);
}

#[test]
fn the_handshake_configures_breakpoints_and_runs() {
    let (d, f) = started();
    assert_eq!(f.seen, ["initialize", "launch", "setBreakpoints", "setExceptionBreakpoints", "configurationDone"]);
    assert_eq!(*d.status(), Status::Running);
    assert_eq!(d.exception_filters(), [("any".into(), "rescue any exception".into()), ("RuntimeError".into(), "rescue RuntimeError".into())]);
    // Pending until the file loads, as the gem answers a breakpoint in a file not yet required.
    let b = &d.breakpoints(Path::new("/app/c.rb"))[0];
    assert_eq!((b.id, b.verified), (Some(1), Some(false)));
}

#[test]
fn a_breakpoint_event_verifies_a_pending_breakpoint_by_id() {
    let (mut d, mut f) = started();
    let before = d.revision();
    f.event(&mut d, "breakpoint", json!({"reason": "changed", "breakpoint": {"id": 1, "verified": true, "line": 7}}));
    assert_eq!(d.breakpoints(Path::new("/app/c.rb"))[0].verified, Some(true));
    assert!(d.revision() > before);
}

#[test]
fn a_stop_fetches_frames_scopes_and_the_first_scopes_variables_only() {
    let (mut d, mut f) = started();
    f.seen.clear();
    stop(&mut d, &mut f);
    assert_eq!(f.seen, ["threads", "stackTrace", "stackTrace", "scopes", "variables"], "the whole stack, page by page");
    assert_eq!(*d.status(), Status::Stopped);
    assert_eq!(d.stop().unwrap().reason, "breakpoint");
    assert_eq!(d.stop().unwrap().description.as_deref(), Some("BP - Line /app/c.rb:7"));
    assert_eq!(d.frames().len(), 5);
    assert_eq!(d.more_frames(), 0);
    assert_eq!(d.selected_frame().unwrap().path.as_deref(), Some(Path::new("/app/f0.rb")));
    assert_eq!(d.threads().len(), 2);
    let rows = d.variable_rows();
    let shown: Vec<(u16, &str, Fold)> = rows.iter().map(|r| (r.depth, r.name.as_str(), r.fold)).collect();
    assert_eq!(shown, [(0, "Local variables", Fold::Open), (1, "%self", Fold::Closed), (1, "count", Fold::Leaf), (1, "greeting", Fold::Leaf), (0, "Global variables", Fold::Closed)]);
    assert_eq!(rows[2].value, "1");
    assert_eq!(rows[2].kind.as_deref(), Some("Integer"));
}

/// js-debug names a function's scope by the function, and each block has its own.
#[test]
fn every_scope_of_locals_opens_until_the_user_closes_it() {
    let (mut d, mut f) = started();
    f.hold.insert("scopes");
    let stop_in = |d: &mut Debugger, f: &mut Fake, scopes: Value| {
        d.resume();
        stops(d, f, "step", 1);
        let question = f.held.pop().unwrap();
        f.reply(d, &question, true, json!({"scopes": scopes}));
        f.run(d);
    };
    let open = |d: &Debugger| d.variable_rows().into_iter().filter(|r| r.depth == 0).map(|r| (r.name, r.fold == Fold::Open)).collect::<Vec<_>>();
    let scope = |name: &str, hint: Value, n: i64| json!({"name": name, "presentationHint": hint, "variablesReference": n * 100});
    let price = json!([scope("Local: price", json!("locals"), 1), scope("Module", Value::Null, 2)]);
    stop_in(&mut d, &mut f, price.clone());
    assert_eq!(open(&d), [("Local: price".into(), true), ("Module".into(), false)]);
    let end = json!([scope("Block", json!("locals"), 3), scope("Block", json!("locals"), 4), scope("Local: end", json!("locals"), 5), scope("Closure", json!("arguments"), 6)]);
    stop_in(&mut d, &mut f, end.clone());
    assert_eq!(open(&d), [("Block".into(), true), ("Block 2".into(), true), ("Local: end".into(), true), ("Closure".into(), false)]);
    let closed: Vec<String> = vec!["Block 2".into()];
    d.toggle(&closed);
    stop_in(&mut d, &mut f, price);
    stop_in(&mut d, &mut f, end);
    assert_eq!(open(&d), [("Block".into(), true), ("Block 2".into(), false), ("Local: end".into(), true), ("Closure".into(), false)]);
}

#[test]
fn opening_a_node_fetches_its_children_once_and_the_choice_survives_the_next_stop() {
    let (mut d, mut f) = started();
    stop(&mut d, &mut f);
    let key = d.variable_rows()[1].key.clone();
    f.hold.insert("variables");
    d.toggle(&key);
    f.run(&mut d);
    assert_eq!(d.variable_rows()[1].fold, Fold::Loading);
    let held = std::mem::take(&mut f.held);
    assert_eq!(held.len(), 1);
    f.hold.clear();
    f.answer(&mut d, &held[0]);
    let rows = d.variable_rows();
    assert_eq!((rows[1].fold, rows[2].depth, rows[2].name.as_str()), (Fold::Open, 2, "@_action_name"));
    // Resume and stop again: %self stays open and its children are fetched afresh.
    assert!(d.resume());
    f.run(&mut d);
    assert_eq!(*d.status(), Status::Running);
    assert!(d.variable_rows().is_empty());
    f.seen.clear();
    stop(&mut d, &mut f);
    assert_eq!(f.seen.iter().filter(|c| *c == "variables").count(), 2);
    assert_eq!(d.variable_rows()[2].name, "@_action_name");
    // Closing it removes its rows without a request.
    f.seen.clear();
    d.toggle(&key);
    f.run(&mut d);
    assert!(f.seen.is_empty());
    assert_eq!(d.variable_rows().len(), 5);
}

#[test]
fn answers_from_an_earlier_stop_are_dropped() {
    let (mut d, mut f) = started();
    f.hold.insert("stackTrace");
    stop(&mut d, &mut f);
    let old = f.held.pop().unwrap();
    // The user resumes before the frames arrive; the old answer must not show frames while running.
    f.hold.clear();
    assert!(d.resume());
    f.run(&mut d);
    f.answer(&mut d, &old);
    assert!(d.frames().is_empty());
    assert_eq!(*d.status(), Status::Running);
}

#[test]
fn stepping_and_controls_need_a_stop_and_name_the_stopped_thread() {
    let (mut d, mut f) = started();
    assert!(!d.step(Step::Over));
    assert!(!d.resume());
    assert!(d.pause());
    let out = d.take_outbox();
    assert_eq!(out[0]["command"], "pause");
    stop(&mut d, &mut f);
    assert!(!d.pause());
    for (step, command) in [(Step::Over, "next"), (Step::Into, "stepIn"), (Step::Out, "stepOut")] {
        assert!(d.step(step));
        let out = d.take_outbox();
        assert_eq!((out[0]["command"].as_str().unwrap(), out[0]["arguments"]["threadId"].as_i64()), (command, Some(6)));
        assert_eq!(*d.status(), Status::Running);
        stop(&mut d, &mut f);
    }
}

#[test]
fn the_console_shows_input_results_errors_and_program_output_within_its_limit() {
    let (mut d, mut f) = started();
    stop(&mut d, &mut f);
    d.evaluate("count + 1");
    d.evaluate("no_such_name");
    d.evaluate("   ");
    f.event(&mut d, "output", json!({"category": "console", "output": "LOGPOINT count=1\n"}));
    f.event(&mut d, "output", json!({"category": "telemetry", "output": "x"}));
    f.run(&mut d);
    let lines: Vec<(ConsoleKind, &str)> = d.console().map(|l| (l.kind, l.text.as_str())).collect();
    assert_eq!(lines, [(ConsoleKind::Input, "count + 1"), (ConsoleKind::Input, "no_such_name"), (ConsoleKind::Output, "LOGPOINT count=1"),
        (ConsoleKind::Result, "<count + 1>"), (ConsoleKind::Error, "boom")]);
    for i in 0..CONSOLE_LIMIT + 10 { d.note(&format!("{i}")) }
    assert_eq!(d.console().len(), CONSOLE_LIMIT);
    let long = "é".repeat(TEXT_LIMIT);
    d.note(&long);
    let last = d.console().next_back().unwrap();
    assert!(last.text.len() <= TEXT_LIMIT + '…'.len_utf8() && last.text.ends_with('…'));
}

#[test]
fn watches_evaluate_at_each_stop_and_frame() {
    let (mut d, mut f) = started();
    d.add_watch("count");
    d.add_watch("count");
    assert_eq!(d.watches().len(), 1);
    assert_eq!(d.watches()[0].value, None);
    stop(&mut d, &mut f);
    assert_eq!(d.watches()[0].value, Some(Ok("<count>".into())));
    f.seen.clear();
    assert!(d.select_frame(1));
    f.run(&mut d);
    assert_eq!(f.seen, ["scopes", "evaluate", "variables"]);
    assert_eq!(d.selected_frame().unwrap().name, "frame1");
    assert_eq!(d.variable_rows()[0].name, "Local variables");
    d.remove_watch(0);
    assert!(d.watches().is_empty());
    assert!(d.resume());
    assert!(!d.select_frame(0));
}

#[test]
fn another_thread_shows_its_frames_and_steps_act_on_it() {
    let (mut d, mut f) = started();
    stop(&mut d, &mut f);
    assert_eq!(d.selected_thread(), Some(6));
    assert!(!d.select_thread(6), "already shown");
    assert!(!d.select_thread(42), "no such thread");
    f.hold.insert("stackTrace");
    assert!(d.select_thread(1));
    f.run(&mut d);
    assert!(d.frames().is_empty() && d.variable_rows().is_empty(), "the stopped thread's stack is gone at once");
    let first = f.held.pop().unwrap();
    assert_eq!(first["arguments"]["threadId"], 1);
    // Back to the first thread before the answer: the late answer for thread 1 is dropped.
    assert!(d.select_thread(6));
    f.hold.clear();
    f.run(&mut d);
    f.answer(&mut d, &first);
    assert_eq!(d.selected_thread(), Some(6));
    assert_eq!(d.frames().len(), 5, "thread 6's whole stack, not thread 1's late page");
    assert!(d.select_thread(1));
    f.run(&mut d);
    assert_eq!(d.selected_thread(), Some(1));
    assert!(d.step(Step::Over));
    let out = d.take_outbox();
    assert_eq!(out[0]["arguments"]["threadId"], 1, "steps act on the thread shown");
    assert_eq!(d.selected_thread(), None, "running");
}

#[test]
fn the_whole_stack_loads_after_the_first_page() {
    let (mut d, mut f) = started();
    f.hold.insert("stackTrace");
    stop(&mut d, &mut f);
    let first = std::mem::take(&mut f.held);
    f.hold.clear();
    for r in &first { f.answer(&mut d, r) }
    assert_eq!(d.frames().len(), 3, "the first page");
    f.run(&mut d);
    assert_eq!(d.frames().len(), 5);
    assert_eq!(d.more_frames(), 0);
    d.load_more_frames();
    assert!(d.take_outbox().is_empty());
}

#[test]
fn evaluations_answer_as_trees_to_open_and_watches_open_too() {
    let (mut d, mut f) = started();
    stop(&mut d, &mut f);
    let said = d.console().len();
    d.inspect(Slot::Line, "user");
    assert_eq!(d.inspected(Slot::Line).unwrap().answer, Answer::Asking);
    f.run(&mut d);
    assert_eq!(d.inspected(Slot::Line).unwrap().answer, Answer::Value { value: "<user>".into(), kind: Some("Object".into()), reference: 777 });
    assert_eq!(d.console().len(), said, "the console is not used");
    let rows = d.inspect_rows(Slot::Line);
    assert_eq!((rows.len(), rows[0].name.as_str(), rows[0].fold), (1, "user", Fold::Closed));
    d.toggle(&rows[0].key.clone());
    f.run(&mut d);
    let rows = d.inspect_rows(Slot::Line);
    assert_eq!(rows.iter().map(|r| (r.depth, r.name.as_str())).collect::<Vec<_>>(), [(0, "user"), (1, "@_action_name")]);
    // The window keeps its own; a failure says why; a later evaluation replaces an earlier one.
    d.inspect(Slot::Window, "def twice(x) = x * 2\ntwice(21)");
    d.inspect(Slot::Window, "no_such_name");
    f.run(&mut d);
    assert_eq!(d.inspected(Slot::Window).unwrap().answer, Answer::Failed("boom".into()));
    assert_eq!(d.inspect_rows(Slot::Line).len(), 2, "the line's stays open");
    d.add_watch("user.profile");
    f.run(&mut d);
    let rows = d.watch_rows();
    assert_eq!((rows[0].value.as_str(), rows[0].kind.as_deref(), rows[0].fold), ("<user.profile>", Some("Object"), Fold::Closed));
    d.toggle(&rows[0].key.clone());
    f.run(&mut d);
    assert_eq!(d.watch_rows().len(), 2);
    // Another frame: the evaluations are gone, the watch is read again.
    assert!(d.select_frame(1));
    assert!(d.inspected(Slot::Line).is_none());
    f.run(&mut d);
    assert_eq!(d.watch_rows().len(), 2, "the watch stays open");
}

#[test]
fn breakpoints_set_before_the_handshake_wait_and_later_changes_go_at_once() {
    let mut d = Debugger::new(&GEM, &paths(), json!({}));
    d.set_breakpoints(Path::new("/a.rb"), vec![Spec { line: 3, condition: Some("x > 1".into()), ..Spec::default() }]);
    let out = d.take_outbox();
    assert_eq!(out.len(), 1, "only initialize before the adapter is ready");
    let mut f = Fake::new();
    for r in out { f.answer(&mut d, &r) }
    f.run(&mut d);
    d.set_breakpoints(Path::new("/a.rb"), vec![Spec { line: 4, log_message: Some("x={x}".into()), ..Spec::default() }]);
    let out = d.take_outbox();
    assert_eq!(out[0]["arguments"]["breakpoints"], json!([{"line": 4, "logMessage": "x={x}"}]));
    // The same list again sends nothing.
    d.set_breakpoints(Path::new("/a.rb"), vec![Spec { line: 4, log_message: Some("x={x}".into()), ..Spec::default() }]);
    assert!(d.take_outbox().is_empty());
}

#[test]
fn an_answer_to_an_older_breakpoint_list_is_not_applied_to_the_newer_one() {
    let (mut d, mut f) = started();
    f.hold.insert("setBreakpoints");
    d.set_breakpoints(Path::new("/app/c.rb"), vec![Spec { line: 8, ..Spec::default() }]);
    f.run(&mut d);
    let old = f.held.pop().unwrap();
    d.set_breakpoints(Path::new("/app/c.rb"), vec![Spec { line: 9, ..Spec::default() }]);
    f.run(&mut d);
    f.answer(&mut d, &old);
    let b = &d.breakpoints(Path::new("/app/c.rb"))[0];
    assert_eq!((b.spec.line, b.verified), (9, None));
}

#[test]
fn termination_and_a_closed_connection_end_the_session() {
    let (mut d, mut f) = started();
    stop(&mut d, &mut f);
    f.event(&mut d, "exited", json!({"exitCode": 3}));
    f.event(&mut d, "terminated", Value::Null);
    assert_eq!(*d.status(), Status::Ended);
    assert_eq!(d.exit_code(), Some(3));
    assert!(d.frames().is_empty() && d.stop().is_none());
    d.disconnect(true);
    assert!(d.take_outbox().is_empty());
    let (mut d, _) = started();
    d.disconnect(true);
    assert_eq!(d.take_outbox()[0]["arguments"]["terminateDebuggee"], true);
    d.closed();
    assert_eq!(*d.status(), Status::Ended);
}

#[test]
fn a_breakpoint_the_adapter_cannot_honour_is_not_sent_and_says_why() {
    let mut d = Debugger::new(&GEM, &paths(), json!({}));
    let mut f = Fake::new();
    f.hits = false;
    let path = Path::new("/a.rb");
    d.set_breakpoints(path, vec![Spec { line: 2, ..Spec::default() }, Spec { line: 5, hit_condition: Some("3".into()), ..Spec::default() }]);
    f.run(&mut d);
    assert!(!d.capabilities().hits && d.capabilities().conditions);
    let sent = f.seen.iter().filter(|c| *c == "setBreakpoints").count();
    assert_eq!(sent, 1);
    let b = d.breakpoints(path);
    assert_eq!((b[0].verified, b[1].verified), (Some(false), Some(false)), "the fake verifies nothing; the second was never sent");
    assert!(b[1].message.as_deref().unwrap().starts_with("This debug gem has no hit counts"));
    assert_eq!(b[0].id, Some(1), "the plain one was answered");
    assert!(d.console().any(|l| l.kind == ConsoleKind::Error && l.text.starts_with("This debug gem has no hit counts")));
}

#[test]
fn attaching_sends_attach_that_goes_on_running() {
    let mut d = Debugger::attach(&GEM, &paths());
    let mut f = Fake::new();
    f.run(&mut d);
    assert_eq!(f.seen[..2], ["initialize".to_owned(), "attach".to_owned()]);
    assert!(d.attached());
    assert_eq!(*d.status(), Status::Running);
}

#[test]
fn a_refused_handshake_is_said_in_the_console() {
    let mut d = Debugger::new(&GEM, &paths(), json!({}));
    let mut f = Fake::new();
    let out = d.take_outbox();
    f.reply(&mut d, &out[0], false, Value::Null);
    assert_eq!(d.console().next_back().unwrap().text, "initialize failed (debug gem): boom");
    assert!(d.take_outbox().is_empty());
}

#[test]
fn quiet_values_are_read_once_per_stop_and_frame_without_echo() {
    let (mut d, mut f) = started();
    assert!(!d.ask_quietly("@user"), "nothing is stopped");
    stop(&mut d, &mut f);
    let said = d.console().len();
    f.hold.insert("evaluate");
    assert!(d.ask_quietly("@user"));
    assert!(!d.ask_quietly("@user"), "asked already");
    f.run(&mut d);
    assert_eq!(d.peek("@user"), Peek::Asking);
    assert_eq!(d.peek("@other"), Peek::Unasked);
    let held = std::mem::take(&mut f.held);
    assert_eq!(held[0]["arguments"]["context"], "hover");
    f.hold.clear();
    for r in &held { f.answer(&mut d, r) }
    assert_eq!(d.peek("@user"), Peek::Value("<@user>"));
    assert_eq!(d.console().len(), said, "nothing goes to the console");
    d.ask_quietly("no_such_name");
    f.run(&mut d);
    assert_eq!(d.peek("no_such_name"), Peek::Failed("boom"));

    // Another frame has other values; an answer asked before the change is dropped.
    f.hold.insert("evaluate");
    d.ask_quietly("@late");
    f.run(&mut d);
    assert!(d.select_frame(1));
    f.hold.clear();
    let held = std::mem::take(&mut f.held);
    for r in &held { f.answer(&mut d, r) }
    f.run(&mut d);
    assert_eq!(d.peek("@user"), Peek::Unasked);
    assert_eq!(d.peek("@late"), Peek::Unasked);

    // A console evaluation can change values: they are read again.
    d.ask_quietly("@user");
    f.run(&mut d);
    d.evaluate("@user = nil");
    f.run(&mut d);
    assert_eq!(d.peek("@user"), Peek::Unasked);

    for i in 0..QUIET_LIMIT { d.ask_quietly(&format!("@v{i}")); }
    assert!(!d.ask_quietly("@one_more"), "bounded");
    assert!(d.resume());
    f.run(&mut d);
    assert_eq!(d.peek("@v0"), Peek::Unasked);
}

#[test]
fn muted_breakpoints_are_not_sent_until_unmuted_and_run_to_cursor_still_stops() {
    let (mut d, mut f) = started();
    d.set_exception_filters(vec!["any".into()]);
    f.run(&mut d);
    d.set_breakpoints(Path::new("/app/d.rb"), vec![Spec { line: 3, ..Spec::default() }, Spec { line: 9, ..Spec::default() }]);
    f.run(&mut d);
    let sent = |out: &[Value]| -> Vec<(String, Value)> { out.iter().map(|r| (r["command"].as_str().unwrap().to_owned(), r["arguments"].clone())).collect() };
    // Mute: every file's list goes empty and exceptions stop no more; the breakpoints are kept.
    d.set_muted(true);
    assert!(d.muted());
    let out = sent(&d.take_outbox());
    assert!(out.iter().filter(|(c, _)| c == "setBreakpoints").all(|(_, a)| a["breakpoints"] == json!([])) && out.iter().filter(|(c, _)| c == "setBreakpoints").count() == 2, "{out:?}");
    assert!(out.iter().any(|(c, a)| c == "setExceptionBreakpoints" && a["filters"] == json!([])), "{out:?}");
    assert_eq!(d.breakpoints(Path::new("/app/d.rb")).len(), 2);
    // A breakpoint added while muted waits too.
    d.set_breakpoints(Path::new("/app/d.rb"), vec![Spec { line: 3, ..Spec::default() }, Spec { line: 9, ..Spec::default() }, Spec { line: 12, ..Spec::default() }]);
    assert_eq!(sent(&d.take_outbox())[0].1["breakpoints"], json!([]));
    // Run to Cursor's line is still sent while muted, alone.
    d.set_pass(Some((PathBuf::from("/app/d.rb"), 9)));
    assert_eq!(sent(&d.take_outbox())[0].1["breakpoints"], json!([{"line": 9}]));
    d.set_pass(None);
    assert_eq!(sent(&d.take_outbox())[0].1["breakpoints"], json!([]));
    // Unmute: all of them again, and the exception filter.
    d.set_muted(false);
    let out = sent(&d.take_outbox());
    assert!(out.iter().any(|(c, a)| c == "setBreakpoints" && a["breakpoints"] == json!([{"line": 3}, {"line": 9}, {"line": 12}])), "{out:?}");
    assert!(out.iter().any(|(c, a)| c == "setExceptionBreakpoints" && a["filters"] == json!(["any"])), "{out:?}");
    // Muted before the handshake: the first lists go out empty.
    let mut d = Debugger::new(&GEM, &paths(), json!({}));
    d.set_muted(true);
    d.set_breakpoints(Path::new("/a.rb"), vec![Spec { line: 3, ..Spec::default() }]);
    let mut f = Fake::new();
    f.run(&mut d);
    assert!(f.seen.contains(&"setBreakpoints".to_owned()));
}

#[test]
fn a_session_speaks_to_its_adapter_with_its_arguments_and_names_it() {
    static X: Adapter = Adapter { id: "x", begin: "launch", launch: |_| json!({"mode": "exec"}), lingers: false, attach: || json!({"pid": 7}), name: "x debugger", update: "update x", threads: "x reads one thread", terminal: false, no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None };
    for (mut d, command, arguments) in [(Debugger::new(&X, &paths(), json!({})), "launch", json!({"mode": "exec"})), (Debugger::attach(&X, &paths()), "attach", json!({"pid": 7}))] {
        let mut f = Fake::new();
        f.hits = false;
        let path = Path::new("/a.x");
        d.set_breakpoints(path, vec![Spec { line: 5, hit_condition: Some("3".into()), ..Spec::default() }]);
        let first = d.take_outbox();
        assert_eq!((first.len(), &first[0]["arguments"]["adapterID"]), (1, &json!("x")));
        f.answer(&mut d, &first[0]);
        let next = d.take_outbox();
        assert!(next.iter().any(|r| r["command"] == command && r["arguments"] == arguments), "{next:?}");
        assert_eq!(d.breakpoints(path)[0].message.as_deref(), Some("This x debugger has no hit counts: update x or remove the hit count"));
    }
}

/// Delve 1.28: it starts the program itself and serves until it is told to go. The messages below are its own.
static DLV: Adapter = Adapter {
    id: "go", begin: "attach", launch: |p| json!({"mode": "remote", "substitutePath": [{"from": p.opened, "to": p.real}]}), lingers: true,
    attach: || json!({}), name: "Delve", update: "update it", threads: "it runs", terminal: false, no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
};

/// Answer the newest request of `command`, which is taken from the outbox.
fn answered(d: &mut Debugger, command: &str, success: bool, body: Value) -> Value {
    let out = d.take_outbox();
    let r = out.into_iter().rfind(|r| r["command"] == command).unwrap_or_else(|| panic!("no {command}"));
    d.handle(&json!({"seq": 1, "type": "response", "request_seq": r["seq"], "command": command, "success": success, "message": if success { "" } else { "Unable to evaluate expression" }, "body": body}));
    r
}

fn said(d: &Debugger) -> Vec<&str> {
    d.console().map(|l| l.text.as_str()).collect()
}

/// A session with Delve, stopped with `frames`.
fn delve(frames: Value) -> Debugger {
    let mut d = Debugger::new(&DLV, &paths(), json!({}));
    let mut f = Fake::new();
    f.run(&mut d);
    f.event(&mut d, "stopped", json!({"reason": "exception", "description": "panic", "threadId": 1, "text": "\"boom\""}));
    d.add_watch("nope");
    let total = frames.as_array().unwrap().len();
    answered(&mut d, "stackTrace", true, json!({"stackFrames": frames, "totalFrames": total}));
    d
}

fn runtime(id: i64) -> Value {
    json!({"id": id, "name": "runtime.gopanic", "source": {"path": "/go/src/runtime/panic.go"}, "line": 878, "presentationHint": "subtle"})
}

#[test]
fn a_session_begins_as_its_adapter_says() {
    let mut d = Debugger::new(&DLV, &paths(), json!({}));
    let mut f = Fake::new();
    let first = d.take_outbox();
    f.answer(&mut d, &first[0]);
    let begin = d.take_outbox().into_iter().next().unwrap();
    assert_eq!((&begin["command"], &begin["arguments"]), (&json!("attach"), &json!({"mode": "remote", "substitutePath": [{"from": "/link", "to": "/real"}]})));
    assert!(!d.attached(), "Lenz started the program");
    d.handle(&json!({"seq": 2, "type": "response", "request_seq": begin["seq"], "command": "attach", "success": false, "message": "Failed to attach",
        "body": {"error": {"id": 3001, "format": "Failed to attach: no debug session"}}}));
    assert_eq!(said(&d), ["attach failed (Delve): no debug session"]);
}

#[test]
fn a_stop_shows_the_programs_own_frame() {
    let own = json!({"id": 1004, "name": "main.main", "source": {"path": "/real/main.go"}, "line": 43});
    let d = delve(json!([runtime(1000), runtime(1001), runtime(1002), runtime(1003), own, runtime(1005)]));
    assert_eq!((d.selected_index(), d.selected_frame().map(|f| (f.id, f.subtle))), (4, Some((1004, false))));
    assert!(d.frames()[0].subtle);
    let mut d = d;
    let asked: Vec<(String, i64)> = d.take_outbox().into_iter().map(|r| (r["command"].as_str().unwrap().to_owned(), r["arguments"]["frameId"].as_i64().unwrap())).collect();
    assert_eq!(asked, [("scopes".to_owned(), 1004), ("evaluate".to_owned(), 1004)]);
    let d = delve(json!([runtime(1000), runtime(1001)]));
    assert_eq!(d.selected_index(), 0, "nothing but the runtime's");
}

#[test]
fn an_errors_own_words_are_shown() {
    let error = json!({"error": {"id": 2009, "format": "Unable to evaluate expression: could not find symbol value for nope", "showUser": false}});
    let words = "could not find symbol value for nope";
    let mut d = delve(json!([{"id": 1000, "name": "main.main", "line": 4}]));
    answered(&mut d, "evaluate", false, error.clone());
    assert_eq!(d.watches()[0].value, Some(Err(words.to_owned())));
    d.evaluate("nope");
    answered(&mut d, "evaluate", false, error);
    assert_eq!(said(&d).last(), Some(&words));
    // DAP's places, and an adapter that gives only `message`.
    d.evaluate("a.b");
    answered(&mut d, "evaluate", false, json!({"error": {"format": "{name} has no {_member}, {other}", "variables": {"name": "a", "_member": "{name}"}}}));
    assert_eq!(said(&d).last(), Some(&"a has no {name}, {other}"));
    d.evaluate("b");
    answered(&mut d, "evaluate", false, Value::Null);
    assert_eq!(said(&d).last(), Some(&"Unable to evaluate expression"));
    // A breakpoint's condition.
    let path = Path::new("/real/main.go");
    d.set_breakpoints(path, vec![Spec { line: 23, condition: Some("nope &&".into()), ..Spec::default() }]);
    answered(&mut d, "setBreakpoints", true, json!({"breakpoints": [{"verified": false, "message": "1:8: expected operand, found 'EOF'"}]}));
    assert_eq!(d.breakpoints(path)[0].message.as_deref(), Some("1:8: expected operand, found 'EOF'"));
}

#[test]
fn a_debugger_that_lingers_is_told_to_go() {
    let told = |d: &mut Debugger| d.take_outbox().iter().filter(|r| r["command"] == "disconnect").count();
    let mut d = delve(json!([{"id": 1000, "name": "main.main", "line": 4}]));
    let mut f = Fake::new();
    f.event(&mut d, "exited", json!({"exitCode": 3}));
    f.event(&mut d, "terminated", json!({}));
    assert_eq!((told(&mut d), d.status(), d.exit_code()), (1, &Status::Ended, Some(3)));
    f.event(&mut d, "terminated", json!({}));
    d.closed();
    assert_eq!((told(&mut d), d.exit_code()), (0, Some(3)));
    // Stop has told it already.
    let mut d = delve(json!([{"id": 1000, "name": "main.main", "line": 4}]));
    d.disconnect(true);
    f.event(&mut d, "terminated", json!({}));
    assert_eq!(told(&mut d), 1);
    let (mut d, mut f) = started();
    f.event(&mut d, "terminated", json!({}));
    assert_eq!(told(&mut d), 0);
}

#[test]
fn a_variable_keeps_the_name_its_debugger_gives() {
    let mut d = delve(json!([{"id": 1000, "name": "main.main", "line": 4}]));
    answered(&mut d, "scopes", true, json!({"scopes": [{"name": "Locals", "variablesReference": 1000}]}));
    answered(&mut d, "variables", true, json!({"variables": [
        {"name": "v", "value": "*main.visitor {name: \"Ada\"}", "type": "*main.visitor", "evaluateName": "v", "variablesReference": 1001},
        {"name": "~r0", "value": "\"\"", "type": "string", "evaluateName": "", "variablesReference": 0}]}));
    let rows = d.variable_rows();
    assert_eq!(rows.iter().map(|r| r.expression.as_deref()).collect::<Vec<_>>(), [None, Some("v"), None]);
    d.toggle(&rows[1].key);
    answered(&mut d, "variables", true, json!({"variables": [{"name": "name", "value": "\"Ada\"", "type": "string", "evaluateName": "(*(*\"main.visitor\")(0xc0)).name", "variablesReference": 0}]}));
    assert_eq!(d.variable_rows()[2].expression.as_deref(), Some("(*(*\"main.visitor\")(0xc0)).name"));
}

#[test]
fn a_pointer_opens_straight_to_what_it_points_to() {
    let mut d = delve(json!([{"id": 1000, "name": "main.main", "line": 4}]));
    answered(&mut d, "scopes", true, json!({"scopes": [{"name": "Locals", "variablesReference": 1000}]}));
    answered(&mut d, "variables", true, json!({"variables": [{"name": "v", "value": "*main.visitor {}", "evaluateName": "v", "variablesReference": 1001}]}));
    let key = d.variable_rows()[1].key.clone();
    d.toggle(&key);
    // Delve puts what a pointer points to in one child without a name.
    answered(&mut d, "variables", true, json!({"variables": [{"name": "", "value": "main.visitor {}", "evaluateName": "(*v)", "variablesReference": 1002}]}));
    let asked = answered(&mut d, "variables", true, json!({"variables": [{"name": "name", "value": "\"Ada\"", "evaluateName": "(*v).name", "variablesReference": 0}]}));
    assert_eq!(asked["arguments"]["variablesReference"], 1002);
    let rows = d.variable_rows();
    assert_eq!(rows.iter().map(|r| (r.depth, r.name.as_str())).collect::<Vec<_>>(), [(0, "Locals"), (1, "v"), (2, "name")]);
    assert_eq!(rows[2].key, ["Locals", "v", "name"]);
}

/// debugpy 1.8.23, started by Lenz: it asks for the program's terminal. The messages below are its own.
static PY: Adapter = Adapter {
    id: "debugpy", begin: "launch", launch: |p| json!({"console": "integratedTerminal", "pathMappings": [{"localRoot": p.opened, "remoteRoot": p.real}]}), lingers: true,
    attach: || json!({}), name: "debugpy", update: "update it", threads: "it runs", terminal: true, no_errors: Some(&["SystemExit", "XFailed"]), one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
};

fn debugpy() -> (Debugger, Fake) {
    let mut d = Debugger::new(&PY, &paths(), json!({"program": "/link/app.py"}));
    let mut f = Fake::new();
    f.run(&mut d);
    (d, f)
}

#[test]
fn a_program_is_laid_over_its_adapters_arguments() {
    let mut d = Debugger::new(&PY, &paths(), json!({"program": "/link/app.py", "console": "internalConsole"}));
    let first = d.take_outbox();
    assert_eq!(first[0]["arguments"]["supportsRunInTerminalRequest"], true);
    Fake::new().answer(&mut d, &first[0]);
    let launch = d.take_outbox().into_iter().find(|r| r["command"] == "launch").unwrap();
    assert_eq!(launch["arguments"], json!({"program": "/link/app.py", "console": "internalConsole", "pathMappings": [{"localRoot": "/link", "remoteRoot": "/real"}]}));
    assert_ne!(Debugger::new(&GEM, &paths(), json!({})).take_outbox()[0]["arguments"]["supportsRunInTerminalRequest"], true);
}

#[test]
fn an_adapters_request_for_a_terminal_is_answered() {
    let ask = |d: &mut Debugger, seq: i64, command: &str| d.handle(&json!({"seq": seq, "type": "request", "command": command, "arguments":
        {"args": ["/v/bin/python", "/v/debugpy/launcher", "42299", "--", "/link/app.py"], "cwd": "/link", "kind": "integrated", "title": "Python Debug Console"}}));
    let answer = |d: &mut Debugger| { let out = d.take_outbox(); assert_eq!(out.len(), 1, "{out:?}"); let a = out.into_iter().next().unwrap(); (a["type"].clone(), a["request_seq"].clone(), a["command"].clone(), a["success"].clone(), a["message"].clone()) };
    let (mut d, _) = debugpy();
    assert!(d.take_run().is_none());
    ask(&mut d, 7, "runInTerminal");
    let run = d.take_run().unwrap();
    assert_eq!((run.args, run.cwd), (["/v/bin/python", "/v/debugpy/launcher", "42299", "--", "/link/app.py"].map(Into::into).to_vec(), Some("/link".into())));
    assert!(d.take_run().is_none() && d.take_outbox().is_empty(), "answered once it runs");
    assert_eq!(run.env, []);
    d.ran(Ok(Some(42)));
    // js-debug watches the process it is told of; without one, the first that comes to it, which may end before the program.
    assert_eq!(d.outbox[0]["body"], json!({"processId": 42}));
    assert_eq!(answer(&mut d), (json!("response"), json!(7), json!("runInTerminal"), json!(true), Value::Null));
    d.ran(Ok(None));
    assert!(d.take_outbox().is_empty(), "once");
    ask(&mut d, 8, "runInTerminal");
    d.ran(Err("no terminal"));
    assert_eq!(answer(&mut d), (json!("response"), json!(8), json!("runInTerminal"), json!(false), json!("no terminal")));
    assert!(d.take_run().is_none());
    ask(&mut d, 9, "startDebugging");
    assert_eq!(answer(&mut d), (json!("response"), json!(9), json!("startDebugging"), json!(false), json!("not supported")));
    let (mut d, _) = started();
    ask(&mut d, 3, "runInTerminal");
    assert!(d.take_run().is_none());
    assert_eq!(answer(&mut d), (json!("response"), json!(3), json!("runInTerminal"), json!(false), json!("not supported")));
}

#[test]
fn an_adapter_sets_and_removes_variables() {
    let (mut d, _) = debugpy();
    d.handle(&json!({"seq": 7, "type": "request", "command": "runInTerminal", "arguments": {"args": ["node", "a.js"], "cwd": "/w", "env": {"A": "1", "B": null, "C": 3, "D": ["x"], "E": ""}}}));
    assert_eq!(d.take_run().unwrap().env, [("A".into(), Some("1".into())), ("B".into(), None), ("E".into(), Some("".into()))]);
}

#[test]
fn an_adapter_that_refuses_the_program_is_over() {
    let refused = |adapter: &'static Adapter| {
        let mut d = Debugger::new(adapter, &paths(), json!({}));
        let first = d.take_outbox();
        Fake::new().answer(&mut d, &first[0]);
        let begin = d.take_outbox().into_iter().find(|r| r["command"] == "launch").unwrap();
        d.handle(&json!({"seq": 9, "type": "response", "request_seq": begin["seq"], "command": "launch", "success": false, "message": "Timed out waiting for launcher to connect"}));
        (d.status().clone(), d.console().next_back().unwrap().text.clone())
    };
    assert_eq!(refused(&PY), (Status::Ended, "launch failed (debugpy): Timed out waiting for launcher to connect".into()));
    // One in the program's tab ends with the program.
    assert_eq!(refused(&GEM).0, Status::Starting);
}

#[test]
fn a_step_shows_the_line_it_reached() {
    let stopped = |reason: &str| {
        let (mut d, mut f) = debugpy();
        f.event(&mut d, "stopped", json!({"reason": reason, "threadId": 1, "allThreadsStopped": true}));
        answered(&mut d, "stackTrace", true, json!({"stackFrames": [{"id": 3, "name": "loads", "source": {"path": "/lib/json/__init__.py"}, "line": 346, "presentationHint": "subtle"}, {"id": 4, "name": "go", "source": {"path": "/link/app.py"}, "line": 5}], "totalFrames": 2}));
        d.selected_frame().unwrap().name.clone()
    };
    assert_eq!(["step", "breakpoint", "exception", "pause"].map(stopped), ["loads", "loads", "go", "go"]);
}

/// How debugpy tells of a stop at an exception.
fn raised(text: &str, description: &str) -> Value {
    json!({"reason": "exception", "threadId": 1, "text": format!("{text}       (note: full exception trace is shown but execution is paused at: main)"), "description": description, "preserveFocusHint": false, "allThreadsStopped": true})
}

#[test]
fn a_stop_at_an_exception_says_its_type_and_its_message() {
    let said = |text: &str, description: &str| { let (mut d, mut f) = debugpy(); f.event(&mut d, "stopped", raised(text, description)); d.stop().unwrap().description.clone().unwrap() };
    assert_eq!(said("ValueError", "bad name"), "ValueError: bad name");
    assert_eq!(said("shop.errors.Missing", "\u{1b}[31massert \u{1b}[39;49;00m1 == 2\u{1b}[0m"), "shop.errors.Missing: assert 1 == 2");
    assert_eq!(said("NotImplementedError", "exception: no description"), "NotImplementedError");
    assert_eq!(said("KeyboardInterrupt", ""), "KeyboardInterrupt");
    let mut d = delve(json!([runtime(1000)]));
    assert_eq!(d.stop().unwrap().description.as_deref(), Some("\"boom\""));
    Fake::new().event(&mut d, "stopped", json!({"reason": "step", "threadId": 1}));
    assert_eq!(d.stop().unwrap().description, None);
}

#[test]
fn an_exception_that_is_no_error_does_not_stop() {
    for (text, stops) in [("SystemExit", false), ("_pytest.outcomes.XFailed", false), ("ValueError", true), ("shop.MySystemExit", true)] {
        let (mut d, mut f) = debugpy();
        let generation = d.revision();
        f.event(&mut d, "stopped", raised(text, "3"));
        let sent: Vec<String> = d.take_outbox().iter().map(|r| r["command"].as_str().unwrap().to_owned()).collect();
        if stops { assert_eq!((d.status(), sent), (&Status::Stopped, vec!["threads".to_owned(), "stackTrace".to_owned()]), "{text}") }
        else { assert_eq!((d.status(), sent, d.revision()), (&Status::Running, vec!["continue".to_owned()], generation), "{text}") }
    }
}

#[test]
fn a_traceback_is_shown_by_its_last_line() {
    let (mut d, _) = debugpy();
    let mut said = |traceback: &str| {
        d.evaluate("x");
        let r = d.take_outbox().pop().unwrap();
        d.handle(&json!({"seq": 9, "type": "response", "request_seq": r["seq"], "command": "evaluate", "success": false, "message": traceback}));
        d.console().last().unwrap().text.clone()
    };
    assert_eq!(said("Traceback (most recent call last):\n  File \"/lib/pydevd_vars.py\", line 636, in evaluate_expression\n    _evaluate(x)\n    ~~~~~~~~~^^^\n  File \"<string>\", line 1, in <module>\nNameError: name 'x' is not defined\n"), "NameError: name 'x' is not defined");
    // The words of the last of a chain, with every line of them.
    assert_eq!(said("Traceback (most recent call last):\n  File \"a.py\", line 1\nKeyError: 'a'\n\nDuring handling of the above exception, another exception occurred:\n\nTraceback (most recent call last):\n  File \"a.py\", line 2\nValueError: first\nsecond\n"), "ValueError: first\nsecond");
    assert_eq!(said("no frame"), "no frame");
}

#[test]
fn ports_other_programs_can_use_end_the_session() {
    let (mut d, mut f) = debugpy();
    f.event(&mut d, "debugpySockets", json!({"sockets": [{"host": "127.0.0.1", "port": 46191, "internal": true}]}));
    assert_eq!((d.status(), d.failure()), (&Status::Running, None));
    f.event(&mut d, "debugpySockets", json!({"sockets": [{"host": "127.0.0.1", "port": 42299, "internal": false}, {"host": "127.0.0.1", "port": 46191, "internal": true}]}));
    assert_eq!((d.status(), d.failure()), (&Status::Ended, Some(OPEN_PORT)));
}

static JAVA: Adapter = Adapter {
    id: "java", begin: "attach", launch: |_| json!({"hostName": "127.0.0.1"}), lingers: false, attach: || json!({}), name: "java-debug", update: "install version 0.53.1",
    threads: "it is running", terminal: false, no_errors: None, one_thread: true, exit_code: false, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
};

/// A Java program that runs, with the threads 1 (`main`) and 6.
fn java() -> (Debugger, Fake) {
    let mut d = Debugger::new(&JAVA, &paths(), json!({}));
    let mut f = Fake::new();
    f.run(&mut d);
    (d, f)
}

/// Thread `thread` stops alone, as java-debug says it.
fn stops(d: &mut Debugger, f: &mut Fake, reason: &str, thread: i64) {
    f.event(d, "stopped", json!({"reason": reason, "threadId": thread, "allThreadsStopped": false}));
    f.run(d);
}

/// The thread shown, and those behind it.
fn shown(d: &Debugger) -> (Option<i64>, Vec<i64>) {
    (d.selected_thread(), d.waiting().iter().map(|s| s.thread).collect())
}

/// What was asked since, by command and thread.
fn asked(d: &mut Debugger, f: &mut Fake) -> Vec<(String, i64)> {
    let out = d.take_outbox();
    let asked = out.iter().filter(|r| r["arguments"]["threadId"].is_i64()).map(|r| (r["command"].as_str().unwrap().to_owned(), r["arguments"]["threadId"].as_i64().unwrap())).collect();
    for r in &out { f.answer(d, r) }
    f.run(d);
    asked
}

#[test]
fn stops_of_several_threads_wait_their_turn() {
    let (mut d, mut f) = java();
    let ask = |command: &str, thread: i64| (command.to_owned(), thread);
    stops(&mut d, &mut f, "breakpoint", 6);
    stops(&mut d, &mut f, "breakpoint", 7);
    stops(&mut d, &mut f, "breakpoint", 8);
    assert_eq!(shown(&d), (Some(6), vec![7, 8]), "the first stays shown");
    // Resume goes to the next, and then to the program.
    assert!(d.resume());
    assert_eq!(asked(&mut d, &mut f), [ask("continue", 6), ask("stackTrace", 7)]);
    assert_eq!((shown(&d), d.status(), d.frames().len()), ((Some(7), vec![8]), &Status::Stopped, 5));
    // A step keeps its own thread: a stop of another meanwhile waits too.
    assert!(d.step(Step::Over));
    assert_eq!(asked(&mut d, &mut f), [ask("next", 7)]);
    stops(&mut d, &mut f, "breakpoint", 6);
    assert_eq!((d.status(), d.waiting().len()), (&Status::Running, 2));
    stops(&mut d, &mut f, "step", 7);
    assert_eq!(shown(&d), (Some(7), vec![8, 6]));
    // Choosing a waiting thread shows it; the one left is the next.
    f.event(&mut d, "thread", json!({"reason": "started", "threadId": 9}));
    assert!(d.select_thread(6));
    f.run(&mut d);
    assert_eq!((shown(&d), d.stop().unwrap().reason.as_str()), ((Some(6), vec![7, 8]), "breakpoint"));
    // One that runs has no stack to show.
    assert!(!d.select_thread(1));
    assert_eq!((shown(&d), said(&d).last().copied()), ((Some(6), vec![7, 8]), Some("The debugger cannot read thread #1 bin/rails's stack now: it is running")));
    // Pause during a step that does not come back shows the next, and the step's own stop waits its turn.
    d.step(Step::Over);
    assert!(d.pause());
    assert_eq!(asked(&mut d, &mut f), [ask("next", 6), ask("stackTrace", 7)]);
    stops(&mut d, &mut f, "step", 6);
    assert_eq!(shown(&d), (Some(7), vec![8, 6]));
    // A thread that ends during its step gives way, and one that ends while it waits is gone.
    d.step(Step::Out);
    f.event(&mut d, "thread", json!({"reason": "exited", "threadId": 8}));
    f.event(&mut d, "thread", json!({"reason": "exited", "threadId": 7}));
    f.run(&mut d);
    assert_eq!((shown(&d), d.status()), ((Some(6), vec![]), &Status::Stopped));
    d.resume();
    assert_eq!(d.status(), &Status::Running);
    stops(&mut d, &mut f, "breakpoint", 6);
    stops(&mut d, &mut f, "breakpoint", 7);
    f.event(&mut d, "terminated", json!({}));
    assert_eq!((d.status(), shown(&d)), (&Status::Ended, (None, vec![])), "nothing waits once it is over");
}

/// A process that is killed while it is stopped: a test runner ends one that hangs, a watcher starts it again.
#[test]
fn a_stopped_thread_that_ends_gives_way() {
    let (mut d, mut f) = java();
    for thread in [6, 7] { stops(&mut d, &mut f, "breakpoint", thread) }
    f.event(&mut d, "thread", json!({"reason": "exited", "threadId": 6}));
    f.run(&mut d);
    assert_eq!((shown(&d), d.status(), d.frames().len()), ((Some(7), vec![]), &Status::Stopped, 5));
    f.event(&mut d, "thread", json!({"reason": "exited", "threadId": 7}));
    assert_eq!((shown(&d), d.status(), d.frames().len()), ((None, vec![]), &Status::Running, 0));
    // One that runs ends without a word, and the next stop shows as always.
    stops(&mut d, &mut f, "breakpoint", 8);
    f.event(&mut d, "thread", json!({"reason": "exited", "threadId": 9}));
    assert_eq!((shown(&d), d.status()), ((Some(8), vec![]), &Status::Stopped));
}

/// Pause holds the whole program, and only Resume lets all of it go, also after a step of one thread.
#[test]
fn pausing_java_holds_every_thread() {
    let (mut d, mut f) = java();
    let ask = |command: &str, thread: i64| (command.to_owned(), thread);
    d.pause();
    assert_eq!(asked(&mut d, &mut f), [ask("pause", 0)]);
    f.event(&mut d, "stopped", json!({"reason": "pause", "threadId": 0, "allThreadsStopped": true}));
    assert_eq!(asked(&mut d, &mut f), []);
    assert_eq!((d.selected_thread(), d.frames().len()), (Some(1), 5), "the first thread, once they are known");
    assert!(d.select_thread(6));
    f.run(&mut d);
    d.step(Step::Over);
    assert_eq!(asked(&mut d, &mut f), [ask("next", 6)]);
    stops(&mut d, &mut f, "step", 6);
    assert!(d.select_thread(1), "the others are still held");
    f.run(&mut d);
    d.resume();
    assert_eq!((asked(&mut d, &mut f), d.status()), (vec![ask("continue", 0)], &Status::Running));
    stops(&mut d, &mut f, "breakpoint", 6);
    d.resume();
    assert_eq!(asked(&mut d, &mut f), [ask("continue", 6)]);
    // Two that stop before Pause is answered go on with the others.
    d.pause();
    stops(&mut d, &mut f, "breakpoint", 6);
    stops(&mut d, &mut f, "breakpoint", 7);
    f.event(&mut d, "stopped", json!({"reason": "pause", "threadId": 0, "allThreadsStopped": true}));
    f.run(&mut d);
    d.resume();
    assert_eq!((asked(&mut d, &mut f), d.status(), d.waiting().len()), (vec![ask("continue", 0)], &Status::Running, 0));
}

#[test]
fn a_condition_java_debug_cannot_evaluate_says_so_in_the_console() {
    let (mut d, mut f) = java();
    f.event(&mut d, "usernotification", json!({"notificationType": "ERROR", "message": "Breakpoint condition 'nn == 4' error: nn cannot be resolved to a variable"}));
    assert_eq!(d.console().last().map(|l| (l.kind, l.text.as_str())), Some((ConsoleKind::Error, "Breakpoint condition 'nn == 4' error: nn cannot be resolved to a variable")));
}

#[test]
fn an_exception_stop_asks_what_it_was() {
    let (mut d, mut f) = java();
    f.hold.insert("exceptionInfo");
    stops(&mut d, &mut f, "exception", 6);
    assert_eq!(d.stop().unwrap().description, None);
    let question = f.held.pop().unwrap();
    assert_eq!(question["arguments"], json!({"threadId": 6}));
    f.reply(&mut d, &question, true, json!({"exceptionId": "java.io.IOException", "description": "\"java.io.IOException: no room\"", "breakMode": "unhandled"}));
    assert_eq!(d.stop().unwrap().description.as_deref(), Some("java.io.IOException: no room"));
    // An answer to an earlier stop is not this one's.
    d.resume();
    stops(&mut d, &mut f, "exception", 6);
    let question = f.held.pop().unwrap();
    d.resume();
    stops(&mut d, &mut f, "exception", 7);
    f.reply(&mut d, &question, true, json!({"exceptionId": "X", "description": "\"old\""}));
    assert_eq!(d.stop().unwrap().description, None);
    // js-debug has it as the exception's id, Bun in the details.
    for (says, what) in [(json!({"exceptionId": "Error: no room", "details": {"message": "no room"}}), "Error: no room"), (json!({"exceptionId": "", "details": {"message": "no room"}}), "no room")] {
        let question = f.held.pop().unwrap();
        f.reply(&mut d, &question, true, says);
        assert_eq!(d.stop().unwrap().description.as_deref(), Some(what));
        d.resume();
        stops(&mut d, &mut f, "exception", 7);
    }
    // One that says what it was is not asked.
    f.held.clear();
    let (mut d, mut f) = started();
    f.event(&mut d, "stopped", json!({"reason": "exception", "threadId": 6, "text": "boom"}));
    f.run(&mut d);
    assert!(!f.seen.iter().any(|c| c == "exceptionInfo"));
}

#[test]
fn the_tabs_code_counts_where_the_debugger_knows_none() {
    let (mut d, mut f) = java();
    f.event(&mut d, "exited", json!({"exitCode": 0}));
    assert_eq!(d.exit_code(), None, "java-debug says 0 for every program");
    let (mut d, mut f) = started();
    f.event(&mut d, "exited", json!({"exitCode": 3}));
    assert_eq!(d.exit_code(), Some(3));
}

#[test]
fn what_is_learned_late_is_told_with_the_program() {
    let mut d = Debugger::new(&JAVA, &paths(), json!({"port": 1}));
    d.set_launch(json!({"projectName": "shop"}));
    let mut f = Fake::new();
    f.hold.insert("attach");
    f.run(&mut d);
    assert_eq!(f.held[0]["arguments"], json!({"hostName": "127.0.0.1", "port": 1, "projectName": "shop"}));
}

/// A frame of a generated class has an empty path and a line of -1.
#[test]
fn a_frame_without_a_source_has_no_place() {
    let mut d = delve(json!([{"id": 1, "name": "Proxy.run", "line": -1, "source": {"path": ""}}]));
    d.take_outbox();
    assert_eq!((d.frames()[0].path.as_deref(), d.frames()[0].line), (None, 0));
}

/// java-debug calls a list, and every object with a text of its own, lazy: asked for its children, it first answers with
/// one without a name, which has the whole value and the children.
#[test]
fn a_lazy_value_is_read_at_once_and_opens_to_its_children() {
    let (mut d, mut f) = java();
    f.event(&mut d, "stopped", json!({"reason": "breakpoint", "threadId": 1, "allThreadsStopped": false}));
    let of = |out: &[Value]| out.iter().filter(|r| r["command"] == "variables").map(|r| (r["arguments"]["variablesReference"].as_i64().unwrap(), r["arguments"]["count"].as_i64())).collect::<Vec<_>>();
    let read = |d: &mut Debugger, f: &mut Fake| {
        let lazy = |name: &str, value: &str, reference: i64, n: i64| json!({"name": name, "value": value, "type": value.split('@').next(), "variablesReference": reference, "indexedVariables": n, "presentationHint": {"lazy": true}});
        let mut asked = Vec::new();
        loop {
            let out = d.take_outbox();
            if out.is_empty() { return asked }
            asked.extend(of(&out));
            for r in out {
                if r["command"] != "variables" { f.answer(d, &r); continue }
                let variables = match r["arguments"]["variablesReference"].as_i64().unwrap() {
                    60 => json!([{"name": "", "value": "Integer@57 \"5\"", "type": "", "variablesReference": 61}]),
                    70 => json!([{"name": "", "value": "ArrayList@63 size=900", "type": "", "variablesReference": 71}]),
                    71 => json!([{"name": "0", "value": "\"tea\"", "type": "String", "variablesReference": 0}]),
                    _ => json!([lazy("n", "Integer@57", 60, 0), lazy("list", "ArrayList@63", 70, 900), {"name": "i", "value": "1", "type": "int", "variablesReference": 0}]),
                };
                f.reply(d, &r, true, json!({"variables": variables}));
            }
        }
    };
    let asked = read(&mut d, &mut f);
    assert_eq!(asked.iter().map(|(r, _)| *r).collect::<Vec<_>>(), [1000, 60, 70], "their values, not their children");
    let rows = |d: &Debugger| d.variable_rows().into_iter().filter(|r| r.depth > 0).map(|r| (r.name, r.value, r.kind, r.fold)).collect::<Vec<_>>();
    let row = |name: &str, value: &str, kind: &str, fold: Fold| (name.to_owned(), value.to_owned(), Some(kind.to_owned()), fold);
    assert_eq!(rows(&d), [row("n", "Integer@57 \"5\"", "Integer", Fold::Closed), row("list", "ArrayList@63 size=900", "ArrayList", Fold::Closed), row("i", "1", "int", Fold::Leaf)]);
    assert_eq!(d.local("n"), Some(("Integer@57 \"5\"", Some("Integer"))), "also beside the code");
    let key = d.variable_rows().into_iter().find(|r| r.name == "list").unwrap().key;
    d.toggle(&key);
    assert_eq!(read(&mut d, &mut f), [(71, Some(CHILD_LIMIT as i64))], "no more than are shown");
    assert_eq!(rows(&d)[1..3], [row("list", "ArrayList@63 size=900", "ArrayList", Fold::Open), row("0", "\"tea\"", "String", Fold::Leaf)]);
}

/// LLDB, with the commands of Lenz's script. The messages below are its own.
static LLDB: Adapter = Adapter {
    id: "lldb-dap", begin: "launch", launch: |_| json!({}), lingers: false, attach: || json!({}), name: "LLDB", update: "update it", threads: "it is running",
    terminal: true, no_errors: None, one_thread: false, exit_code: false, settle: Some("`lenz_once"), exceptions: Some(Caught { set: "`set panics", remove: "`delete panics", name: "panic" }), library: Some(|path| path.starts_with("/std/")), old_threads: true,
    evaluates: Some(["Expression evaluation in Rust not supported", "LLDB knows names, not calls"]), context: "watch", names: false, quiet: &["Attached to", "(lldb) "],
    written: Some(|name, value, kind| (name != "user").then(|| (value.trim_start_matches('<').into(), format!("&{kind}")))),
};

/// What is waiting to be sent: each request by its command, an evaluation by its expression, breakpoints by their number.
fn sent(d: &mut Debugger) -> (Vec<Value>, Vec<String>) {
    let out = d.take_outbox();
    let names = out.iter().map(|r| match (r["command"].as_str().unwrap(), &r["arguments"]) {
        ("evaluate", a) => { assert_eq!((&a["context"], a.get("frameId")), (&json!("repl"), None)); a["expression"].as_str().unwrap().to_owned() }
        ("setBreakpoints", a) => format!("{} {}", a["source"]["name"].as_str().unwrap(), a["breakpoints"].as_array().unwrap().len()),
        (c, _) => c.to_owned(),
    }).collect();
    (out, names)
}

fn lines(lines: &[u32]) -> Vec<Spec> {
    lines.iter().map(|&line| Spec { line, ..Spec::default() }).collect()
}

/// A session with LLDB and breakpoints in three files, up to what is sent once it is ready for them.
fn lldb() -> (Debugger, Fake, Vec<String>) {
    let (mut d, mut f) = (Debugger::new(&LLDB, &paths(), json!({})), Fake::new());
    for (file, at) in [("/a.rs", 1), ("/b.rs", 2), ("/c.rs", 3)] { d.set_breakpoints(Path::new(file), lines(&[at])) }
    d.set_exception_filters(vec!["panic".into()]);
    let first = d.take_outbox();
    f.answer(&mut d, &first[0]);
    let (out, names) = sent(&mut d);
    for r in &out { f.answer(&mut d, r) }
    f.run(&mut d);
    (d, f, names)
}

/// The session of [`lldb`] stops for breakpoint `number`, with a panic's stack.
fn panicked(d: &mut Debugger, f: &mut Fake, number: i64) {
    f.event(d, "stopped", json!({"reason": "breakpoint", "threadId": 1, "description": format!("breakpoint {number}.1"), "text": format!("breakpoint {number}.1"), "hitBreakpointIds": [number], "allThreadsStopped": true}));
    let out = d.take_outbox();
    let assembly = |name: &str| json!({"name": name, "path": format!("/shop/target/debug/shop`{name}"), "presentationHint": "deemphasize", "sourceReference": 6});
    f.reply(d, out.iter().find(|r| r["command"] == "stackTrace").unwrap(), true, json!({"totalFrames": 4, "stackFrames": [
        {"id": 1, "name": "__rustc::rust_panic", "line": 1, "source": assembly("__rustc::rust_panic")}, {"id": 2, "name": "core::panicking::panic_fmt", "line": 0},
        {"id": 3, "name": "index", "line": 238, "source": {"name": "index.rs", "path": "/std/index.rs"}}, {"id": 4, "name": "shop::main", "line": 22, "source": {"name": "main.rs", "path": "/shop/src/main.rs"}}]}));
}

#[test]
fn threads_that_stop_in_one_moment_are_shown_in_turn() {
    let stopped = |d: &mut Debugger, f: &mut Fake, thread: i64, quiet: bool| f.event(d, "stopped", json!({"reason": "breakpoint", "threadId": thread, "hitBreakpointIds": [1], "allThreadsStopped": true, "preserveFocusHint": quiet}));
    let shown = |d: &Debugger| (d.stop().map(|s| s.thread), d.waiting().iter().map(|s| s.thread).collect::<Vec<_>>());
    let commands = |d: &mut Debugger, f: &mut Fake| { let n = f.seen.len(); f.run(d); f.seen[n..].iter().filter(|c| ["continue", "next", "pause"].contains(&c.as_str())).cloned().collect::<Vec<_>>() };
    // The one that LLDB would show may be told of first or last.
    for order in [[(6, false), (1, true)], [(1, true), (6, false)]] {
        let (mut d, mut f, _) = lldb();
        for (thread, quiet) in order { stopped(&mut d, &mut f, thread, quiet) }
        assert_eq!(shown(&d), (Some(6), vec![1]));
        commands(&mut d, &mut f);
        // A step is the shown thread's: LLDB tells of the other anew while it waits.
        assert!(d.step(Step::Over));
        assert_eq!(commands(&mut d, &mut f), ["next"]);
        assert!(d.pause());
        assert_eq!(commands(&mut d, &mut f), ["pause"], "the program runs");
        for (thread, quiet) in order { stopped(&mut d, &mut f, thread, quiet) }
        assert_eq!(shown(&d), (Some(6), vec![1]));
        commands(&mut d, &mut f);
        assert!(d.resume());
        assert_eq!((shown(&d), commands(&mut d, &mut f)), ((Some(1), vec![]), vec![]), "nothing went on");
        assert!(d.resume());
        assert_eq!((commands(&mut d, &mut f), d.status()), (vec!["continue".to_owned()], &Status::Running));
    }
    // A step let the waiting one go on: LLDB tells of it no more, or of a trap that nobody set.
    for order in [vec![6], vec![6, 1], vec![1, 6]] {
        let (mut d, mut f, _) = lldb();
        for (thread, quiet) in [(6, false), (1, true)] { stopped(&mut d, &mut f, thread, quiet) }
        commands(&mut d, &mut f);
        assert!(d.step(Step::Over));
        for thread in order {
            let how = if thread == 6 { json!({"reason": "step", "threadId": 6, "allThreadsStopped": true, "preserveFocusHint": false}) }
                else { json!({"reason": "exception", "description": "signal SIGTRAP", "text": "signal SIGTRAP", "threadId": 1, "allThreadsStopped": true, "preserveFocusHint": true}) };
            f.event(&mut d, "stopped", how);
        }
        assert_eq!((shown(&d), d.status()), ((Some(6), vec![]), &Status::Stopped));
        commands(&mut d, &mut f);
        assert!(d.resume());
        assert_eq!((commands(&mut d, &mut f), d.status()), (vec!["continue".to_owned()], &Status::Running));
    }
    // One that the user looked at does not wait.
    let (mut d, mut f, _) = lldb();
    for (thread, quiet) in [(1, false), (6, true)] { stopped(&mut d, &mut f, thread, quiet) }
    commands(&mut d, &mut f);
    assert!(d.select_thread(6));
    assert!(d.resume());
    assert_eq!(commands(&mut d, &mut f), ["continue"]);
}

#[test]
fn an_adapters_chatter_is_not_shown() {
    let (mut d, mut f, _) = lldb();
    let before = d.console_count();
    for (category, text) in [("console", "Attached to process 12.\r\n"), ("console", "(lldb) command script import x\nerror: no module x\n"), ("console", "sum 3\n"), ("console", "Tied to a wall\n"), ("stdout", "Attached to process 13\n")] {
        f.event(&mut d, "output", json!({"category": category, "output": text}));
    }
    assert_eq!(said(&d).split_off(said(&d).len() - (d.console_count() - before) as usize), ["error: no module x", "sum 3", "Tied to a wall"]);
}

#[test]
fn a_value_and_its_type_are_in_the_programs_own_words() {
    let (mut d, mut f, _) = lldb();
    stop(&mut d, &mut f);
    assert_eq!(d.local("count"), Some(("1", Some("&Integer"))));
    assert_eq!(d.local("user"), None, "the compiler made it");
    d.add_watch("sum");
    d.inspect(Slot::Window, "user");
    d.evaluate("n");
    f.run(&mut d);
    let shown = |r: &VariableRow| (r.value.clone(), r.kind.clone());
    assert_eq!(shown(&d.inspect_rows(Slot::Window)[0]), ("user>".into(), Some("&Object".into())));
    assert_eq!((d.watches()[0].value.clone(), d.watches()[0].kind.as_deref()), (Some(Ok("sum>".into())), Some("&Object")));
    assert_eq!(said(&d).pop().unwrap(), "n>");
}

#[test]
fn a_panic_is_an_exception_and_shows_the_projects_own_line() {
    let (mut d, mut f, _) = lldb();
    panicked(&mut d, &mut f, 7);
    let stop = |d: &Debugger| d.stop().map(|s| (s.reason.clone(), s.description.clone())).unwrap();
    assert_eq!(stop(&d), ("exception".into(), Some("panic".into())));
    assert_eq!(d.selected_frame().map(|f| (f.name.as_str(), f.line)), Some(("shop::main", 22)));
    let frames: Vec<_> = d.frames().iter().map(|f| (f.path.as_deref().map(|p| p.to_str().unwrap()), f.line, f.subtle)).collect();
    assert_eq!(frames, [(None, 0, true), (None, 0, true), (Some("/std/index.rs"), 238, true), (Some("/shop/src/main.rs"), 22, false)], "assembly is no file");
    // The user's own breakpoint there is one, and shows its place.
    f.run(&mut d);
    panicked(&mut d, &mut f, 3);
    assert_eq!((stop(&d).0, d.selected_frame().map(|f| f.id)), ("breakpoint".into(), Some(1)));
}

#[test]
fn breakpoints_are_settled_before_the_program_starts() {
    let (mut d, mut f, names) = lldb();
    assert_eq!(names, ["launch", "a.rs 1", "b.rs 1", "c.rs 1", "`set panics", "`lenz_once", "configurationDone"]);
    assert_eq!(*d.status(), Status::Running);
    // While it runs, once for all that is sent together.
    d.set_breakpoints(Path::new("/a.rs"), lines(&[1, 4]));
    d.set_breakpoints(Path::new("/b.rs"), lines(&[]));
    assert_eq!(sent(&mut d).1, ["a.rs 2", "b.rs 0", "`lenz_once"]);
    assert!(d.take_outbox().is_empty());
    d.set_muted(true);
    f.run(&mut d);
    d.set_pass(Some(("/c.rs".into(), 3)));
    assert_eq!(sent(&mut d).1, ["c.rs 1", "`lenz_once"]);
    // Another adapter has no such command.
    let (mut d, _) = started();
    d.set_breakpoints(Path::new("/app/c.rb"), Vec::new());
    assert_eq!(sent(&mut d).1, ["c.rb 0"]);
}

#[test]
fn an_lldb_without_python_says_so_once() {
    let (mut d, _, _) = lldb();
    for (line, asks) in [(8, true), (9, false)] {
        d.set_breakpoints(Path::new("/a.rs"), lines(&[line]));
        let (out, names) = sent(&mut d);
        assert_eq!(names.contains(&"`lenz_once".to_owned()), asks);
        if !asks { break }
        d.handle(&json!({"type": "response", "request_seq": out.last().unwrap()["seq"], "command": "evaluate", "success": true, "body": {"result": "error: 'lenz_once' is not a valid command.\n"}}));
    }
    assert_eq!(said(&d), [NO_SCRIPTS]);
}

#[test]
fn stop_on_exceptions_by_commands() {
    let (mut d, _, _) = lldb();
    d.set_exception_filters(Vec::new());
    assert_eq!(sent(&mut d).1, ["`delete panics"]);
    d.set_exception_filters(vec!["panic".into()]);
    let (out, names) = sent(&mut d);
    assert_eq!(names, ["`set panics"]);
    d.set_muted(true);
    assert_eq!(sent(&mut d).1, ["a.rs 0", "b.rs 0", "c.rs 0", "`delete panics", "`lenz_once"]);
    d.set_exception_filters(Vec::new());
    d.set_muted(false);
    assert_eq!(sent(&mut d).1, ["a.rs 1", "b.rs 1", "c.rs 1", "`lenz_once"], "nothing to set or to remove");
    // Its answer is no error's, or is shown.
    for (result, shown) in [("Breakpoint 4: where = shop`rust_panic", 0), ("error: no such option\n", 1)] {
        d.pending.insert(out[0]["seq"].as_i64().unwrap(), Pending::Command);
        d.handle(&json!({"type": "response", "request_seq": out[0]["seq"], "command": "evaluate", "success": true, "body": {"result": result}}));
        assert_eq!(said(&d).len(), shown);
    }
    // None set at the start, none removed.
    let (mut d, mut f) = (Debugger::new(&LLDB, &paths(), json!({})), Fake::new());
    let first = d.take_outbox();
    f.answer(&mut d, &first[0]);
    assert_eq!(sent(&mut d).1, ["launch", "configurationDone"]);
}

#[test]
fn the_second_answer_names_the_threads() {
    let (mut d, mut f, _) = lldb();
    f.event(&mut d, "stopped", json!({"reason": "breakpoint", "threadId": 7, "description": "breakpoint 1.1", "allThreadsStopped": true}));
    let asked: Vec<Value> = d.take_outbox().into_iter().filter(|r| r["command"] == "threads").collect();
    assert_eq!(asked.len(), 2);
    for (r, name) in asked.iter().zip(["old", "main"]) { f.reply(&mut d, r, true, json!({"threads": [{"id": 7, "name": name}]})) }
    assert_eq!(d.threads()[0].name, "main");
}

#[test]
fn a_pause_by_a_signal_is_a_pause() {
    let (mut d, mut f, _) = lldb();
    let signal = json!({"reason": "exception", "threadId": 1, "description": "signal SIGSTOP", "allThreadsStopped": true});
    let stop = |d: &Debugger| { let s = d.stop().unwrap(); (s.reason.clone(), s.description.clone()) };
    assert!(d.pause());
    f.run(&mut d);
    f.event(&mut d, "stopped", signal.clone());
    f.run(&mut d);
    assert_eq!(stop(&d), ("pause".into(), None));
    assert!(!f.seen.contains(&"exceptionInfo".to_owned()));
    // From elsewhere it is what it says.
    d.resume();
    f.run(&mut d);
    f.event(&mut d, "stopped", signal);
    assert_eq!(stop(&d), ("exception".into(), Some("signal SIGSTOP".into())));
}

#[test]
fn a_long_refusal_becomes_one_line() {
    let (mut d, mut f, _) = lldb();
    f.event(&mut d, "stopped", json!({"reason": "breakpoint", "threadId": 1, "allThreadsStopped": true}));
    f.run(&mut d);
    for (text, shown) in [("Expression evaluation in Rust not supported. Falling back to default language. Ran expression as 'Objective C++'.\nerror: <user expression 0>:1:7", "LLDB knows names, not calls"), ("no variable named x", "no variable named x")] {
        d.evaluate("items.len()");
        let r = d.take_outbox().pop().unwrap();
        d.handle(&json!({"type": "response", "request_seq": r["seq"], "command": "evaluate", "success": false, "body": {"error": {"id": 1, "format": text}}}));
        assert_eq!(said(&d).last(), Some(&shown));
        // In `repl` LLDB would run a command of that name.
        assert_eq!(r["arguments"]["context"], "watch");
    }
    // Nor do its names read a value again.
    d.nodes.insert(5, Children::Loading);
    d.pending.insert(900, Pending::Variables { generation: d.generation, reference: 5 });
    d.handle(&json!({"type": "response", "request_seq": 900, "command": "variables", "success": true, "body": {"variables": [{"name": "[0]", "value": "3", "evaluateName": "*([0])", "variablesReference": 0}]}}));
    assert!(matches!(&d.nodes[&5], Children::Loaded(v) if v[0].expression.is_none()));
}

#[test]
fn a_project_behind_a_link_shows_its_own_paths() {
    let paths = Paths { opened: "/link".into(), real: "/real".into() };
    let mut d = Debugger::new(&GEM, &paths, Value::Null);
    d.frames.clear();
    d.status = Status::Stopped;
    d.stop = Some(Stop { thread: 1, reason: "breakpoint".into(), description: None });
    let _ = d.take_outbox();
    d.request("stackTrace", json!({}), Pending::StackTrace { generation: d.generation, start: 0, thread: 1 });
    let seq = d.take_outbox().last().unwrap()["seq"].clone();
    d.handle(&json!({"type": "response", "request_seq": seq, "command": "stackTrace", "success": true, "body": {"stackFrames": [{"id": 1, "name": "a", "line": 1, "source": {"path": "/real/src/a.c"}}, {"id": 2, "name": "b", "line": 1, "source": {"path": "/reality/b.c"}}]}}));
    assert_eq!(d.frames().iter().map(|f| f.path.clone().unwrap()).collect::<Vec<_>>(), [PathBuf::from("/link/src/a.c"), "/reality/b.c".into()]);
}

/// GDB says of a `throw` or a panic only that one of its own breakpoints was hit.
#[test]
fn a_breakpoint_that_waits_for_exceptions_is_no_breakpoint_of_the_users() {
    static CPP: Adapter = Adapter { exceptions: None, settle: None, ..LLDB_LIKE };
    static RUST: Adapter = Adapter { exceptions: Some(Caught { set: "panics", remove: "no_panics", name: "panic" }), settle: None, ..LLDB_LIKE };
    const LLDB_LIKE: Adapter = Adapter {
        id: "gdb", begin: "launch", launch: |_| json!({}), attach: || json!({}), lingers: false, name: "GDB", update: "", threads: "", terminal: true, no_errors: None, one_thread: false, exit_code: true,
        settle: None, exceptions: None, library: Some(|path| path.starts_with("/usr/")), old_threads: false, evaluates: None, context: "watch", names: false, quiet: &[], written: None,
    };
    for (adapter, said) in [(&CPP, None), (&RUST, Some("Function \"rust_panic\" not defined.\nBreakpoint 9 (rust_panic) pending.\n")), (&RUST, Some("Breakpoint 9 at 0x1234: file x.rs, line 3.\n"))] {
        let (mut d, mut f) = (Debugger::new(adapter, &paths(), json!({})), Fake::new());
        d.set_exception_filters(vec![if said.is_some() { "panic" } else { "throw" }.into()]);
        let first = d.take_outbox();
        f.reply(&mut d, &first[0], true, json!({"supportsConfigurationDoneRequest": true, "exceptionBreakpointFilters": [{"filter": "throw", "label": "throw"}]}));
        f.event(&mut d, "initialized", json!({}));
        for r in d.take_outbox() {
            match r["command"].as_str().unwrap() {
                "setExceptionBreakpoints" => f.reply(&mut d, &r, true, json!({"breakpoints": if said.is_none() { json!([{"id": 9, "verified": true}]) } else { json!([]) }})),
                "evaluate" => f.reply(&mut d, &r, true, json!({"result": said.unwrap(), "variablesReference": 0})),
                _ => f.answer(&mut d, &r),
            }
        }
        f.run(&mut d);
        for (number, reason) in [(9, "exception"), (3, "breakpoint")] {
            f.event(&mut d, "stopped", json!({"reason": "breakpoint", "threadId": 1, "hitBreakpointIds": [number], "allThreadsStopped": true}));
            let out = d.take_outbox();
            f.reply(&mut d, out.iter().find(|r| r["command"] == "stackTrace").unwrap(), true, json!({"totalFrames": 2, "stackFrames": [
                {"id": 1, "name": "__cxa_throw", "line": 1, "source": {"path": "/usr/lib/throw.cc"}}, {"id": 2, "name": "main", "line": 22, "source": {"path": "/shop/main.cpp"}}]}));
            assert_eq!(d.stop().unwrap().reason, reason, "{said:?} {number}");
            if number == 9 { assert_eq!(d.selected_frame().unwrap().name, "main", "{said:?}") }
            f.run(&mut d);
            d.resume();
            f.run(&mut d);
        }
    }
}
