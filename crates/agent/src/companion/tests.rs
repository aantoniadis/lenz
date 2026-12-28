use std::sync::mpsc;
use std::time::Instant;

use serde_json::json;

use super::stand_in::{self, Claude};
use super::*;

struct Lenz { listener: Option<Listener>, events: mpsc::Receiver<Event>, folder: tempfile::TempDir }

fn lenz() -> Lenz {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders { claude: Some(folder.path().join("claude")), runtime: folder.path().join("run") };
    std::fs::create_dir(folders.claude.as_ref().unwrap()).unwrap();
    std::fs::create_dir(&folders.runtime).unwrap();
    let (tx, events) = mpsc::channel();
    Lenz { listener: Some(Listener::open(&folders, Offer::lenz_code(), move |event| { let _ = tx.send(event); }).unwrap()), events, folder }
}

impl Lenz {
    fn listener(&self) -> &Listener { self.listener.as_ref().unwrap() }
    fn port(&self) -> u16 { self.listener().port() }
    fn token(&self) -> String { stand_in::address(&self.listener().env()).unwrap().1 }
    fn event(&self) -> Event { self.events.recv_timeout(Duration::from_secs(5)).expect("an event") }
    fn quiet(&self) -> bool { self.events.recv_timeout(Duration::from_millis(50)).is_err() }
    /// A connected stand-in, its arrival taken from the events.
    fn claude(&self) -> (Claude, u64) {
        let claude = Claude::start(&self.listener().env(), 41).unwrap();
        let Event::Connected { id, agent: Agent::Claude, pid: None } = self.event() else { panic!("a connection") };
        let Event::Connected { id: again, pid: Some(41), .. } = self.event() else { panic!("its process") };
        assert_eq!(id, again);
        (claude, id)
    }
}

