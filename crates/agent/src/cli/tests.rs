use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::result::lineage;
use crate::run::tests::{BAD, DRAWING, GOOD, Reader, files, task};
use crate::tools::{Submitted, Task};

const SCENARIO: &str = "LENZ_FAKE_CLI";
const BRIDGE: &str = "LENZ_FAKE_BRIDGE";
const QUESTION: &str = "Sketch cost.\nFinish with submit_sketch.";

/// Not a test of its own: the fake command-line agent. [`fake`] starts this test binary with a scenario in
/// `LENZ_FAKE_CLI`; run normally, it does nothing.
#[test]
fn fake_cli() {
    let Ok(scenario) = std::env::var(SCENARIO) else { return };
    let bridge = PathBuf::from(std::env::var(BRIDGE).unwrap_or_default());
    if scenario == "conversation" { std::process::exit(converse()); }
    if scenario.starts_with("pi-") { std::process::exit(play_pi(&scenario, &bridge)); }
    // Codex has no input: reading it ends at once (it would hang otherwise, and the run time out).
    let mut question = String::new();
    let _ = io::stdin().read_line(&mut question);
    let code = play(&scenario, &bridge, &question);
    std::process::exit(code);
}

/// The next line of its input that is a question, answering the interrupts before it as Claude Code does when idle;
/// none once its input closes.
fn next_question() -> Option<String> {
    for line in io::stdin().lines() {
        let message: Value = serde_json::from_str(&line.ok()?).unwrap();
        if message["type"] == "user" { return Some(message["message"]["content"].as_str().unwrap().to_owned()); }
        interrupted(&message);
    }
    None
}

fn interrupted(message: &Value) {
    assert_eq!(message["request"]["subtype"], "interrupt", "{message}");
    say(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": message["request_id"] } }));
}

/// Ends the run as Claude Code does when Lenz interrupts its question: the result counts no tokens.
fn end_on_interrupt() {
    thread::spawn(|| {
        let Some(Ok(line)) = io::stdin().lines().next() else { return };
        interrupted(&serde_json::from_str(&line).unwrap());
        say(json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "total_cost_usd": 0.02, "usage": { "input_tokens": 0, "output_tokens": 0 } }));
        std::process::exit(0);
    });
}

