//! pi's side: the extension Lenz starts it with (`pi.js`), and what that says over the editor connection beyond what Claude
//! Code does there. It has one connection for everything, so its reports name theirs.
use std::net::IpAddr;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Agent, Event, Offer, Shared, Tool, claude};

/// The extension, which finds Lenz by `port` and the token in its terminal's variables, and offers the tools and the
/// skills in the folders `skills`.
pub(super) fn extension(port: u16, offer: &Offer, skills: &[PathBuf]) -> String {
    let tools: Vec<Value> = offer.tools.iter().map(|tool| json!({
        "call": tool.name, "wait": u64::try_from(tool.wait.as_millis()).unwrap_or(u64::MAX).saturating_add(PATIENCE), "tool": {
            "name": Tool::in_pi(tool.name), "label": tool.label, "description": tool.description, "parameters": tool.schema,
            "promptSnippet": tool.snippet, "promptGuidelines": [tool.guideline],
        },
    })).collect();
    let lenz = json!({ "port": port, "skills": skills.iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>(), "tools": tools });
    format!("const LENZ = {lenz};\n{}", include_str!("pi.js"))
}

/// Milliseconds pi waits for a tool's answer beyond what Lenz takes.
const PATIENCE: u64 = 5000;

/// Whether a model's host is this computer. A program here that passes requests on looks the same.
fn local(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The answer to one of pi's own messages; None for those it shares with Claude Code.
pub(super) fn answer(shared: &Shared, connection: u64, method: &str, params: &mut Value) -> Option<Value> {
    match method {
        "lenz/model" => {
            let of = |name: &str| params[name].as_str().unwrap_or_default().to_owned();
            shared.say(Event::Model { id: connection, name: of("name"), provider: of("provider"), local: local(&of("host")) });
            Some(Value::Null)
        }
        "lenz/report" if params["working"] == true => {
            shared.say(Event::Working(Agent::Pi, connection.to_string()));
            Some(json!({ "unsaved": shared.ask(claude::PROMPT, |reply| Event::Prompt(Agent::Pi, reply)).unwrap_or_default() }))
        }
        "lenz/report" => { shared.say(Event::Rested(Agent::Pi, connection.to_string())); Some(Value::Null) }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_this_computer_is_local() {
        for host in ["localhost", "LOCALHOST", "127.0.0.1", "127.8.9.1", "[::1]", "::1"] { assert!(super::local(host), "{host}"); }
        for host in ["", "api.example.com", "localhost.example.com", "127.0.0.1.example.com", "192.168.1.4", "10.0.0.2", "0.0.0.0", "[::]"] { assert!(!super::local(host), "{host}"); }
    }
}