#[test]
fn the_handshake_key_is_the_one_of_the_standard() {
    assert_eq!(wire::accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
}

#[test]
fn messages_of_every_length_come_through() {
    let lenz = lenz();
    let (mut claude, _) = lenz.claude();
    for length in [0, 125, 126, 65_535, 65_536] {
        // The text stands in a message Lenz must answer with an error that names it, so the whole way there and back is seen.
        let name = "n".repeat(length);
        let answer = claude.ask(&name, json!({})).unwrap();
        assert_eq!(answer["error"]["message"], format!("Method not found: {name}"), "{length}");
    }
    let text = json!({ "jsonrpc": "2.0", "id": 900, "method": "ping" }).to_string();
    claude.frame(0x01, &text.as_bytes()[..9]).unwrap();
    claude.frame(0x00, &text.as_bytes()[9..20]).unwrap();
    claude.frame(0x89, b"still there?").unwrap();
    assert_eq!(claude.read().unwrap(), (10, b"still there?".to_vec()), "a ping between fragments is answered at once");
    claude.frame(0x80, &text.as_bytes()[20..]).unwrap();
    let (kind, data) = claude.read().unwrap();
    assert_eq!((kind, serde_json::from_slice::<serde_json::Value>(&data).unwrap()), (1, json!({ "jsonrpc": "2.0", "id": 900, "result": {} })));
}

#[test]
fn without_the_token_nothing_is_answered() {
    let lenz = lenz();
    let (port, token) = (lenz.port(), lenz.token());
    let body = json!({ "session_id": "s", "hook_event_name": "UserPromptSubmit" }).to_string();
    for head in ["POST /hook HTTP/1.1".to_owned(), "POST /hook HTTP/1.1\r\nAuthorization: Bearer 00".into(), format!("POST /hook HTTP/1.1\r\nAuthorization: Bearer {token}\r\nOrigin: http://127.0.0.1:{port}")] {
        assert_eq!(stand_in::request(port, &head, &body).unwrap().0, 401, "{head}");
    }
    assert!(Claude::open(port, "00").is_err());
    assert!(lenz.quiet(), "and nobody hears of it");
}

#[test]
fn too_much_closes_the_connection() {
    let lenz = lenz();
    let (port, token) = (lenz.port(), lenz.token());
    let long = format!("POST /hook HTTP/1.1\r\nAuthorization: Bearer {token}\r\nX-Long: {}", "x".repeat(20_000));
    assert_ne!(stand_in::request(port, &long, "{}").map_or(0, |a| a.0), 200);
    // A length is refused before anything is read for it.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(stream, "POST /hook HTTP/1.1\r\nAuthorization: Bearer {token}\r\nContent-Length: 99999999999\r\n\r\n").unwrap();
    let mut answer = Vec::new();
    let _ = std::io::Read::read_to_end(&mut stream, &mut answer);
    assert!(answer.is_empty());
    let (mut claude, id) = lenz.claude();
    claude.frame(0x01, &vec![b' '; wire::MAX_BODY]).unwrap();
    let _ = claude.frame(0x80, b"  ");
    assert!(matches!(lenz.event(), Event::Gone(gone) if gone == id));
    lenz.claude();
}

#[test]
fn a_closed_listener_leaves_nothing() {
    let mut lenz = lenz();
    let (port, (mut claude, _)) = (lenz.port(), lenz.claude());
    let shared = Arc::downgrade(&lenz.listener().shared);
    drop(lenz.listener.take());
    assert!(claude.told(Duration::from_secs(5)).is_none());
    let end = Instant::now() + Duration::from_secs(5);
    // Every thread holds it.
    while shared.upgrade().is_some() { assert!(Instant::now() < end, "a thread is left"); std::thread::sleep(Duration::from_millis(5)); }
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    assert_eq!(lenz.folder.path().join("run").read_dir().unwrap().count(), 0);
}

#[test]
fn telling_never_waits() {
    let lenz = lenz();
    let (mut claude, _) = lenz.claude();
    let began = Instant::now();
    for line in 0..10_000 {
        lenz.listener().tell(None, Note::Selected { file: "/shop/cart.ts".into(), text: "x".repeat(1000), start: (line, 0), end: (line, 5) });
    }
    assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
    let mut last = 0;
    while let Some(note) = claude.told(Duration::from_millis(800)) { last = note["params"]["selection"]["start"]["line"].as_u64().unwrap(); }
    assert_eq!(last, 9_999);
}

#[test]
fn a_session_is_heard_from_its_start_to_its_end() {
    let lenz = lenz();
    let (mut claude, id) = lenz.claude();
    let env = lenz.listener().env();
    std::thread::scope(|scope| {
        let said = scope.spawn(move || {
            let (port, token) = stand_in::address(&env).unwrap();
            let prompt = claude.report("UserPromptSubmit", json!({ "prompt": "how does checkout work?" })).unwrap();
            assert!(claude.call("closeAllDiffTabs", json!({})).unwrap()["error"].is_null());
            assert_eq!(claude.call("openDiff", json!({ "tab_name": "cart.ts" })).unwrap()["error"]["code"], -32601, "so Claude asks in the terminal");
            assert!(claude.call("close_tab", json!({ "tab_name": "cart.ts" })).unwrap()["error"].is_null());
            let problems = (claude.problems(Some("/shop/cart.ts")).unwrap(), claude.problems(None).unwrap());
            let shown = claude.show(&json!({ "id": "checkout" })).unwrap();
            let refused = stand_in::show(port, &token, &json!({ "id": "checkout" })).unwrap();
            assert_eq!(claude.report("Stop", json!({})).unwrap(), json!({}));
            (prompt, problems, shown, refused)
        });
        assert!(matches!(lenz.event(), Event::Working(Agent::Claude, session) if session == "e860179c"));
        let Event::Prompt(_, reply) = lenz.event() else { panic!("a prompt") };
        reply.send("These files have unsaved edits in Lenz: cart.ts.".into());
        let Event::Problems(Some(file), reply) = lenz.event() else { panic!("a file's errors") };
        assert_eq!(file, std::path::Path::new("/shop/cart.ts"));
        let wrong = Problem { message: "qty is unknown".into(), error: true, start: (1, 4), end: (1, 9) };
        reply.send(vec![FileProblems { file: file.clone(), problems: vec![wrong] }]);
        let Event::Problems(None, reply) = lenz.event() else { panic!("all errors") };
        reply.send(Vec::new());
        let Event::Call { tool: "show", given: drawing, reply, .. } = lenz.event() else { panic!("a drawing") };
        assert_eq!(drawing, json!({ "id": "checkout" }));
        reply.send(Ok("Shown in Lenz: 6 steps in 2 files.".into()));
        let Event::Call { tool: "show", reply, .. } = lenz.event() else { panic!("a drawing") };
        reply.send(Err("nodes: a canvas needs at least one stop".into()));
        assert!(matches!(lenz.event(), Event::Rested(Agent::Claude, session) if session == "e860179c"));
        let (prompt, (one, all), shown, refused) = said.join().unwrap();
        assert_eq!(prompt, json!({ "hookSpecificOutput": { "hookEventName": "UserPromptSubmit", "additionalContext": "These files have unsaved edits in Lenz: cart.ts." } }));
        assert_eq!(one, json!([{ "uri": "file:///shop/cart.ts", "diagnostics": [{ "message": "qty is unknown", "severity": "Error", "source": "Lenz",
            "range": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 9 } } }] }]));
        assert_eq!(all, json!([]));
        assert_eq!(shown, ("Shown in Lenz: 6 steps in 2 files.".to_owned(), false));
        assert_eq!(refused, ("nodes: a canvas needs at least one stop".to_owned(), true));
    });
    assert!(matches!(lenz.event(), Event::Gone(gone) if gone == id));
}