/// A conversation, started as Claude Code is (its arguments in `LENZ_FAKE_ARGS`): it writes each question it is asked
/// to the file `LENZ_FAKE_LOG` names, and does what the question's last lines say. The cost it reports adds up.
fn converse() -> i32 {
    let log = std::env::var("LENZ_FAKE_LOG").unwrap();
    let note = |line: String| writeln!(std::fs::OpenOptions::new().append(true).create(true).open(&log).unwrap(), "{line}").unwrap();
    let args = std::env::var("LENZ_FAKE_ARGS").unwrap();
    let bridge = PathBuf::from(args.split("\"args\":[\"mcp\",\"").nth(1).unwrap().split('"').next().unwrap());
    let mut client = Client::connect(&bridge);
    let listed = client.request("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len();
    note(json!({ "start": listed }).to_string());
    let mut cost = 0.0;
    while let Some(question) = next_question() {
        note(json!({ "asked": question }).to_string());
        say(init(&["mcp__lenz__read"], if question.contains("LOST") { "failed" } else { "connected" }));
        cost += 0.01;
        // Wait for Lenz to have read the init: it answers no call before.
        while client.call("search", "{}")["content"][0]["text"].as_str().unwrap().contains("not taking calls") { thread::sleep(Duration::from_millis(5)); }
        say(assistant("msg", "Looking.", 1000, 10));
        let end = |subtype: &str| say(json!({ "type": "result", "subtype": subtype, "is_error": subtype != "success", "total_cost_usd": cost,
            "usage": { "input_tokens": if subtype == "success" { 1000 } else { 0 }, "output_tokens": if subtype == "success" { 50 } else { 0 } } }));
        if question.contains("DIE") { return 9; }
        if question.contains("DEAF") { thread::sleep(Duration::from_secs(60)); }
        if question.contains("LONG") { say(assistant("long", "", 150_000, 10)); }
        if question.contains("WAIT") {
            // The first interrupt overtakes the question and is ignored, as Claude Code does.
            for _ in 0..2 { let mut line = String::new(); io::stdin().read_line(&mut line).unwrap(); interrupted(&serde_json::from_str(&line).unwrap()); }
            end("error_during_execution");
            continue;
        }
        if question.contains("READ") { client.call("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 2}"#); }
        let wrong = client.call("submit_sketch", GOOD);
        note(json!({ "wrong": wrong["content"][0]["text"] }).to_string());
        client.call("submit_answer", r#"{"answer": "Pickup is free.", "cites": []}"#);
        end("success");
    }
    note(json!({ "end": true }).to_string());
    0
}

/// The MCP client side, as the CLI's `lenz-code mcp` relay would carry it.
struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next: u64,
}

impl Client {
    fn connect(bridge: &Path) -> Client {
        let text = std::fs::read_to_string(bridge).unwrap();
        let mut lines = text.lines();
        let (address, token) = (lines.next().unwrap(), lines.next().unwrap());
        let mut writer = TcpStream::connect(address).unwrap();
        writeln!(writer, "{token}").unwrap();
        let mut client = Client { reader: BufReader::new(writer.try_clone().unwrap()), writer, next: 0 };
        client.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "fake" } }));
        writeln!(client.writer, r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
        client
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        writeln!(self.writer, "{}", json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, name: &str, arguments: &str) -> Value {
        self.request("tools/call", json!({ "name": name, "arguments": serde_json::from_str::<Value>(arguments).unwrap() }))["result"].clone()
    }
}

fn say(event: Value) {
    let mut out = io::stdout().lock();
    writeln!(out, "{event}").unwrap();
    out.flush().unwrap();
}

fn init(tools: &[&str], status: &str) -> Value {
    json!({ "type": "system", "subtype": "init", "tools": tools, "mcp_servers": [{ "name": "lenz", "status": status }],
        "permissionMode": "dontAsk", "claude_code_version": "2.1.351" })
}

fn assistant(id: &str, text: &str, input: u64, output: u64) -> Value {
    json!({ "type": "assistant", "message": { "id": id, "content": [{ "type": "text", "text": text }],
        "usage": { "input_tokens": input, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 0, "output_tokens": output } } })
}

fn play(scenario: &str, bridge: &Path, question: &str) -> i32 {
    if scenario.starts_with("codex") { assert_eq!(question, ""); } else {
        let message: Value = serde_json::from_str(question).unwrap();
        assert_eq!(message, json!({ "type": "user", "message": { "role": "user", "content": QUESTION } }));
    }
    let lenz = ["mcp__lenz__read", "mcp__lenz__submit_sketch"];
    match scenario {
        "claude-submits" => {
            let mut client = Client::connect(bridge);
            assert_eq!(client.request("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len(), 25);
            say(json!({ "type": "system", "subtype": "hook_started" }));
            say(init(&lenz, "connected"));
            say(assistant("msg_1", "Reading cost.", 1000, 40));
            // The same message's next block repeats its usage: counted once.
            say(json!({ "type": "assistant", "message": { "id": "msg_1", "content": [{ "type": "tool_use", "name": "mcp__lenz__read" }],
                "usage": { "input_tokens": 1000, "cache_read_input_tokens": 100, "output_tokens": 60 } } }));
            assert_eq!(client.call("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#)["isError"], false);
            say(json!({ "type": "user", "message": { "content": [{ "type": "tool_result" }] } }));
            say(assistant("msg_2", "", 1500, 80));
            assert_eq!(client.call("submit_sketch", BAD)["isError"], true);
            assert_eq!(client.call("submit_sketch", GOOD)["isError"], false);
            say(assistant("msg_3", "Done.", 1800, 10));
            say(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "Done.", "num_turns": 3,
                "usage": { "input_tokens": 4300, "cache_read_input_tokens": 300, "output_tokens": 150 }, "total_cost_usd": 0.0123 }));
            0
        }
        "claude-draws" => {
            let mut client = Client::connect(bridge);
            say(init(&["mcp__lenz__draw_canvas", "mcp__lenz__submit_answer"], "connected"));
            say(assistant("msg_1", "Drawing.", 1000, 40));
            let drawn = client.call("draw_canvas", DRAWING);
            assert_eq!((&drawn["isError"], &drawn["content"][0]["text"]), (&json!(false), &json!("Shown to the user.")));
            assert_eq!(client.call("submit_answer", r#"{"answer": "Look at the second stop."}"#)["isError"], false);
            say(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "Done.", "num_turns": 2 }));
            0
        }
        "claude-early-call" => {
            // A call before Claude Code's init: Lenz has not checked the run yet.
            let mut client = Client::connect(bridge);
            let refused = client.call("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 1}"#);
            say(init(&lenz, "connected"));
            say(assistant("msg_1", &format!("early: {}", refused["isError"]), 10, 1));
            say(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "" }));
            0
        }
        "claude-foreign-tool" => {
            say(init(&["Bash", "mcp__lenz__read"], "connected"));
            thread::sleep(Duration::from_secs(60));
            0
        }
        "claude-lenz-failed" => {
            say(init(&[], "failed"));
            thread::sleep(Duration::from_secs(60));
            0
        }
        "claude-limit" => {
            end_on_interrupt();
            say(init(&lenz, "connected"));
            for n in 0..100 {
                say(assistant(&format!("msg_{n}"), "thinking aloud", 3000, 100));
                thread::sleep(Duration::from_millis(20));
            }
            0
        }
        "claude-no-submit" => {
            say(init(&lenz, "connected"));
            say(assistant("msg_1", "I think it returns 0.", 500, 20));
            say(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "I think it returns 0.",
                "usage": { "input_tokens": 500, "output_tokens": 20 } }));
            0
        }
        "claude-chat" => {
            let mut client = Client::connect(bridge);
            say(init(&["mcp__lenz__read", "mcp__lenz__submit_answer"], "connected"));
            say(assistant("msg_1", "Reading cost.", 1000, 40));
            assert_eq!(client.call("submit_sketch", GOOD)["isError"], true, "a chat run takes only submit_answer");
            assert_eq!(client.call("submit_answer", r#"{"answer": "Pickup is free.", "cites": [{"file": "shop/shipping.py", "start": 9, "end": 9}]}"#)["isError"], true);
            assert_eq!(client.call("submit_answer", r#"{"answer": "Pickup is free: shop/shipping.py:3.", "cites": [{"file": "shop/shipping.py", "start": 2, "end": 3}]}"#)["isError"], false);
            say(assistant("msg_2", "Answered.", 1500, 20));
            say(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "Answered.", "usage": { "input_tokens": 2500, "output_tokens": 60 } }));
            0
        }
        "claude-error" => {
            say(init(&lenz, "connected"));
            say(json!({ "type": "result", "subtype": "success", "is_error": true, "result": "Invalid API key · Please run /login" }));
            1
        }
        "crash" => {
            eprintln!("panicked: something broke");
            2
        }
        "hang" => {
            say(json!({ "type": "system", "subtype": "api_retry", "attempt": 1 }));
            thread::sleep(Duration::from_secs(60));
            0
        }
        "codex-submits" => {
            say(json!({ "type": "thread.started", "thread_id": "t1" }));
            say(json!({ "type": "turn.started" }));
            let mut client = Client::connect(bridge);
            say(json!({ "type": "item.started", "item": { "id": "i0", "type": "mcp_tool_call", "server": "lenz", "tool": "read", "status": "in_progress" } }));
            assert_eq!(client.call("read", r#"{"file": "shop/shipping.py", "start": 1, "end": 3}"#)["isError"], false);
            assert_eq!(client.call("submit_sketch", GOOD)["isError"], false);
            say(json!({ "type": "item.completed", "item": { "id": "i2", "type": "error", "message": "Falling back from WebSockets to HTTPS transport." } }));
            say(json!({ "type": "item.completed", "item": { "id": "i1", "type": "agent_message", "text": "Submitted the Sketch." } }));
            say(json!({ "type": "turn.completed", "usage": { "input_tokens": 5000, "cached_input_tokens": 4000, "output_tokens": 300 } }));
            0
        }
        "codex-failed" => {
            say(json!({ "type": "error", "message": "Reconnecting... 1/5" }));
            say(json!({ "type": "item.completed", "item": { "id": "item_0", "type": "error", "message": "Falling back from WebSockets to HTTPS transport." } }));
            say(json!({ "type": "turn.failed", "error": { "message": "unexpected status 401 Unauthorized" } }));
            1
        }
        _ => 4,
    }
}

const PI_MODEL: &str = "home/qwen:8b";

/// What `pi.js` reports: the tools the model gets, and the model.
fn pi_report(tools: &[&str], model: &str) -> Value {
    json!({ "type": "entry_appended", "entry": { "type": "custom", "customType": "lenz", "data": { "tools": tools, "model": model } } })
}

fn pi_message(text: &str, input: u64, cost: f64) -> Value {
    json!({ "type": "message_end", "message": { "role": "assistant", "stopReason": "stop", "content": [{ "type": "thinking", "thinking": "Hidden." }, { "type": "text", "text": text }],
        "usage": { "input": input, "cacheRead": 400, "cacheWrite": 10, "output": 50, "totalTokens": input + 460, "cost": { "total": cost } } } })
}

/// Pi in RPC mode. A question that comes before the report is answered "LEAKED".
fn play_pi(scenario: &str, bridge: &Path) -> i32 {
    let (lines, input) = mpsc::channel::<Value>();
    thread::spawn(move || for line in io::stdin().lines() { if lines.send(serde_json::from_str(&line.unwrap()).unwrap()).is_err() { return; } });
    let mut client = Client::connect(bridge);
    if let Ok(early) = input.recv_timeout(Duration::from_millis(150)) && early["type"] == "prompt" { say(pi_message("LEAKED", 1, 0.0)); }
    let lenz = ["lenz_read", "lenz_submit_sketch"];
    match scenario {
        "pi-foreign-tool" => say(pi_report(&["lenz_read", "bash"], PI_MODEL)),
        "pi-no-tools" => say(pi_report(&[], PI_MODEL)),
        "pi-other-model" => say(pi_report(&lenz, "cloud/big")),
        _ => say(pi_report(&lenz, PI_MODEL)),
    }
    while let Ok(message) = input.recv() {
        if message["type"] == "abort" { say(json!({ "type": "agent_settled", "aborted": true })); continue; }
        assert_eq!(message["type"], "prompt");
        let question = message["message"].as_str().unwrap();
        if scenario == "pi-refused" {
            say(json!({ "type": "response", "command": "prompt", "success": false, "error": "No API key for home" }));
            continue;
        }
        if scenario == "pi-handled" {
            say(json!({ "type": "response", "command": "prompt", "success": true, "data": { "disposition": "handled" } }));
            continue;
        }
        say(json!({ "type": "response", "command": "prompt", "success": true, "data": { "disposition": "started" } }));
        say(pi_report(&lenz, if scenario == "pi-switches" { "cloud/big" } else { PI_MODEL }));
        match scenario {
            "pi-error" => {
                say(json!({ "type": "auto_retry_start", "attempt": 1 }));
                say(json!({ "type": "message_end", "message": { "role": "assistant", "stopReason": "error", "errorMessage": "Connection refused", "content": [], "usage": {} } }));
            }
            "pi-hang" => { say(pi_message("Looking.", 900, 0.0)); continue; }
            "pi-switches" => continue,
            "pi-dialog" => {
                say(json!({ "type": "extension_ui_request", "id": "n", "method": "notify", "message": "Hello" }));
                say(json!({ "type": "extension_ui_request", "id": "d", "method": "confirm", "title": "Allow?" }));
                assert_eq!(input.recv_timeout(Duration::from_secs(10)).unwrap(), json!({ "type": "extension_ui_response", "id": "d", "cancelled": true }));
                assert_eq!(client.call("submit_sketch", GOOD)["isError"], false);
            }
            _ => {
                say(pi_message(question, 900, if scenario == "pi-priced" { 0.01 } else { 0.0 }));
                if scenario == "pi-compacts" { say(json!({ "type": "compaction_end", "reason": "threshold", "aborted": false })); }
                assert_eq!(client.call("submit_sketch", GOOD)["isError"], false);
            }
        }
        // A run that pi goes on with ends at agent_settled, not here.
        say(json!({ "type": "agent_end", "willRetry": false }));
        say(json!({ "type": "agent_settled", "aborted": false }));
    }
    0
}

/// `questions` to one fake pi; the process afterwards, and everything it said.
fn ask_pi(scenario: &str, questions: &[&str], cancel: &Cancel) -> (Vec<Outcome>, Vec<String>, Process) {
    let bridge = Bridge::open().unwrap();
    let mut process = Process::spawn(Cli::Pi, fake_command(scenario, &bridge), bridge).unwrap();
    process.model = Some(format!("{PI_MODEL}:low"));
    let files = files();
    let mut texts = vec![];
    let outcomes = questions.iter().map(|question| {
        let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
        process.ask(question, Limits::new(200_000), Duration::from_secs(30), &mut toolbox, cancel, &mut |p| if let Progress::Text(text) = p {
            if scenario == "pi-hang" { cancel.cancel(); }
            texts.push(text);
        })
    }).collect();
    (outcomes, texts, process)
}

#[test]
fn pi_answers_question_after_question_through_lenz_tools() {
    let (outcomes, texts, mut pi) = ask_pi("pi-submits", &[QUESTION, "/mcp logout"], &Cancel::default());
    for outcome in &outcomes {
        assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Sketch(_))), "{outcome:?}");
        assert_eq!((outcome.usage, outcome.turns), (Usage { input: 910, cached: 400, output: 50, cost: None }, 1), "a local model has no price");
    }
    assert_eq!(texts, [QUESTION, "Question: /mcp logout"], "no thinking, and no question runs as one of pi's commands");
    assert!(pi.reusable());
    assert_eq!(pi.context(), 1360);
    assert_eq!(ask_pi("pi-priced", &[QUESTION], &Cancel::default()).0[0].usage.cost, Some(0.01));
}

#[test]
fn pi_is_asked_only_with_lenz_tools_and_the_chosen_model() {
    for (scenario, why) in [
        ("pi-foreign-tool", "Pi: it offered tools other than Lenz's (bash), so Lenz stopped it"),
        ("pi-no-tools", "Pi: it did not start Lenz's tools"),
        ("pi-other-model", "Pi: it runs cloud/big, not home/qwen:8b, so Lenz stopped it; choose its model in AI Agents"),
        ("pi-switches", "Pi: it runs cloud/big, not home/qwen:8b, so Lenz stopped it; choose its model in AI Agents"),
    ] {
        let (outcomes, texts, mut pi) = ask_pi(scenario, &[QUESTION], &Cancel::default());
        assert!(matches!(&outcomes[0].ending, Ending::Failed(e) if e.message == why), "{scenario}: {:?}", outcomes[0].ending);
        assert!(!texts.iter().any(|t| t == "LEAKED"), "{scenario}: the question waits for the check");
        assert!(!pi.reusable());
    }
    assert!(!ask_pi("pi-submits", &[QUESTION], &Cancel::default()).1.contains(&"LEAKED".to_owned()));
}

#[test]
fn pi_says_why_it_failed_and_survives_a_cancelled_question() {
    for (scenario, why) in [("pi-refused", "Pi: No API key for home"), ("pi-handled", "Pi: one of its extensions took the question"), ("pi-error", "Pi: Connection refused")] {
        let (outcomes, ..) = ask_pi(scenario, &[QUESTION], &Cancel::default());
        assert!(matches!(&outcomes[0].ending, Ending::Failed(e) if e.message == why), "{scenario}: {:?}", outcomes[0].ending);
    }
    let (outcomes, ..) = ask_pi("pi-dialog", &[QUESTION], &Cancel::default());
    assert!(matches!(outcomes[0].ending, Ending::Submitted(_)), "nobody sees an extension's dialog, so Lenz dismisses it: {:?}", outcomes[0].ending);
    let (outcomes, _, mut pi) = ask_pi("pi-hang", &[QUESTION], &Cancel::default());
    assert_eq!(outcomes[0].ending, Ending::Cancelled);
    assert!(pi.reusable(), "abort stops the question, not the conversation");
    let (_, _, pi) = ask_pi("pi-compacts", &[QUESTION], &Cancel::default());
    assert_eq!(pi.context(), u64::MAX, "what pi summarized is no longer there word for word: the next question starts a new conversation");
}

/// `pi.js` as pi loads it, in Node: it lists Lenz's tools over the bridge, runs one, and refuses any other tool.
#[cfg(unix)]
#[test]
fn the_pi_extension_gives_the_model_lenz_tools() {
    if Command::new("node").arg("--version").output().is_err() { eprintln!("node is not installed: not checked"); return; }
    let bridge = Bridge::open().unwrap();
    let launch = Launch { model: Some(PI_MODEL), ..launch(Cli::Pi, None) };
    let extension = args(&launch.command(&bridge, Ask { system: "", question: "", limits: Limits::new(1000) }).unwrap()).iter().find(|a| a.ends_with("lenz.mjs")).unwrap().clone();
    let script = format!(r#"
        import load from "file://{extension}";
        const tools = {{}}, on = {{}};
        const entry = (_, data) => console.log(JSON.stringify({{ type: "entry_appended", entry: {{ customType: "lenz", data }} }}));
        await load({{ registerTool: (t) => tools[t.name] = t, on: (name, f) => on[name] = f, appendEntry: entry, getActiveTools: () => Object.keys(tools) }});
        on.session_start({{}}, {{ model: {{ provider: "home", id: "qwen:8b" }} }});
        for await (const _ of process.stdin) break;
        const read = await tools.lenz_read.execute("1", {{ file: "shop/shipping.py", start: 1, end: 3 }});
        const bad = await tools.lenz_submit_sketch.execute("2", {BAD});
        const good = await tools.lenz_submit_sketch.execute("3", {GOOD});
        const text = JSON.stringify([read.isError, read.terminate, bad.isError, bad.terminate, good.isError, good.terminate,
            on.tool_call({{ toolName: "bash" }}).block, on.tool_call({{ toolName: "lenz_read" }}) ?? null]);
        console.log(JSON.stringify({{ type: "message_end", message: {{ role: "assistant", content: [{{ type: "text", text }}] }} }}));
        console.log(JSON.stringify({{ type: "agent_settled" }}));
        process.exit(0);
    "#);
    let mut command = Command::new("node");
    command.args(["--input-type=module", "-e", &script]);
    let mut process = Process::spawn(Cli::Pi, command, bridge).unwrap();
    process.model = Some(PI_MODEL.into());
    let (files, mut said) = (files(), vec![]);
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    let outcome = process.ask(QUESTION, Limits::new(200_000), Duration::from_secs(30), &mut toolbox, &Cancel::default(), &mut |p| if let Progress::Text(t) = p { said.push(t); });
    assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Sketch(_))), "{outcome:?}");
    assert_eq!(said, ["[false,false,true,false,false,true,true,null]"]);
    // Lenz may quit without waiting for pi, so the extension takes its folder away.
    process.child.wait().unwrap();
    assert!(!Path::new(&extension).parent().unwrap().exists());
}

