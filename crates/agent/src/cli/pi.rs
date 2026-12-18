//! Pi (`pi --mode rpc`): its flags, its events, and the names of its models. Lenz's tools reach it through an extension
//! of Lenz's own (`lenz.mjs`) and not through pi's MCP support, which cuts long results and which the user's setup may
//! replace.
use serde_json::Value;

use super::{Seen, number, said};
use crate::endpoint::Usage;
use crate::run::Progress;

/// The extension, written beside the bridge file it reads.
pub(super) const EXTENSION: &str = include_str!("lenz.mjs");

/// No session file, nothing from the project (settings, extensions, context files), and only Lenz's tools. The
/// user's own extensions stay: pi gets its models from them.
pub(super) const ARGS: [&str; 12] = ["--mode", "rpc", "--no-session", "--offline", "--no-approve", "--no-context-files", "--no-skills", "--no-prompt-templates",
    "--no-themes", "--no-mcp", "--tools", "lenz_*"];

/// What lists the models an Agent may name, found as [`ARGS`] finds them.
pub(crate) const LIST: [&str; 3] = ["--offline", "--no-approve", "--list-models"];

/// `provider/model` without the thinking level a model setting may end in (`ollama/qwen3:8b:low`).
pub(crate) fn model(setting: &str) -> &str {
    match setting.rsplit_once(':') {
        Some((model, "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")) => model,
        _ => setting,
    }
}

/// Whether `setting` names a provider and a model: pi would pick the best match for anything less.
pub(crate) fn names_a_model(setting: &str) -> bool {
    setting.split_once('/').is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty())
}

/// The models of `--list-models`' table, as an Agent names them.
pub(crate) fn models(printed: &str) -> Vec<String> {
    printed.lines().skip(1).filter_map(|line| {
        let mut columns = line.split_whitespace();
        Some(format!("{}/{}", columns.next()?, columns.next()?))
    }).collect()
}

/// `question` as pi's input: one starting with `/` would run as a command of pi or of an extension.
pub(super) fn message(question: &str) -> String {
    if question.trim_start().starts_with('/') { format!("Question: {}", question.trim_start()) } else { question.to_owned() }
}

/// The answer to a dialog one of the user's extensions opened: nobody sees it, and pi waits for it.
pub(super) fn dismissed(event: &Value) -> Option<Value> {
    let dialog = event["type"] == "extension_ui_request" && matches!(event["method"].as_str(), Some("select" | "confirm" | "input" | "editor"));
    dialog.then(|| serde_json::json!({ "type": "extension_ui_response", "id": event["id"], "cancelled": true }))
}

/// One event of pi's RPC stream. Returns why the run is unsafe, when `lenz.mjs` reports a tool other than Lenz's or
/// another model than `chosen`.
pub(super) fn event(event: &Value, chosen: &str, seen: &mut Seen, progress: &mut dyn FnMut(Progress)) -> Option<String> {
    match event["type"].as_str()? {
        "entry_appended" if event["entry"]["customType"] == "lenz" => {
            let report = &event["entry"]["data"];
            let tools: Vec<&str> = report["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let foreign: Vec<&str> = tools.iter().filter(|tool| !tool.starts_with("lenz_")).copied().collect();
            if !foreign.is_empty() { return Some(format!("it offered tools other than Lenz's ({}), so Lenz stopped it", foreign.join(", "))); }
            if tools.is_empty() { return Some("it did not start Lenz's tools".into()); }
            let (runs, chosen) = (report["model"].as_str().unwrap_or("no model"), model(chosen));
            if runs != chosen { return Some(format!("it runs {runs}, not {chosen}, so Lenz stopped it; choose its model in AI Agents")); }
            seen.ready = true;
        }
        "message_end" if event["message"]["role"] == "assistant" => {
            let message = &event["message"];
            let usage = &message["usage"];
            let cost = usage["cost"]["total"].as_f64().filter(|cost| *cost > 0.0);
            let turn = Usage { input: number(&usage["input"]) + number(&usage["cacheWrite"]), cached: number(&usage["cacheRead"]), output: number(&usage["output"]), cost };
            if turn.total() + turn.cached > 0 {
                seen.context = turn.total() + turn.cached;
                seen.messages.insert(format!("message {}", seen.messages.len()), turn);
            }
            // Pi may retry after an error: the last message decides.
            seen.error = (message["stopReason"] == "error").then(|| said(message["errorMessage"].as_str().unwrap_or("the model failed")));
            for block in message["content"].as_array().into_iter().flatten() {
                if block["type"] == "text" && let Some(text) = block["text"].as_str() && !text.trim().is_empty() { progress(Progress::Text(text.to_owned())); }
            }
        }
        "auto_retry_start" => seen.retries += 1,
        "compaction_end" => seen.forgot = true,
        "response" if event["command"] == "prompt" => {
            let refused = if event["success"] == false { event["error"].as_str().unwrap_or("it refused the question") }
                else if event["data"]["disposition"] == "handled" { "one of its extensions took the question" }
                else { return None };
            seen.error = Some(said(refused));
            seen.done = true;
        }
        "agent_settled" => seen.done = true,
        _ => {}
    }
    None
}