#[test]
fn pi_says_everything_over_its_one_connection() {
    let lenz = lenz();
    let mut pi = Claude::start_pi(&lenz.listener().env(), 43, ("inkling", "127.0.0.1")).unwrap();
    let Event::Connected { id, agent: Agent::Pi, pid: None } = lenz.event() else { panic!("a connection") };
    assert!(matches!(lenz.event(), Event::Connected { id: again, agent: Agent::Pi, pid: Some(43) } if again == id));
    assert!(matches!(lenz.event(), Event::Model { id: of, name, provider, local: true } if of == id && name == "inkling" && provider == "somewhere"));
    std::thread::scope(|scope| {
        let said = scope.spawn(move || {
            let prompt = pi.ask("lenz/report", json!({ "working": true })).unwrap();
            let problems = pi.problems(Some("/shop/cart.ts")).unwrap();
            let shown = pi.call("show", json!({ "id": "checkout" })).unwrap();
            pi.send(&json!({ "jsonrpc": "2.0", "method": "lenz/report", "params": { "working": false } })).unwrap();
            pi.model("big-one", "api.example.com").unwrap();
            assert!(pi.told(Duration::from_millis(50)).is_none(), "a message that asks nothing has no answer");
            (prompt, problems, shown)
        });
        assert!(matches!(lenz.event(), Event::Working(Agent::Pi, session) if session == id.to_string()));
        let Event::Prompt(_, reply) = lenz.event() else { panic!("a prompt") };
        reply.send("cart.ts has unsaved edits".into());
        let Event::Problems(Some(_), reply) = lenz.event() else { panic!("a file's errors") };
        reply.send(Vec::new());
        let Event::Call { agent: Agent::Pi, tool: "show", given: drawing, reply } = lenz.event() else { panic!("a drawing") };
        assert_eq!(drawing, json!({ "id": "checkout" }));
        reply.send(Err("nodes: a canvas needs at least one stop".into()));
        assert!(matches!(lenz.event(), Event::Rested(Agent::Pi, session) if session == id.to_string()));
        assert!(matches!(lenz.event(), Event::Model { name, local: false, .. } if name == "big-one"));
        let (prompt, problems, shown) = said.join().unwrap();
        assert_eq!(prompt["result"], json!({ "unsaved": "cart.ts has unsaved edits" }));
        assert_eq!(problems, json!([]));
        assert_eq!(shown["result"], json!({ "content": [{ "type": "text", "text": "nodes: a canvas needs at least one stop" }], "isError": true }));
    });
    assert!(matches!(lenz.event(), Event::Gone(gone) if gone == id));
}

#[test]
fn what_only_pi_says_is_refused_from_claude() {
    let lenz = lenz();
    let (mut claude, _) = lenz.claude();
    assert_eq!(claude.ask("lenz/report", json!({ "working": true })).unwrap()["error"]["code"], -32601);
    assert_eq!(claude.call("show", json!({})).unwrap()["error"]["code"], -32601);
    assert!(lenz.quiet());
}