/// Runs `scenario` as a `cli` agent against the sketch task.
fn fake(cli: Cli, scenario: &str, limits: Limits, timeout: Duration, cancel: &Cancel) -> (Outcome, Vec<Progress>, Duration) {
    fake_task(task(), cli, scenario, limits, timeout, cancel)
}

fn fake_task(task: Task, cli: Cli, scenario: &str, limits: Limits, timeout: Duration, cancel: &Cancel) -> (Outcome, Vec<Progress>, Duration) {
    let bridge = Bridge::open().unwrap();
    let command = fake_command(scenario, &bridge);
    let files = files();
    let mut toolbox = Toolbox::new(task, &Reader, &files, &lineage::NoEvidence);
    let mut seen = vec![];
    let started = Instant::now();
    let mut process = Process::spawn(cli, command, bridge).unwrap();
    let outcome = process.ask(QUESTION, limits, timeout, &mut toolbox, cancel, &mut |p| seen.push(p));
    (outcome, seen, started.elapsed())
}

#[test]
fn a_drawing_over_the_bridge_arrives_before_the_answer() {
    let bridge = Bridge::open().unwrap();
    let command = fake_command("claude-draws", &bridge);
    let (files, seen) = (files(), std::cell::RefCell::new(vec![]));
    let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, &files, &lineage::NoEvidence);
    toolbox.draw_with(|drawing| { seen.borrow_mut().push(format!("drawn {}", drawing.id)); Ok("Shown to the user.".into()) });
    let mut process = Process::spawn(Cli::Claude, command, bridge).unwrap();
    let outcome = process.ask(QUESTION, Limits::new(200_000), Duration::from_secs(30), &mut toolbox, &Cancel::default(), &mut |p| seen.borrow_mut().extend(p.step()));
    assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Answer(_))), "{outcome:?}");
    drop(toolbox);
    assert_eq!(seen.into_inner(), ["drawn how-cost", "Drew How cost runs", "Lenz accepted the result"]);
}

