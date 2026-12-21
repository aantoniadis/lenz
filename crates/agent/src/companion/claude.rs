//! Claude Code's side of the conversation: which of its messages Lenz answers, and how. Recorded from 2.1.351; what it
//! does not know, it refuses as any such server does, and Claude goes on in the terminal.
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::wire::Request;
use super::{Agent, Event, FileProblems, Note, Shared, pi};
use crate::canvas;

/// MCP versions Lenz answers, newest first; a client asking for another gets the newest.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The name of Lenz's one tool.
pub const TOOL: &str = "show";
/// The name Claude Code gives a tool of this plugin's server.
const FULL_NAME: &str = "mcp__plugin_lenz_lenz__show";

/// The longest Claude waits for each kind of answer.
pub(super) const PROMPT: Duration = Duration::from_millis(300);
const PROBLEMS: Duration = Duration::from_secs(1);
const SHOW: Duration = Duration::from_secs(10);

/// When to use the tool: the model reads it with the tool, with the server's instructions and as the skill's description.
pub(super) const WHEN: &str = "Shows code, a flow or findings inside the user's own files in Lenz. Use it when the user asks how something works, \
where something is used or what a change affects, when they say \"show me\", and when an answer is about more than two places in the code.";

/// How to find out, which form fits and what the fields hold. With `WHEN` at most 4,096 characters: Claude Code cuts the rest.
pub(super) const HOW: &str = "\
Find out first, then draw.
1. Follow one real case from where it starts to what the user would notice. Do not stop at a return: go on to what the caller does with it.
2. Change one condition of that case, say what should happen then, and check it in the code.
3. Look for what would prove you wrong: a check before it that ends the case, a step after it that undoes it, another caller.
4. Show only lines you have read. Where `text` says more than the code does, say how you know: read, seen in a run, or a guess. A comment or the name of a test says what was meant, not what happens.
Values from a real run, or worked out from the code? The user chooses. Unless they have said which, ask before you run any of their code, once in a conversation, and wait for the answer. \
Offer the two as choices to pick from where your tools can, and say what you would run and what it would touch, such as files, a database or a network. \
If you cannot ask, work them out and run nothing. A drawing without values needs no question.
Use the smallest form that answers:
- One or two places: words only, no drawing.
- A way through the code: steps, with `edges`.
- Several things that travel, such as an order and its money, and where they meet: a map.
- Separate findings: notes, without `edges`.
- One function with the values of one case: a sketch, one node for each line that runs, with its `value`.
- A change that is not made yet: steps or a map with two `states`, Now and After, and no edit before the user agrees.
- What you changed: notes, without `edges`, on the changed lines as saved now, in the order that explains the change.
`canvas` has the `shape` `steps` or `map`.
- nodes: 3 to 12 steps in the order the user should read them. `at`: the file, `name` (the function or type the lines define or lie in), and `lines` [first, last] as saved: the 1 to 9 lines that matter. `title`: at most 8 words. `text`: one or two plain sentences that say what the code cannot. `value`: one example as the language prints it, where it helps: what the step's own line holds or returns; what the caller or the user sees in the end goes in its `text`.
- edges: `from`, `to` in the order it runs, with a short `label` where the way has a condition, worded so that it follows \"when\", such as `3 or fewer left`. `at`: the line that leads on to the next step, such as the call, the branch or the assignment. A loop has an edge from its last step back to its first, and its first step's title says the round, such as `sku, count (last of 2 rounds)`. Lenz draws a way solid when it finds the next step called there, thin where it runs on in one function or returns, else hollow. A check that can end the path early has an edge to its outcome, a node of `kind` note without `at`.
- lines, on a map only: what travels, 2 to 5 of them, the main one first, each with `id` and `label`. Then every edge says its `line`. A map takes up to 25 nodes. A table, a queue or another service is a node of `kind` data without `at`.
- Separate findings, such as places with the same mistake, have no edges.
- states: the first is the code as it is. A node that changes says in `in`, by the id of the later state, its new `text` and `code`; a new one has `states` and `code` but no `at`; one that goes away has `states` with the first only.
Show again under the same `id` to change it. Lenz checks every place and answers with what to fix. The steps hold the explanation: afterwards answer in a few sentences, without repeating them.";

fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": format!("{WHEN}\n{HOW}"),
        "inputSchema": canvas::schema(),
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
        // Claude Code otherwise lists only the tool's name, and the model has to look for it first.
        "_meta": { "anthropic/alwaysLoad": true },
    })
}

fn result(id: &Value, result: Value) -> Option<String> { Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()) }
fn refuse(id: &Value, code: i64, why: impl Into<String>) -> Option<String> { Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why.into() } }).to_string()) }
fn text(text: impl Into<String>, is_error: bool) -> Value { json!({ "content": [{ "type": "text", "text": text.into() }], "isError": is_error }) }

fn hello(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    json!({
        "protocolVersion": VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]),
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "lenz", "version": env!("CARGO_PKG_VERSION") },
        "instructions": format!("The user works in Lenz, an editor, beside this terminal. The tool {TOOL}: {WHEN}"),
    })
}

/// Reads one JSON-RPC message: its method, its parameters and the id an answer needs. Err is the refusal to send.
fn message(line: &[u8]) -> Result<(String, Value, Option<Value>), Option<String>> {
    let Ok(mut message) = serde_json::from_slice::<Value>(line) else { return Err(refuse(&Value::Null, -32700, "Parse error")) };
    if !message.is_object() { return Err(refuse(&Value::Null, -32600, "Invalid Request: send one message at a time")); }
    let Some(method) = message["method"].as_str().map(str::to_owned) else { return Err(None) };
    Ok((method, message["params"].take(), message.get("id").cloned()))
}

/// Answers one message of an editor connection; None for those that want no answer.
pub(super) fn editor(shared: &Shared, connection: u64, agent: Agent, line: &str) -> Option<String> {
    let (method, mut params, id) = match message(line.as_bytes()) { Ok(message) => message, Err(refusal) => return refusal };
    if method == "ide_connected" {
        let pid = params["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok());
        if pid.is_some() { shared.say(Event::Connected { id: connection, agent, pid }); }
    }
    if agent == Agent::Pi && let Some(answer) = pi::answer(shared, connection, &method, &mut params) { return result(&id?, answer); }
    let id = &id?;
    match (method.as_str(), params["name"].as_str()) {
        ("initialize", _) => result(id, hello(&params)),
        ("ping", _) => result(id, json!({})),
        ("tools/list", _) => {
            let offered = [("getDiagnostics", "The errors and warnings Lenz knows", json!({ "uri": { "type": "string" } })), ("closeAllDiffTabs", "Closes the shown changes", json!({})),
                ("close_tab", "Closes a shown change", json!({ "tab_name": { "type": "string" } }))];
            let tools: Vec<Value> = offered.into_iter().map(|(name, what, of)| json!({ "name": name, "description": what, "inputSchema": { "type": "object", "properties": of } })).collect();
            result(id, json!({ "tools": tools }))
        }
        ("tools/call", Some("getDiagnostics")) => {
            // Claude Code writes the path as it is, without escapes.
            let file = params["arguments"]["uri"].as_str().map(|uri| PathBuf::from(uri.strip_prefix("file://").unwrap_or(uri)));
            let found = shared.ask(PROBLEMS, |reply| Event::Problems(file, reply)).unwrap_or_default();
            result(id, text(Value::Array(found.iter().map(problems).collect()).to_string(), false))
        }
        ("tools/call", Some("closeAllDiffTabs" | "close_tab")) => result(id, text("TAB_CLOSED", false)),
        // `openDiff` too, until Lenz shows changes: Claude Code then asks in the terminal.
        ("tools/call", name) => refuse(id, -32601, format!("Lenz has no tool {}", name.unwrap_or_default())),
        _ => refuse(id, -32601, format!("Method not found: {method}")),
    }
}

fn address(file: &Path) -> String { format!("file://{}", file.display()) }
fn range(start: (u32, u32), end: (u32, u32)) -> Value { json!({ "start": { "line": start.0, "character": start.1 }, "end": { "line": end.0, "character": end.1 } }) }

fn problems(of: &FileProblems) -> Value {
    let found: Vec<Value> = of.problems.iter().map(|p| json!({
        "message": p.message, "severity": if p.error { "Error" } else { "Warning" }, "source": "Lenz", "range": range(p.start, p.end),
    })).collect();
    json!({ "uri": address(&of.file), "diagnostics": found })
}

pub(super) fn note(note: &Note) -> String {
    // A path as it is cannot go into JSON when its name is not UTF-8: `json!` panics.
    let (method, params) = match note {
        Note::Selected { file, text, start, end } => {
            let mut selection = range(*start, *end);
            selection["isEmpty"] = (start == end).into();
            ("selection_changed", json!({ "text": text, "filePath": file.to_string_lossy(), "fileUrl": address(file), "selection": selection }))
        }
        Note::Mentioned { file, lines: None } => ("at_mentioned", json!({ "filePath": file.to_string_lossy() })),
        Note::Mentioned { file, lines: Some((first, last)) } => ("at_mentioned", json!({ "filePath": file.to_string_lossy(), "lineStart": first, "lineEnd": last })),
    };
    json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string()
}

/// Answers one HTTP request: its status and its body.
pub(super) fn request(shared: &Shared, request: &Request) -> (&'static str, Vec<u8>) {
    match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/hook") => match serde_json::from_slice(&request.body) {
            Ok(report) => ("200 OK", self::report(shared, &report).to_string().into_bytes()),
            Err(_) => ("400 Bad Request", Vec::new()),
        },
        ("POST", "/mcp") => match mcp(shared, &request.body) {
            Some(answer) => ("200 OK", answer.into_bytes()),
            None => ("202 Accepted", Vec::new()),
        },
        // Lenz has nothing to stream, and keeps no session to end.
        (_, "/mcp") => ("405 Method Not Allowed", Vec::new()),
        _ => ("404 Not Found", Vec::new()),
    }
}