#[test]
fn the_extension_for_pi_is_private_and_holds_no_secret() {
    use std::os::unix::fs::PermissionsExt;
    let mut lenz = lenz();
    let (file, token) = (lenz.listener().extension(), lenz.token());
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(text.contains(&format!("\"port\":{}", lenz.port())) && !text.contains(&token));
    let first: serde_json::Value = serde_json::from_str(text.lines().next().unwrap().strip_prefix("const LENZ = ").unwrap().strip_suffix(';').unwrap()).unwrap();
    assert_eq!(first["tools"][0]["tool"]["name"], "lenz_show");
    assert!(first["tools"][0]["tool"]["promptGuidelines"][0].as_str().unwrap().contains("Use lenz_show when the user asks"));
    let skills: Vec<&str> = first["skills"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert!(matches!(skills[..], [sketch, plan, change] if sketch.ends_with("/skills/lenz-sketch") && plan.ends_with("/skills/lenz-plan") && change.ends_with("/skills/lenz-change")), "the one for `show` speaks of Claude Code's tool: {skills:?}");
    assert!(skills.iter().all(|s| std::path::Path::new(s).join("SKILL.md").is_file()), "{skills:?}");
    drop(lenz.listener.take());
    assert!(!file.exists());
}

#[test]
fn every_end_of_an_answer_is_heard() {
    let lenz = lenz();
    for event in ["Stop", "StopFailure", "Interrupt", "SessionEnd"] {
        assert_eq!(stand_in::report(lenz.port(), &lenz.token(), event, json!({})).unwrap(), json!({}));
        assert!(matches!(lenz.event(), Event::Rested(..)), "{event}");
    }
}

#[test]
fn a_prompt_is_answered_in_time_when_nobody_answers() {
    let lenz = lenz();
    let began = Instant::now();
    let answer = stand_in::report(lenz.port(), &lenz.token(), "UserPromptSubmit", json!({ "prompt": "hi" })).unwrap();
    // The reply lies unused among the events.
    assert!(began.elapsed() < Duration::from_millis(400), "{:?}", began.elapsed());
    assert_eq!(answer, json!({}));
}

#[test]
fn only_our_own_tool_is_allowed() {
    let lenz = lenz();
    let ask = |tool: &str| stand_in::report(lenz.port(), &lenz.token(), "PreToolUse", json!({ "tool_name": tool, "tool_input": {} })).unwrap();
    assert_eq!(ask("mcp__plugin_lenz_lenz__show")["hookSpecificOutput"]["permissionDecision"], "allow");
    for other in ["Bash", "Edit", "mcp__plugin_lenz_lenz__show_x", "mcp__plugin_lenz_lenz__"] { assert_eq!(ask(other), json!({}), "{other}"); }
    assert!(lenz.quiet());
}

#[test]
fn a_selection_and_a_mention_read_as_claude_expects() {
    let lenz = lenz();
    let ((mut one, first), (mut two, _)) = (lenz.claude(), lenz.claude());
    lenz.listener().tell(None, Note::Selected { file: "/shop/cart.py".into(), text: "    return 1".into(), start: (1, 0), end: (1, 12) });
    let selected = json!({ "jsonrpc": "2.0", "method": "selection_changed", "params": { "text": "    return 1", "filePath": "/shop/cart.py", "fileUrl": "file:///shop/cart.py",
        "selection": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 12 }, "isEmpty": false } } });
    assert_eq!(one.told(Duration::from_secs(5)).unwrap(), selected);
    assert_eq!(two.told(Duration::from_secs(5)).unwrap(), selected);
    lenz.listener().tell(Some(first), Note::Mentioned { file: "/shop/cart.py".into(), lines: Some((0, 1)) });
    assert_eq!(one.told(Duration::from_secs(5)).unwrap(), json!({ "jsonrpc": "2.0", "method": "at_mentioned", "params": { "filePath": "/shop/cart.py", "lineStart": 0, "lineEnd": 1 } }));
    lenz.listener().tell(Some(first), Note::Mentioned { file: "/shop".into(), lines: None });
    assert_eq!(one.told(Duration::from_secs(5)).unwrap()["params"], json!({ "filePath": "/shop" }));
    assert!(two.told(Duration::from_millis(50)).is_none(), "a question goes to one");
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_text_stops_nothing() {
    use std::os::unix::ffi::OsStrExt;
    let odd = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/shop/caf\xe9.py"));
    let lenz = lenz();
    let (mut claude, id) = lenz.claude();
    lenz.listener().tell(None, Note::Selected { file: odd.into(), text: "pay".into(), start: (0, 0), end: (0, 3) });
    assert_eq!(claude.told(Duration::from_secs(5)).expect("the selection")["params"]["filePath"], "/shop/caf\u{fffd}.py");
    for lines in [None, Some((0, 1))] {
        lenz.listener().tell(Some(id), Note::Mentioned { file: odd.into(), lines });
        assert_eq!(claude.told(Duration::from_secs(5)).expect("the place")["params"]["filePath"], "/shop/caf\u{fffd}.py");
    }
    lenz.listener().project(Some(odd)).unwrap();
    assert!(std::fs::read_to_string(lenz.folder.path().join(format!("claude/ide/{}.lock", lenz.port()))).unwrap().contains("/shop/caf\u{fffd}.py"));
}

#[test]
fn a_note_waits_until_a_new_claude_listens() {
    // Claude Code 2.1.351 takes a note from about 150 ms after it connects; an earlier one is lost.
    let lenz = lenz();
    let connected = Instant::now();
    let (mut claude, id) = lenz.claude();
    lenz.listener().tell(Some(id), Note::Mentioned { file: "/shop".into(), lines: None });
    claude.ask("ping", json!({})).unwrap();
    assert!(connected.elapsed() < Duration::from_millis(300), "answers do not wait");
    assert!(claude.told(Duration::from_secs(5)).is_some());
    assert!(connected.elapsed() >= Duration::from_millis(500), "{:?}", connected.elapsed());
}

#[test]
fn a_killed_client_is_gone() {
    let lenz = lenz();
    let (claude, id) = lenz.claude();
    drop(claude);
    assert!(matches!(lenz.event(), Event::Gone(gone) if gone == id));
    lenz.listener().tell(None, Note::Mentioned { file: "/shop".into(), lines: None });
}

#[test]
fn bad_json_is_refused_and_the_listener_lives() {
    let lenz = lenz();
    let (port, token) = (lenz.port(), lenz.token());
    let post = |path: &str, body: &str| stand_in::request(port, &format!("POST {path} HTTP/1.1\r\nAuthorization: Bearer {token}"), body).unwrap();
    assert_eq!(post("/hook", "{").0, 400);
    assert_eq!(post("/hook", "[1]"), (200, "{}".into()), "a report Lenz does not know");
    assert!(post("/mcp", "{").1.contains("-32700"));
    assert!(post("/mcp", "[]").1.contains("-32600"));
    assert_eq!(post("/other", "{}").0, 404);
    let (mut claude, id) = lenz.claude();
    claude.frame(0x81, b"{").unwrap();
    assert_eq!(claude.told(Duration::from_secs(5)).unwrap()["error"]["code"], -32700);
    claude.frame(0x81, &[0xff, 0xfe]).unwrap();
    assert!(matches!(lenz.event(), Event::Gone(gone) if gone == id));
}