fn fake_command(scenario: &str, bridge: &Bridge) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "cli::tests::fake_cli", "--nocapture", "--test-threads=1", "--quiet"]).env(SCENARIO, scenario).env(BRIDGE, bridge.file());
    command
}

fn run(cli: Cli, scenario: &str) -> (Outcome, Vec<Progress>) {
    let (outcome, seen, _) = fake(cli, scenario, Limits::new(200_000), Duration::from_secs(30), &Cancel::default());
    (outcome, seen)
}

#[test]
fn claude_code_answers_through_lenz_tools_and_its_usage_is_counted_once_per_message() {
    let (outcome, seen) = run(Cli::Claude, "claude-submits");
    assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Sketch(_))), "{outcome:?}");
    // The result's total replaces the per-message sum, and carries the reported cost.
    assert_eq!(outcome.usage, Usage { input: 4300, cached: 300, output: 150, cost: Some(0.0123) });
    assert_eq!(outcome.turns, 3);
    assert_eq!(outcome.partial, None, "a later submission was accepted");
    assert!(seen.contains(&Progress::Text("Reading cost.".into())));
    assert!(seen.iter().any(|p| matches!(p, Progress::Tool { name, summary, is_error: false } if name == "read" && summary == "shop/shipping.py:1–3")));
    assert!(seen.iter().any(|p| matches!(p, Progress::Tool { name, is_error: true, .. } if name == "submit_sketch")));
    // Before the result: msg_1 once (1000 new, 100 read again), msg_2 and msg_3.
    assert!(seen.contains(&Progress::Usage(Usage { input: 1000 + 1500 + 1800, cached: 300, output: 60 + 80 + 10, cost: None })), "{seen:?}");
    let usage: Vec<_> = seen.iter().filter(|p| matches!(p, Progress::Usage(_))).collect();
    assert!(usage.windows(2).all(|w| w[0] != w[1]), "usage is reported when it changes: {usage:?}");
}