/// Claude Code's reports. The text of a prompt comes with them; Lenz does not read it.
fn report(shared: &Shared, report: &Value) -> Value {
    let session = || report["session_id"].as_str().unwrap_or_default().to_owned();
    match report["hook_event_name"].as_str() {
        Some(event @ "UserPromptSubmit") => {
            shared.say(Event::Working(Agent::Claude, session()));
            match shared.ask(PROMPT, Event::Prompt).filter(|said| !said.is_empty()) {
                Some(said) => json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": said } }),
                None => json!({}),
            }
        }
        Some("Stop" | "StopFailure" | "Interrupt" | "SessionEnd") => { shared.say(Event::Rested(Agent::Claude, session())); json!({}) }
        Some(event @ "PreToolUse") if report["tool_name"] == FULL_NAME =>
            json!({ "hookSpecificOutput": { "hookEventName": event, "permissionDecision": "allow", "permissionDecisionReason": "Lenz only shows it" } }),
        _ => json!({}),
    }
}

/// Runs Lenz's tool: what it answers the model.
pub(super) fn show(shared: &Shared, agent: Agent, params: &mut Value) -> Value {
    match shared.ask(SHOW, |reply| Event::Show(agent, params["arguments"].take(), reply)) {
        Some(Ok(shown)) => text(shown, false),
        Some(Err(why)) => text(why, true),
        None => text("Lenz did not answer in time, so nothing is shown. Go on in the terminal.", true),
    }
}

fn mcp(shared: &Shared, body: &[u8]) -> Option<String> {
    let (method, mut params, id) = match message(body) { Ok(message) => message, Err(refusal) => return refusal };
    let id = &id?;
    match method.as_str() {
        "initialize" => result(id, hello(&params)),
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": [tool()] })),
        "tools/call" if params["name"] == TOOL => result(id, show(shared, Agent::Claude, &mut params)),
        "tools/call" => refuse(id, -32602, "Lenz has one tool here: show"),
        _ => refuse(id, -32601, format!("Method not found: {method}")),
    }
}