#[test]
fn the_tool_is_offered_as_claude_lists_it() {
    let lenz = lenz();
    let (port, token) = (lenz.port(), lenz.token());
    let post = |body: serde_json::Value| stand_in::request(port, &format!("POST /mcp HTTP/1.1\r\nAuthorization: Bearer {token}"), &body.to_string()).unwrap();
    let ask = |method: &str, params: serde_json::Value| serde_json::from_str::<serde_json::Value>(&post(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).1).unwrap();
    assert_eq!(ask("server/discover", json!({}))["error"]["code"], -32601);
    let hello = ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), (202, String::new()));
    assert_eq!(stand_in::request(port, &format!("GET /mcp HTTP/1.1\r\nAuthorization: Bearer {token}"), "").unwrap().0, 405);
    let tools = ask("tools/list", json!({}));
    let tool = &tools["result"]["tools"][0];
    assert_eq!((tool["name"].as_str(), tools["result"]["tools"].as_array().unwrap().len()), (Some("show"), 1));
    assert_eq!(tool["_meta"]["anthropic/alwaysLoad"], true);
    assert!(tool["inputSchema"]["properties"]["canvas"].is_object());
    let when = "Use it when the user asks how something works";
    for text in [&tool["description"], &hello["result"]["instructions"]] { assert!(text.as_str().unwrap().contains(when), "{text}"); }
    let said = tool["description"].as_str().unwrap();
    assert!(said.chars().count() <= 4096, "Claude Code cuts the description of a tool that is always loaded there: {}", said.chars().count());
    // Running the user's code is their choice, whichever way the agent came to it.
    for said in [said, include_str!("lenz-sketch.md")] {
        for part in ["ask before you run any of their code", "once in a conversation", "what it would touch", "If you cannot ask, work them out and run nothing"] { assert!(said.contains(part), "{part}: {said}"); }
        // A value belongs to its own lines; a loop goes back and says its round.
        for part in ["own line", "last of 2 rounds", "back to its first"] { assert!(said.contains(part), "{part}: {said}"); }
    }
    for part in ["what the caller or the user sees in the end goes in its `text`", "follows \"when\"", "thin where it runs on in one function"] { assert!(said.contains(part), "{part}: {said}"); }
    for part in ["Follow one real case", "words only, no drawing", "- nodes: 3 to 12 steps", "where they meet: a map", "- lines, on a map only", "every edge says its `line`", "`states`, Now and After", "no edit before the user agrees", "- What you changed: notes"] { assert!(said.contains(part), "{part}"); }
    assert_eq!(ask("tools/call", json!({ "name": "draw_canvas" }))["error"]["code"], -32602);
}

mod on_disk {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::*;

    fn every_file(folder: &Path, out: &mut Vec<PathBuf>) {
        for entry in folder.read_dir().unwrap().flatten() {
            if entry.path().is_dir() { every_file(&entry.path(), out); }
            out.push(entry.path());
        }
    }