#[test]
fn a_chat_answer_comes_through_submit_answer_or_as_what_the_agent_last_said() {
    let chat = |scenario: &str| fake_task(Task::Chat { last_attempt: false }, Cli::Claude, scenario, Limits::new(200_000), Duration::from_secs(30), &Cancel::default());
    let (outcome, seen, _) = chat("claude-chat");
    let Ending::Submitted(Submitted::Answer(answer)) = &outcome.ending else { panic!("{outcome:?}") };
    assert_eq!((answer.text.as_str(), answer.cites.len()), ("Pickup is free: shop/shipping.py:3.", 1));
    assert_eq!(outcome.partial, None);
    assert!(seen.iter().any(|p| matches!(p, Progress::Tool { name, is_error: true, .. } if name == "submit_answer")), "{seen:?}");
    // It finished without submitting: what it said is the answer, citing nothing. A Sketch run still has no result.
    let (outcome, ..) = chat("claude-no-submit");
    assert!(matches!(&outcome.ending, Ending::Submitted(Submitted::Answer(a)) if a.text == "I think it returns 0." && a.cites.is_empty()), "{outcome:?}");
    let (outcome, _) = run(Cli::Claude, "claude-no-submit");
    assert!(matches!(&outcome.ending, Ending::NoResult(why) if why.contains("without calling submit_sketch")), "{outcome:?}");
}

