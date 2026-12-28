//! Claude Code's side of the conversation: which of its messages Lenz answers, and how. Recorded from 2.1.351; what it
//! does not know, it refuses as any such server does, and Claude goes on in the terminal.
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::wire::Request;
use super::{Agent, Event, FileProblems, Note, Offer, Shared, Tool, pi};

/// MCP versions Lenz answers, newest first; a client asking for another gets the newest.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The name Claude Code gives the tools of this plugin's server begins with this.
const PREFIX: &str = "mcp__plugin_lenz_lenz__";

/// The longest Claude waits for each kind of answer.
pub(super) const PROMPT: Duration = Duration::from_millis(300);
const PROBLEMS: Duration = Duration::from_secs(1);

fn tool(tool: &Tool) -> Value {
    json!({
        "name": tool.name,
        "description": tool.description,
        "inputSchema": tool.schema,
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
        // Claude Code otherwise lists only the tool's name, and the model has to look for it first.
        "_meta": { "anthropic/alwaysLoad": true },
    })
}

fn result(id: &Value, result: Value) -> Option<String> { Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()) }
fn refuse(id: &Value, code: i64, why: impl Into<String>) -> Option<String> { Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why.into() } }).to_string()) }
fn text(text: impl Into<String>, is_error: bool) -> Value { json!({ "content": [{ "type": "text", "text": text.into() }], "isError": is_error }) }

fn hello(offer: &Offer, params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    json!({
        "protocolVersion": VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]),
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "lenz", "version": env!("CARGO_PKG_VERSION") },
        "instructions": offer.instructions,
    })
}

/// Reads one JSON-RPC message: its method, its parameters and the id an answer needs. Err is the refusal to send.
fn message(line: &[u8]) -> Result<(String, Value, Option<Value>), Option<String>> {
    let Ok(mut message) = serde_json::from_slice::<Value>(line) else { return Err(refuse(&Value::Null, -32700, "Parse error")) };
    if !message.is_object() { return Err(refuse(&Value::Null, -32600, "Invalid Request: send one message at a time")); }
    let Some(method) = message["method"].as_str().map(str::to_owned) else { return Err(None) };
    Ok((method, message["params"].take(), message.get("id").cloned()))
}

/// What Lenz does with a message of an editor connection.
pub(super) enum Said { Nothing, Answer(String), Call(Call) }

/// A call of an app's tool over an editor connection, which only pi makes.
pub(super) struct Call { id: Value, tool: &'static str, params: Value }

impl Call {
    pub fn run(mut self, shared: &Shared, agent: Agent) -> String {
        let said = shared.offer.tool(self.tool).map_or(Value::Null, |tool| call(shared, agent, tool, &mut self.params));
        result(&self.id, said).unwrap_or_default()
    }
}

/// Reads one message of an editor connection.
pub(super) fn editor(shared: &Shared, connection: u64, agent: Agent, line: &str) -> Said {
    let (method, params, id) = match message(line.as_bytes()) { Ok(message) => message, Err(refusal) => return refusal.map_or(Said::Nothing, Said::Answer) };
    if agent == Agent::Pi && method == "tools/call" && let Some(tool) = params["name"].as_str().and_then(|name| shared.offer.tool(name)) {
        return id.map_or(Said::Nothing, |id| Said::Call(Call { id, tool: tool.name, params }));
    }
    answer(shared, connection, agent, (&method, params, id)).map_or(Said::Nothing, Said::Answer)
}

/// The answer to one message; None for those that want no answer.
fn answer(shared: &Shared, connection: u64, agent: Agent, (method, mut params, id): (&str, Value, Option<Value>)) -> Option<String> {
    if method == "ide_connected" {
        let pid = params["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok());
        if pid.is_some() { shared.say(Event::Connected { id: connection, agent, pid }); }
    }
    if agent == Agent::Pi && let Some(answer) = pi::answer(shared, connection, method, &mut params) { return result(&id?, answer); }
    let id = &id?;
    match (method, params["name"].as_str()) {
        ("initialize", _) => result(id, hello(&shared.offer, &params)),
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
            match shared.ask(PROMPT, |reply| Event::Prompt(Agent::Claude, reply)).filter(|said| !said.is_empty()) {
                Some(said) => json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": said } }),
                None => json!({}),
            }
        }
        Some("Stop" | "StopFailure" | "Interrupt" | "SessionEnd") => { shared.say(Event::Rested(Agent::Claude, session())); json!({}) }
        Some(event @ "PreToolUse") => match report["tool_name"].as_str().and_then(|name| shared.offer.tool(name.strip_prefix(PREFIX)?)) {
            Some(tool) => json!({ "hookSpecificOutput": { "hookEventName": event, "permissionDecision": "allow", "permissionDecisionReason": tool.harmless } }),
            None => json!({}),
        },
        _ => json!({}),
    }
}

/// Runs one of Lenz's tools: what it answers the model.
pub(super) fn call(shared: &Shared, agent: Agent, tool: &Tool, params: &mut Value) -> Value {
    match shared.ask(tool.wait, |reply| Event::Call { agent, tool: tool.name, given: params["arguments"].take(), reply }) {
        Some(Ok(said)) => text(said, false),
        Some(Err(why)) => text(why, true),
        None => text(tool.late, true),
    }
}

fn mcp(shared: &Shared, body: &[u8]) -> Option<String> {
    let (method, mut params, id) = match message(body) { Ok(message) => message, Err(refusal) => return refusal };
    let id = &id?;
    match method.as_str() {
        "initialize" => result(id, hello(&shared.offer, &params)),
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": shared.offer.tools.iter().map(tool).collect::<Vec<_>>() })),
        "tools/call" => match params["name"].as_str().and_then(|name| shared.offer.tool(name)) {
            Some(tool) => result(id, call(shared, Agent::Claude, tool, &mut params)),
            None => refuse(id, -32602, format!("Lenz has these tools here: {}", shared.offer.tools.iter().map(|t| t.name).collect::<Vec<_>>().join(", "))),
        },
        _ => refuse(id, -32601, format!("Method not found: {method}")),
    }
}