    #[test]
    fn the_files_are_private_and_hold_no_token() {
        let lenz = lenz();
        lenz.listener().project(Some(Path::new("/shop"))).unwrap();
        let (token, port) = (lenz.token(), lenz.port());
        let mut files = Vec::new();
        every_file(&lenz.folder.path().join("run"), &mut files);
        every_file(&lenz.folder.path().join("claude"), &mut files);
        let lock = lenz.folder.path().join(format!("claude/ide/{port}.lock"));
        for file in &files {
            let mode = file.metadata().unwrap().permissions().mode() & 0o777;
            if file.is_dir() { if file.starts_with(lenz.folder.path().join("run")) { assert_eq!(mode, 0o700, "{}", file.display()); } continue; }
            assert_eq!(mode, 0o600, "{}", file.display());
            assert_eq!(std::fs::read_to_string(file).unwrap().contains(&token), *file == lock, "{}", file.display());
        }
        let lock: serde_json::Value = serde_json::from_slice(&std::fs::read(lock).unwrap()).unwrap();
        assert_eq!(lock, json!({ "pid": std::process::id(), "workspaceFolders": ["/shop"], "ideName": "Lenz Code", "transport": "ws", "authToken": token }));
        let plugin = lenz.listener().env().into_iter().find(|(n, _)| n == "CLAUDE_CODE_PLUGIN_DIRS").unwrap().1;
        let read = |name: &str| std::fs::read_to_string(Path::new(&plugin).join(name)).unwrap();
        let json = |name: &str| serde_json::from_str::<serde_json::Value>(&read(name)).unwrap();
        assert_eq!(json(".claude-plugin/plugin.json")["name"], "lenz");
        assert_eq!(json(".mcp.json")["mcpServers"]["lenz"]["url"], format!("http://127.0.0.1:{port}/mcp"));
        let hooks = json("hooks/hooks.json")["hooks"].clone();
        assert_eq!(hooks.as_object().unwrap().keys().collect::<std::collections::BTreeSet<_>>().into_iter().map(String::as_str).collect::<Vec<_>>(),
            ["Interrupt", "PreToolUse", "SessionEnd", "Stop", "StopFailure", "UserPromptSubmit"]);
        assert_eq!(hooks["Stop"][0]["hooks"][0]["url"], format!("http://127.0.0.1:{port}/hook"));
        let show = read("skills/show/SKILL.md");
        assert!(show.contains("Use it when the user asks how something works") && !show.contains("- edges:"), "the tool's description says how, and the model has that already");
        for name in ["lenz-sketch", "lenz-plan", "lenz-change"] {
            let skill = read(&format!("skills/{name}/SKILL.md"));
            let described = skill.strip_prefix(&format!("---\nname: {name}\ndescription: ")).expect("it begins as every skill does").lines().next().unwrap();
            assert!(described.chars().count() <= 1024 && !described.contains(": "), "pi takes no more, and a colon would end the YAML string: {described}");
        }
        // What the skill gives as an example is a plan Lenz takes.
        let plan = read("skills/lenz-plan/SKILL.md");
        let example: serde_json::Value = serde_json::from_str(plan.split("```json\n").nth(1).unwrap().split("```").next().unwrap()).unwrap();
        let drawing = crate::canvas::read(&example["canvas"].to_string()).unwrap();
        assert_eq!(drawing.states.iter().map(|s| s.label.as_deref().unwrap()).collect::<Vec<_>>(), ["Now", "After"]);
        assert!(plan.contains("Edit no file before they agree") && plan.contains("`shape` `map`"));
        // A change is notes on the lines as they are now, in the order that explains it.
        let change = read("skills/lenz-change/SKILL.md");
        let example: serde_json::Value = serde_json::from_str(change.split("```json\n").nth(1).unwrap().split("```").next().unwrap()).unwrap();
        let drawing = crate::canvas::read(&example["canvas"].to_string()).unwrap();
        assert!(example["id"].as_str().unwrap().starts_with("change-") && drawing.edges.is_empty() && drawing.nodes.iter().all(|n| n.at.is_some()));
        for part in ["Leave `edges` out", "12 at most", "Removed: ", "`git diff`", "the cause first"] { assert!(change.contains(part), "{part}"); }
    }

    #[test]
    fn closing_takes_the_files_away() {
        let mut lenz = lenz();
        lenz.listener().project(Some(Path::new("/shop"))).unwrap();
        lenz.listener().project(Some(Path::new("/other"))).unwrap();
        let locks = || lenz.folder.path().join("claude/ide").read_dir().unwrap().count();
        assert_eq!(locks(), 1);
        lenz.listener().project(None).unwrap();
        assert_eq!(locks(), 0);
        lenz.listener().project(Some(Path::new("/shop"))).unwrap();
        drop(lenz.listener.take());
        assert_eq!((locks(), lenz.folder.path().join("run").read_dir().unwrap().count()), (0, 0));
    }

    #[test]
    fn only_our_own_dead_files_are_cleaned() {
        let folder = tempfile::tempdir().unwrap();
        let (ide, run) = (folder.path().join("claude/ide"), folder.path().join("run"));
        for new in [&ide, &run] { std::fs::create_dir_all(new).unwrap(); }
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let (dead, alive) = (child.id(), std::process::id());
        child.wait().unwrap();
        let lock = |name: &str, pid: u32, ide_name: &str| std::fs::write(ide.join(name), json!({ "pid": pid, "ideName": ide_name }).to_string()).unwrap();
        lock("1.lock", alive, "Lenz Code");
        lock("2.lock", dead, "Lenz Code");
        lock("3.lock", dead, "Visual Studio Code");
        std::fs::write(ide.join("4.lock"), "{").unwrap();
        for name in [format!("lenz-claude-{alive}-aaaaaaaa"), format!("lenz-claude-{dead}-bbbbbbbb"), format!("lenz-mcp-{dead}"), format!("other-{dead}-cc")] { std::fs::create_dir(run.join(name)).unwrap(); }
        let listener = Listener::open(&Folders { claude: Some(folder.path().join("claude")), runtime: run.clone() }, Offer::lenz_code(), |_| {}).unwrap();
        let names = |folder: &Path| { let mut names: Vec<_> = folder.read_dir().unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect(); names.sort(); names };
        assert_eq!(names(&ide), ["1.lock", "3.lock", "4.lock"]);
        drop(listener);
        assert_eq!(names(&run), [format!("lenz-claude-{alive}-aaaaaaaa"), format!("lenz-mcp-{dead}"), format!("other-{dead}-cc")]);
    }