#[test]
fn claude_code_gets_no_tool_answers_before_lenz_checked_its_init() {
    let (outcome, seen) = run(Cli::Claude, "claude-early-call");
    assert!(seen.contains(&Progress::Text("early: true".into())), "{seen:?}");
    assert!(matches!(&outcome.ending, Ending::NoResult(why) if why.contains("submit_sketch")), "{outcome:?}");
}

#[test]
fn a_run_offering_other_tools_or_without_lenz_tools_is_stopped() {
    let (outcome, _, took) = fake(Cli::Claude, "claude-foreign-tool", Limits::new(200_000), Duration::from_secs(30), &Cancel::default());
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.failure == Failure::Program && e.message.contains("Bash")), "{outcome:?}");
    assert!(took < Duration::from_secs(5), "stopped at once: {took:?}");
    let (outcome, _) = run(Cli::Claude, "claude-lenz-failed");
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.message.contains("could not start Lenz's tools (failed)")), "{outcome:?}");
}

#[test]
fn claude_code_stops_at_the_question_token_limit_and_turn_limit() {
    let (outcome, _, took) = fake(Cli::Claude, "claude-limit", Limits::new(10_000), Duration::from_secs(30), &Cancel::default());
    assert_eq!(outcome.ending, Ending::Limit);
    assert!(outcome.usage.total() >= 10_000 && outcome.usage.total() < 20_000, "{:?}", outcome.usage);
    assert_eq!(outcome.usage.cost, Some(0.02), "the interrupted result still says what it cost");
    assert!(took < Duration::from_secs(5), "{took:?}");
    let limits = Limits { tokens: 1_000_000, turns: 5 };
    let (outcome, _, _) = fake(Cli::Claude, "claude-limit", limits, Duration::from_secs(30), &Cancel::default());
    assert_eq!(outcome.ending, Ending::NoResult("no result after 5 turns".into()));
}

#[test]
fn a_run_without_a_submission_or_with_an_error_says_so() {
    let (outcome, _) = run(Cli::Claude, "claude-no-submit");
    assert_eq!(outcome.ending, Ending::NoResult("the agent finished without calling submit_sketch".into()));
    assert_eq!(outcome.usage.total(), 520);
    let (outcome, _) = run(Cli::Claude, "claude-error");
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.message == "Claude Code: Invalid API key · Please run /login"), "{outcome:?}");
    let (outcome, _) = run(Cli::Claude, "crash");
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.message.contains("something broke")), "{outcome:?}");
    let (outcome, _) = run(Cli::Codex, "codex-failed");
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.message == "Codex: unexpected status 401 Unauthorized"), "{outcome:?}");
}

#[test]
fn cancelling_or_the_time_limit_stops_the_agent() {
    let cancel = Cancel::default();
    let stopper = cancel.clone();
    let canceller = thread::spawn(move || { thread::sleep(Duration::from_millis(500)); stopper.cancel(); });
    let (outcome, _, took) = fake(Cli::Claude, "hang", Limits::new(200_000), Duration::from_secs(30), &cancel);
    canceller.join().unwrap();
    assert_eq!(outcome.ending, Ending::Cancelled);
    assert!(took < Duration::from_secs(7), "a signal ends what ignores the interrupts: {took:?}");

    let (outcome, _, took) = fake(Cli::Claude, "hang", Limits::new(200_000), Duration::from_secs(1), &Cancel::default());
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.failure == Failure::Timeout
        && e.message == "Claude Code did not finish within 1 second; it was still retrying the model's API"), "{outcome:?}");
    assert!(took < Duration::from_secs(8), "{took:?}");
}

#[test]
fn codex_answers_through_lenz_tools_and_reports_usage_when_its_turn_completes() {
    let (outcome, seen) = run(Cli::Codex, "codex-submits");
    assert!(matches!(outcome.ending, Ending::Submitted(Submitted::Sketch(_))), "{outcome:?}");
    assert_eq!((outcome.usage, outcome.turns), (Usage { input: 1000, cached: 4000, output: 300, cost: None }, 1));
    assert!(seen.contains(&Progress::Text("Submitted the Sketch.".into())));
    assert!(seen.iter().any(|p| matches!(p, Progress::Tool { name, .. } if name == "read")));
}

fn launch<'a>(cli: Cli, key: Option<&'a str>) -> Launch<'a> {
    Launch { cli, program: "agent", relay: Path::new("/opt/lenz/lenz-code"), root: Path::new("/work/shop"), model: Some("m1"), key, timeout: TIMEOUT }
}

fn args(command: &Command) -> Vec<String> { command.get_args().map(|a| a.to_string_lossy().into_owned()).collect() }

#[test]
fn the_commands_are_read_only_isolated_and_carry_lenz_server_and_key() {
    let bridge = Bridge::open().unwrap();
    let file = bridge.file().to_string_lossy().into_owned();
    let ask = Ask { system: "You explain code.", question: "-- what is speed?", limits: Limits::new(1000) };

    let claude = launch(Cli::Claude, None).command(&bridge, ask).unwrap();
    let a = args(&claude);
    assert_eq!(&a[..5], ["-p", "--input-format", "stream-json", "--output-format", "stream-json"]);
    assert!(!a.iter().any(|x| x.contains("what is speed")), "its questions come through its input");
    for flag in ["--restricted", "--strict-mcp-config", "--no-session-persistence"] { assert!(a.iter().any(|x| x == flag), "{flag}"); }
    let after = |flag: &str| a[a.iter().position(|x| x == flag).unwrap() + 1].clone();
    assert_eq!(after("--tools"), "");
    assert_eq!(after("--allowedTools"), "mcp__lenz__*");
    assert_eq!(after("--permission-mode"), "dontAsk");
    assert_eq!(after("--setting-sources"), "user");
    assert_eq!(after("--model"), "m1");
    assert_eq!(after("--append-system-prompt"), "You explain code.");
    let servers: Value = serde_json::from_str(&after("--mcp-config")).unwrap();
    assert_eq!(servers["mcpServers"]["lenz"], json!({ "type": "stdio", "command": "/opt/lenz/lenz-code", "args": ["mcp", file] }));
    assert_eq!(claude.get_current_dir(), Some(Path::new("/work/shop")));
    assert_eq!(claude.get_envs().count(), 0, "no key: the CLI's own login");

    let codex = launch(Cli::Codex, Some("sk-test")).command(&bridge, ask).unwrap();
    let a = args(&codex);
    assert_eq!(&a[..2], ["exec", "--json"]);
    for flag in ["--ephemeral", "--ignore-user-config", "--ignore-rules"] { assert!(a.iter().any(|x| x == flag), "{flag}"); }
    assert!(a.windows(2).any(|w| w == ["--sandbox", "read-only"]));
    assert!(a.windows(2).any(|w| w == ["--disable", "shell_tool"]));
    assert!(a.contains(&"mcp_servers.lenz.command=\"/opt/lenz/lenz-code\"".to_owned()));
    assert!(a.contains(&format!("mcp_servers.lenz.args=[\"mcp\", \"{file}\"]")));
    assert!(a.contains(&"mcp_servers.lenz.default_tools_approval_mode=\"approve\"".to_owned()));
    assert!(!a.iter().any(|x| x == "--trust" || x.contains("bypass")));
    assert_eq!(a.last().unwrap(), "You explain code.\n\n-- what is speed?");
    let envs: Vec<_> = codex.get_envs().map(|(k, v)| (k.to_owned(), v.map(ToOwned::to_owned))).collect();
    assert_eq!(envs, [("CODEX_API_KEY".into(), Some("sk-test".into()))]);

    let pi = launch(Cli::Pi, None).command(&bridge, ask).unwrap();
    let a = args(&pi);
    assert_eq!(&a[..3], ["--mode", "rpc", "--no-session"]);
    assert!(pi.get_current_dir().is_some_and(|folder| folder != Path::new("/work/shop")), "the user's pi extensions read the folder pi starts in, trusted or not");
    assert!(!a.iter().any(|x| x.contains("what is speed")), "its questions come through its input");
    for flag in ["--offline", "--no-approve", "--no-context-files", "--no-skills", "--no-prompt-templates", "--no-mcp"] { assert!(a.iter().any(|x| x == flag), "{flag}"); }
    for pair in [["--tools", "lenz_*"], ["--model", "m1"], ["--system-prompt", "You explain code."]] { assert!(a.windows(2).any(|w| w == pair), "{pair:?}"); }
    let extension = Path::new(&a[a.iter().position(|x| x == "--extension").unwrap() + 1]);
    assert_eq!(extension.parent(), bridge.file().parent(), "in the folder only this user opens, removed with it");
    assert!(std::fs::read_to_string(extension).unwrap().contains("lenz_"));
    let none = Launch { model: None, ..launch(Cli::Pi, None) }.command(&bridge, ask).unwrap_err();
    assert_eq!(none.message, "Pi: choose its model in AI Agents; its own default may run anywhere", "never pi's own default");
}