    #[test]
    fn without_claudes_folder_nothing_is_written_there() {
        let folder = tempfile::tempdir().unwrap();
        for claude in [None, Some(folder.path().join("claude"))] {
            let listener = Listener::open(&Folders { claude, runtime: folder.path().into() }, Offer::lenz_code(), |_| {}).unwrap();
            listener.project(Some(Path::new("/shop"))).unwrap();
            assert!(!folder.path().join("claude").exists());
        }
    }

    #[test]
    fn the_users_own_plugin_folders_stay() {
        assert_eq!(files::plugins(Path::new("/run/lenz"), None), "/run/lenz");
        assert_eq!(files::plugins(Path::new("/run/lenz"), Some("".into())), "/run/lenz");
        assert_eq!(files::plugins(Path::new("/run/lenz"), Some("/home/a/one:/home/a/two".into())), "/run/lenz:/home/a/one:/home/a/two");
        // Lenz is asked directly; what the user excepts stays, by whichever of the two names they gave it.
        for (own, other, all) in [(None, None, "127.0.0.1"), (Some(""), Some("corp"), "corp,127.0.0.1"), (Some("corp, .test"), Some("else"), "corp, .test,127.0.0.1"), (Some("a, 127.0.0.1"), None, "a, 127.0.0.1"), (Some("*"), None, "*")] {
            assert_eq!(files::direct([own, other].map(|v| v.map(Into::into))), all);
        }
    }
}

/// The installed Claude Code against this listener, with a model that only plays a part, in a settings folder of its own
/// (`scripts/claude-code-check.py`). Run it when Claude Code changes:
/// `cargo test -p lenz-agent --lib -- --ignored --nocapture the_installed_claude_code`.
#[test]
#[ignore = "needs Claude Code and Python"]
fn the_installed_claude_code_speaks_with_lenz() {
    let folder = tempfile::tempdir().unwrap();
    let (claude, project) = (folder.path().join("claude"), folder.path().join("shop"));
    for new in [&claude, &project] { std::fs::create_dir(new).unwrap(); }
    let file = project.join("cart.txt");
    std::fs::write(&file, "def total(lines):\n    return sum(l.price for l in lines)\n").unwrap();
    let (tx, events) = mpsc::channel();
    let listener = Listener::open(&Folders { claude: Some(claude.clone()), runtime: folder.path().into() }, Offer::lenz_code(), move |event| { let _ = tx.send(event); }).unwrap();
    listener.project(Some(&project)).unwrap();
    let mut python = std::process::Command::new("python3").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/claude-code-check.py")).arg(folder.path())
        .env_clear().env("PATH", std::env::var_os("PATH").unwrap()).envs(listener.env()).spawn().unwrap();
    let (mut told, mut heard) = (false, Vec::new());
    let end = Instant::now() + Duration::from_secs(90);
    while python.try_wait().unwrap().is_none() {
        if Instant::now() > end { let _ = python.kill(); panic!("too long; heard {heard:?}"); }
        let Ok(event) = events.recv_timeout(Duration::from_millis(100)) else { continue };
        heard.push(format!("{event:?}").split(['(', ' ']).next().unwrap().to_owned());
        match event {
            Event::Connected { id, pid: Some(_), .. } if !told => {
                told = true;
                listener.tell(Some(id), Note::Mentioned { file: file.clone(), lines: Some((0, 1)) });
            }
            Event::Prompt(_, reply) => reply.send("toy: cart.txt has unsaved edits in Lenz".into()),
            Event::Problems(_, reply) => reply.send(if std::fs::read_to_string(&file).unwrap().contains("qty") {
                vec![FileProblems { file: file.clone(), problems: vec![Problem { message: "toy: qty is unknown".into(), error: true, start: (1, 4), end: (1, 9) }] }]
            } else { Vec::new() }),
            Event::Call { tool: "show", given: drawing, reply, .. } => { assert_eq!(drawing["id"], "total"); reply.send(Ok("Shown in Lenz: 1 step in 1 file.".into())); }
            _ => {}
        }
    }
    let report = std::fs::read_to_string(folder.path().join("report.json")).unwrap();
    println!("{report}\n{heard:?}");
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    for said in ["@cart.txt#L1-2", "toy: cart.txt has unsaved edits in Lenz", "toy: qty is unknown", "Shown in Lenz: 1 step in 1 file.", "lenz:lenz-sketch: Shows one function", "lenz:lenz-plan: Shows how code is now", "lenz:lenz-change: Walks the user through a code change", "without repeating them.", "Make one node for each line that runs"] {
        assert!(report["model"].as_str().unwrap().contains(said), "the model did not read: {said}");
    }
    assert!(std::fs::read_to_string(&file).unwrap().contains("l.qty"), "the edit was accepted in the terminal");
    // One end for each finished answer, one for Escape, one for the session.
    assert_eq!(heard.iter().filter(|h| *h == "Rested").count(), 4);
    assert!(heard[heard.len() - 2..].iter().any(|h| h == "Gone"), "{heard:?}");
}