#[test]
fn pi_lists_its_models_by_the_name_it_takes() {
    let printed = "provider       model                context  max-out\nhome           qwen:8b              262.1K   16.4K\nopenrouter     z/glm-5              1M       8K\n";
    assert_eq!(pi::models(printed), ["home/qwen:8b", "openrouter/z/glm-5"]);
    assert_eq!([pi::model("home/qwen:8b"), pi::model("home/qwen:8b:low"), pi::model("home/qwen:off")], ["home/qwen:8b", "home/qwen:8b", "home/qwen"]);
}

#[test]
fn versions_are_read_and_old_or_missing_programs_refused() {
    assert_eq!(parse_version("2.1.351 (Claude Code)"), Some(Version(2, 1, 351)));
    assert_eq!(parse_version("codex-cli 0.178.0\n"), Some(Version(0, 178, 0)));
    assert_eq!(parse_version("no version here 1.2"), None);
    assert_eq!(said(&"x".repeat(1000)).chars().count(), ERROR_CHARS);
    assert!(Version(2, 1, 351) >= Cli::Claude.minimum() && Version(2, 0, 999) < Cli::Claude.minimum());
    assert_eq!([words(Duration::from_secs(40)), words(Duration::from_secs(60)), words(TIMEOUT)], ["40 seconds", "60 seconds", "15 minutes"]);

    let missing = check_version(Cli::Codex, "/nonexistent/codex").unwrap_err();
    assert!(missing.message.starts_with("Codex: Lenz could not run /nonexistent/codex"), "{}", missing.message);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let script = |name: &str, version: &str| {
            let path = folder.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\necho '{version}'\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.to_string_lossy().into_owned()
        };
        let old = check_version(Cli::Claude, &script("old", "2.0.1 (Claude Code)")).unwrap_err();
        assert_eq!(old.message, "Claude Code: version 2.0.1 is older than 2.1.350, the oldest Lenz works with; update it");
        assert_eq!(check_version(Cli::Claude, &script("new", "2.1.351 (Claude Code)")), Ok(Version(2, 1, 351)));
    }
}

#[test]
fn claude_init_must_show_lenz_tools_only() {
    assert_eq!(claude_init_problem(&init(&["mcp__lenz__read"], "connected")), None);
    let mut other = init(&["mcp__lenz__read"], "connected");
    other["mcp_servers"].as_array_mut().unwrap().push(json!({ "name": "project", "status": "connected" }));
    assert_eq!(claude_init_problem(&other).as_deref(), Some("it started another tool server (project), so Lenz stopped it"));
    let none = json!({ "type": "system", "subtype": "init", "tools": [], "mcp_servers": [] });
    assert_eq!(claude_init_problem(&none).as_deref(), Some("it did not start Lenz's tools"));
}

/// The manual check against an installed CLI: `LENZ_REAL_CLI=claude|codex|pi LENZ_RELAY=<lenz-code-tui> cargo test -p
/// lenz-agent real_cli -- --ignored --nocapture`, with `LENZ_REAL_MODEL` for Pi. Prints the progress and outcome of
/// one Sketch question.
#[test]
#[ignore = "runs a real command-line agent"]
fn real_cli() {
    let cli = match std::env::var("LENZ_REAL_CLI").as_deref() { Ok("codex") => Cli::Codex, Ok("pi") => Cli::Pi, _ => Cli::Claude };
    let relay = PathBuf::from(std::env::var("LENZ_RELAY").expect("LENZ_RELAY: the lenz-code-tui executable"));
    let root = std::env::temp_dir();
    let program = match cli { Cli::Claude => "claude", Cli::Codex => "codex", Cli::Pi => "pi" };
    let model = std::env::var("LENZ_REAL_MODEL").ok();
    let timeout = Duration::from_secs(std::env::var("LENZ_REAL_TIMEOUT").ok().and_then(|s| s.parse().ok()).unwrap_or(120));
    let launch = Launch { cli, program, relay: &relay, root: &root, model: model.as_deref(), key: None, timeout };
    let files = files();
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    let ask = Ask { system: "Retell code simply.", question: "Sketch cost in shop/shipping.py lines 1-3, then call submit_sketch.", limits: Limits::new(200_000) };
    let outcome = super::ask(&launch, &mut toolbox, ask, &Cancel::default(), &mut |p| if !matches!(p, Progress::Usage(_)) { println!("progress: {p:?}") });
    println!("outcome: {outcome:?}\nreport: {}", outcome.report(200_000));
}