/// Runs the installed pi, with settings of its own and a model that plays a part, against a listening Lenz
/// (`scripts/pi-check.py`). Run it when pi changes: `cargo test -p lenz-agent --lib -- --ignored --nocapture the_installed_pi`.
#[test]
#[ignore = "needs pi and Python"]
fn the_installed_pi_speaks_with_lenz() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("shop");
    std::fs::create_dir(&project).unwrap();
    // The name must not end the paste it comes in.
    let (file, odd) = (project.join("cart.txt"), project.join("a\u{1b}[201~\rb.txt"));
    std::fs::write(&file, "def total(lines):\n    return sum(l.price for l in lines)\n").unwrap();
    let (tx, events) = mpsc::channel();
    let listener = Listener::open(&Folders { claude: None, runtime: folder.path().into() }, Offer::lenz_code(), move |event| { let _ = tx.send(event); }).unwrap();
    let mut python = std::process::Command::new("python3").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/pi-check.py")).arg(folder.path()).arg(listener.extension())
        .env_clear().env("PATH", std::env::var_os("PATH").unwrap()).envs(listener.env()).spawn().unwrap();
    let (mut told, mut heard) = (false, Vec::new());
    let end = Instant::now() + Duration::from_secs(90);
    while python.try_wait().unwrap().is_none() {
        if Instant::now() > end { let _ = python.kill(); panic!("too long; heard {heard:?}"); }
        let Ok(event) = events.recv_timeout(Duration::from_millis(100)) else { continue };
        heard.push(format!("{event:?}").split(['(', ' ']).next().unwrap().to_owned());
        match event {
            Event::Connected { id, agent, pid: Some(_) } if !told => {
                told = true;
                assert_eq!(agent, Agent::Pi);
                listener.tell(None, Note::Selected { file: file.clone(), text: "toy: never sent".into(), start: (0, 4), end: (1, 11) });
                for (file, lines) in [(&odd, None), (&file, Some((0, 1)))] { listener.tell(Some(id), Note::Mentioned { file: file.clone(), lines }); }
            }
            Event::Model { name, provider, local, .. } => assert_eq!((name.as_str(), provider.as_str(), local), ("toy-model", "toy", true)),
            Event::Prompt(_, reply) => reply.send("toy: cart.txt has unsaved edits in Lenz".into()),
            Event::Problems(_, reply) => reply.send({
                let old = Problem { message: "toy: an old problem".into(), error: false, start: (0, 0), end: (0, 1) };
                let new = Problem { message: "toy: qty is unknown".into(), error: true, start: (1, 4), end: (1, 9) };
                let problems = if std::fs::read_to_string(&file).unwrap().contains("qty") { vec![old, new] } else { vec![old] };
                vec![FileProblems { file: file.clone(), problems }]
            }),
            Event::Call { agent: Agent::Pi, tool: "show", given: drawing, reply } => { assert_eq!(drawing["id"], "total"); reply.send(Ok("Shown in Lenz: 1 step in 1 file.".into())); }
            _ => {}
        }
    }
    let report = std::fs::read_to_string(folder.path().join("report.json")).unwrap();
    println!("{report}\n{heard:?}");
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let (model, asked) = (report["model"].as_str().unwrap(), report["asked"].as_str().unwrap());
    for said in ["The user has selected this in Lenz: cart.txt, lines 1-2.", "toy: cart.txt has unsaved edits in Lenz", "line 2: Error: toy: qty is unknown", "Shown in Lenz: 1 step in 1 file.",
        "<name>lenz-sketch</name>", "<name>lenz-plan</name>", "<name>lenz-change</name>", "Make one node for each line that runs"] {
        assert!(model.contains(said), "the model did not read: {said}");
    }
    assert!(!model.contains("toy: never sent") && !model.contains("toy: an old problem"));
    assert!(asked.contains("@cart.txt (lines 1-2) ") && asked.contains("Lenz: cart.txt, lines 1-2"), "{asked}");
    assert!(asked.contains("b.txt") && !asked.contains("\\u001b"), "{asked}");
    assert_eq!(report["elsewhere"], json!([]), "only the model is asked through the proxy");
    assert!(std::fs::read_to_string(&file).unwrap().contains("l.qty"));
    // One end for each finished answer, one for the one stopped with Escape.
    assert_eq!(heard.iter().filter(|h| *h == "Rested").count(), 3, "{heard:?}");
    assert_eq!(heard.last().map(String::as_str), Some("Gone"), "{heard:?}");
}
