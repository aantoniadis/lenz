//! Lenz's own client for model endpoints: OpenAI-compatible chat APIs (OpenRouter, Ollama, LM Studio, llama.cpp,
//! vLLM) and Anthropic's Messages API. Streaming, tool calls, structured answers when the endpoint has them, usage
//! and cost when it reports them. Blocking: a run calls it on background work, and a call stops waiting as soon as
//! it is cancelled. A key is sent only to the endpoint it belongs to and never appears in an error.
use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::{Agent, Kind, Mode};
use crate::tools::{Cancel, Definition};

/// The Messages API version Lenz speaks.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// The model an Anthropic Agent uses when it names none.
pub const ANTHROPIC_MODEL: &str = "claude-opus-5-5";
/// The most a single reply may write; a question's own limit can lower it.
pub const MAX_REPLY_TOKENS: u64 = 16_000;
/// The longest an error quotes from an endpoint's answer.
const ERROR_CHARS: usize = 400;

/// Base URLs of common OpenAI-compatible endpoints, for the AI Agents dialog.
pub const PRESETS: [(&str, &str); 5] = [
    ("OpenRouter", "https://openrouter.ai/api/v1"),
    ("Ollama", "http://localhost:11434/v1"),
    ("LM Studio", "http://localhost:1234/v1"),
    ("llama.cpp", "http://localhost:8080/v1"),
    ("vLLM", "http://localhost:8000/v1"),
];

/// One message of a conversation, in neither endpoint's own shape.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    System(String),
    User(String),
    /// What the model said: its text, its tool calls and what goes back unchanged: Anthropic's whole content (thinking
    /// included), or another model's thinking under the name it came under ([`keep_thinking`]).
    Assistant { text: String, calls: Vec<ToolCall>, raw: Option<Value> },
    Tool { id: String, content: String, is_error: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// JSON text as the model wrote it, which may not parse.
    pub arguments: String,
}

/// Tokens used, and the cost when the endpoint reports it (in its currency, usually US dollars).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// Input the model read for the first time, written to its cache or not.
    pub input: u64,
    /// Input it read again from its cache, as every turn does with the turns before it: a small part of the price, so
    /// not part of [`Self::total`]. 0 when the endpoint does not say.
    pub cached: u64,
    pub output: u64,
    pub cost: Option<f64>,
}

impl Usage {
    /// The tokens that count against a question's limit: new input and output.
    pub fn total(&self) -> u64 { self.input + self.output }
    pub fn add(&mut self, other: Usage) {
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
        self.cost = match (self.cost, other.cost) { (Some(a), Some(b)) => Some(a + b), (a, b) => a.or(b) };
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    EndTurn,
    ToolUse,
    /// It reached the reply's token limit.
    MaxTokens,
    /// The model declined; the endpoint's reason when it gave one.
    Refusal(String),
    Other(String),
}

/// One reply.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub usage: Usage,
    pub stop: Stop,
    /// What to send back as it was: see [`Message::Assistant`].
    pub raw: Option<Value>,
}

impl Turn {
    /// The reply as the next request's assistant message.
    pub fn message(&self) -> Message { Message::Assistant { text: self.text.clone(), calls: self.calls.clone(), raw: self.raw.clone() } }
}

/// What one request asks for.
pub struct Request<'a> {
    pub messages: &'a [Message],
    pub tools: &'a [Definition],
    pub max_tokens: u64,
    /// Ask for one JSON value matching this schema (named `name`), when the endpoint can constrain its answer.
    pub structured: Option<(&'a str, &'a Value)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    /// The endpoint does not do structured answers; ask again without one.
    NoStructured,
    /// The endpoint answered with an error: its status and what it said.
    Refused(u16),
    /// It could not be reached, or stopped answering.
    Network,
    /// It answered with something this client cannot read.
    Malformed,
    /// A command-line agent could not run: not installed, too old, unsafe to use, or it stopped with an error.
    Program,
    /// A command-line agent did not finish in the time Lenz gives a question.
    Timeout,
}

/// A failed request: its kind and a sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub failure: Failure,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}

fn error(failure: Failure, message: impl Into<String>) -> Error { Error { failure, message: message.into() } }
fn cancelled() -> Error { error(Failure::Cancelled, "Cancelled") }

/// Something that answers requests: an [`Endpoint`], or a test's script.
pub trait Chat: Send + Sync {
    /// `on_text` receives the reply's text as it streams in.
    fn chat(&self, request: &Request<'_>, cancel: &Cancel, on_text: &mut dyn FnMut(&str)) -> Result<Turn, Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol { OpenAi, Anthropic }

/// A model at an endpoint, with the key to use there.
#[derive(Clone)]
pub struct Endpoint {
    protocol: Protocol,
    base: String,
    model: String,
    key: Option<String>,
    /// OpenRouter reports cost when asked to.
    openrouter: bool,
    http: ureq::Agent,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint").field("base", &self.base).field("model", &self.model).field("key", &self.key.as_ref().map(|_| "…")).finish()
    }
}

/// A model an endpoint lists, with its context window when it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub context: Option<u64>,
}

/// What Test found an endpoint can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub models: Vec<Model>,
    /// The Agent's model is among those listed (`None`: the endpoint lists none).
    pub model_listed: Option<bool>,
    pub tools: bool,
    pub structured: bool,
    pub context: Option<u64>,
    /// How the Agent will work: tool calls when it makes them, otherwise guided.
    pub mode: Mode,
}

impl Endpoint {
    /// The endpoint `agent` names, with `key` (read by [`crate::secrets::read`]). `None` for a command-line agent.
    pub fn new(agent: &Agent, key: Option<String>) -> Option<Endpoint> {
        let (protocol, base, model) = match agent.kind {
            Kind::OpenAiCompatible => (Protocol::OpenAi, agent.base_url.clone()?, agent.model.clone()?),
            Kind::Anthropic => (Protocol::Anthropic, agent.base_url.clone().unwrap_or_else(|| crate::config::ANTHROPIC_URL.into()),
                agent.model.clone().unwrap_or_else(|| ANTHROPIC_MODEL.into())),
            Kind::ClaudeCode | Kind::Codex | Kind::Pi => return None,
        };
        let base = base.trim_end_matches('/').to_owned();
        let openrouter = base.contains("openrouter.ai");
        Some(Endpoint { protocol, base, model, key: key.filter(|k| !k.is_empty()), openrouter, http: agent_for_http() })
    }

    pub fn model(&self) -> &str { &self.model }

    fn url(&self, path: &str) -> String {
        match self.protocol { Protocol::OpenAi => format!("{}/{path}", self.base), Protocol::Anthropic => format!("{}/v1/{path}", self.base) }
    }

    fn with_headers<B>(&self, mut request: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        match self.protocol {
            Protocol::OpenAi => {
                if let Some(key) = &self.key { request = request.header("Authorization", &format!("Bearer {key}")); }
                if self.openrouter { request = request.header("X-Title", "Lenz"); }
            }
            Protocol::Anthropic => {
                request = request.header("anthropic-version", ANTHROPIC_VERSION);
                if let Some(key) = &self.key { request = request.header("x-api-key", key); }
            }
        }
        request
    }

    /// The models the endpoint lists.
    pub fn models(&self) -> Result<Vec<Model>, Error> {
        let response = self.with_headers(self.http.get(&self.url("models"))).call().map_err(network)?;
        let (status, body) = (response.status().as_u16(), read_body(response)?);
        if status >= 400 { return Err(http_error(status, &body)); }
        if serde_json::from_str::<Value>(&body).is_err() { return Err(error(Failure::Malformed, "The endpoint's model list is not JSON")); }
        Ok(model_list(&body))
    }

    /// Test: the endpoint answers with this key, lists the model, makes tool calls and structured answers.
    /// Spends a few dozen tokens.
    pub fn probe(&self, cancel: &Cancel) -> Result<Capabilities, Error> {
        let models = match self.models() {
            Ok(models) => models,
            // Some servers list nothing; a refused key or a wrong URL says so here.
            Err(e) if matches!(e.failure, Failure::Refused(404 | 405)) => Vec::new(),
            Err(e) => return Err(e),
        };
        let listed = (!models.is_empty()).then(|| models.iter().any(|m| m.id == self.model));
        let context = models.iter().find(|m| m.id == self.model).and_then(|m| m.context);
        let ping = Definition {
            name: "ping", description: "Answers pong. Call it when asked to.",
            input_schema: json!({ "type": "object", "properties": { "word": { "type": "string" } }, "required": ["word"] }),
        };
        let ask = [Message::User("Call the ping tool with the word \"hello\". Do not write anything else.".into())];
        let request = Request { messages: &ask, tools: std::slice::from_ref(&ping), max_tokens: 2048, structured: None };
        let tools = self.chat(&request, cancel, &mut |_| {})?.calls.iter().any(|c| c.name == "ping");
        let schema = json!({ "type": "object", "properties": { "ok": { "type": "boolean" } }, "required": ["ok"], "additionalProperties": false });
        let ask = [Message::User("Answer with a JSON object whose `ok` is true.".into())];
        let request = Request { messages: &ask, tools: &[], max_tokens: 2048, structured: Some(("check", &schema)) };
        let structured = match self.chat(&request, cancel, &mut |_| {}) {
            Ok(turn) => json_in(&turn.text).is_some_and(|v| v["ok"].is_boolean()),
            Err(e) if e.failure == Failure::Cancelled => return Err(e),
            Err(_) => false,
        };
        Ok(Capabilities { models, model_listed: listed, tools, structured, context, mode: if tools { Mode::Explore } else { Mode::Guided } })
    }

    fn body(&self, request: &Request<'_>) -> Value {
        match self.protocol { Protocol::OpenAi => self.openai_body(request), Protocol::Anthropic => self.anthropic_body(request) }
    }

    fn openai_body(&self, request: &Request<'_>) -> Value {
        let messages: Vec<Value> = request.messages.iter().map(|m| match m {
            Message::System(text) => json!({ "role": "system", "content": text }),
            Message::User(text) => json!({ "role": "user", "content": text }),
            Message::Assistant { text, calls, raw } => {
                let mut message = json!({ "role": "assistant", "content": if text.is_empty() && !calls.is_empty() { Value::Null } else { json!(text) } });
                if !calls.is_empty() {
                    message["tool_calls"] = calls.iter().map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } })).collect();
                }
                for (name, thinking) in raw.iter().filter_map(Value::as_object).flatten() { message[name] = thinking.clone(); }
                message
            }
            Message::Tool { id, content, is_error } => json!({ "role": "tool", "tool_call_id": id, "content": if *is_error { format!("Error: {content}") } else { content.clone() } }),
        }).collect();
        let mut body = json!({ "model": self.model, "messages": messages, "stream": true, "stream_options": { "include_usage": true }, "max_tokens": request.max_tokens });
        if !request.tools.is_empty() {
            body["tools"] = request.tools.iter().map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.input_schema } })).collect();
        }
        if let Some((name, schema)) = request.structured {
            body["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": name, "schema": schema, "strict": false } });
        }
        if self.openrouter { body["usage"] = json!({ "include": true }); }
        body
    }

    fn anthropic_body(&self, request: &Request<'_>) -> Value {
        let mut system = Vec::new();
        let mut messages: Vec<Value> = Vec::new();
        // Consecutive user-side content (tool results, then a note) goes in one message, as the API requires.
        let push_user = |messages: &mut Vec<Value>, block: Value| match messages.last_mut() {
            Some(last) if last["role"] == "user" => if let Some(content) = last["content"].as_array_mut() { content.push(block) },
            _ => messages.push(json!({ "role": "user", "content": [block] })),
        };
        for m in request.messages {
            match m {
                Message::System(text) => system.push(text.clone()),
                Message::User(text) => push_user(&mut messages, json!({ "type": "text", "text": text })),
                Message::Tool { id, content, is_error } => push_user(&mut messages, json!({ "type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error })),
                Message::Assistant { text, calls, raw } => {
                    let content = raw.clone().unwrap_or_else(|| {
                        let mut blocks = Vec::new();
                        if !text.is_empty() { blocks.push(json!({ "type": "text", "text": text })); }
                        for c in calls {
                            blocks.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": serde_json::from_str::<Value>(&c.arguments).unwrap_or_else(|_| json!({})) }));
                        }
                        Value::Array(blocks)
                    });
                    messages.push(json!({ "role": "assistant", "content": content }));
                }
            }
        }
        let mut body = json!({ "model": self.model, "max_tokens": request.max_tokens, "messages": messages, "stream": true, "cache_control": { "type": "ephemeral" } });
        if !system.is_empty() { body["system"] = json!(system.join("\n\n")); }
        if !request.tools.is_empty() {
            body["tools"] = request.tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.input_schema })).collect();
        }
        if let Some((_, schema)) = request.structured {
            body["output_config"] = json!({ "format": { "type": "json_schema", "schema": closed(schema.clone()) } });
        }
        body
    }

    /// Send `body` and read the streamed reply, sending text through `events`; stops at `stop`.
    fn send(&self, body: Value, stop: &AtomicBool, events: &mpsc::Sender<Event>) -> Result<Turn, Error> {
        let path = match self.protocol { Protocol::OpenAi => "chat/completions", Protocol::Anthropic => "messages" };
        let response = self.with_headers(self.http.post(&self.url(path))).header("Content-Type", "application/json")
            .send(body.to_string()).map_err(network)?;
        let status = response.status().as_u16();
        let streamed = response.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/event-stream"));
        if status >= 400 {
            let text = read_body(response)?;
            let mut e = http_error(status, &text);
            if status == 400 && (text.contains("response_format") || text.contains("json_schema") || text.contains("output_config")) { e.failure = Failure::NoStructured; }
            return Err(e);
        }
        let reader = BufReader::new(response.into_body().into_reader());
        if !streamed {
            let mut text = String::new();
            BufReader::new(reader).read_to_string(&mut text).map_err(|e| error(Failure::Network, format!("The endpoint stopped answering: {e}")))?;
            let value: Value = serde_json::from_str(&text).map_err(|_| error(Failure::Malformed, "The endpoint's answer is not JSON"))?;
            return match self.protocol { Protocol::OpenAi => openai_whole(&value), Protocol::Anthropic => anthropic_whole(&value) };
        }
        let mut text = |t: &str| { let _ = events.send(Event::Text(t.to_owned())); };
        match self.protocol {
            Protocol::OpenAi => openai_stream(reader, stop, &mut text),
            Protocol::Anthropic => anthropic_stream(reader, stop, &mut text),
        }
    }
}

enum Event { Text(String), Done(Result<Turn, Error>) }

impl Chat for Endpoint {
    fn chat(&self, request: &Request<'_>, cancel: &Cancel, on_text: &mut dyn FnMut(&str)) -> Result<Turn, Error> {
        if cancel.is_cancelled() { return Err(cancelled()); }
        let body = self.body(request);
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = (self.clone(), stop.clone());
        // The request runs on its own thread so a cancelled run stops waiting at once; the thread ends at its next
        // read (or when the endpoint stops answering), sending nothing more.
        std::thread::Builder::new().name("lenz-agent-http".into()).spawn(move || {
            let (endpoint, stop) = worker;
            let result = endpoint.send(body, &stop, &tx);
            let _ = tx.send(Event::Done(result));
        }).map_err(|e| error(Failure::Network, format!("Lenz could not start the request: {e}")))?;
        loop {
            if cancel.is_cancelled() { stop.store(true, Ordering::Relaxed); return Err(cancelled()); }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Event::Text(text)) => on_text(&text),
                Ok(Event::Done(result)) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(error(Failure::Network, "The request stopped unexpectedly")),
            }
        }
    }
}

/// The models in an OpenAI- or Anthropic-style model list; none when it is not one.
pub fn model_list(body: &str) -> Vec<Model> {
    let Ok(value) = serde_json::from_str::<Value>(body) else { return vec![] };
    value["data"].as_array().into_iter().flatten().filter_map(|m| Some(Model {
        id: m["id"].as_str()?.to_owned(),
        context: m["context_length"].as_u64().or_else(|| m["max_input_tokens"].as_u64()).or_else(|| m["max_model_len"].as_u64()),
    })).collect()
}

/// An HTTP client: the system's certificate store, generous waits for slow local models, errors read as answers.
fn agent_for_http() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    #[expect(deprecated, reason = "ring, which builds without a C toolchain (as Lenz SQL uses it); post-quantum key exchange needs aws-lc-rs")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        // A local model can take minutes over a long prompt before its first token.
        .timeout_per_read(Some(Duration::from_secs(300)))
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider).build())
        .user_agent("Lenz")
        .build()
        .new_agent()
}

fn network(e: ureq::Error) -> Error {
    error(Failure::Network, match e {
        ureq::Error::Timeout(_) => "The endpoint did not answer in time".to_owned(),
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => "Nothing answers at the endpoint's address: is the server running?".to_owned(),
        other => format!("The endpoint could not be reached: {other}"),
    })
}

/// A body, at most 1 MiB of it.
fn read_body(response: ureq::http::Response<ureq::Body>) -> Result<String, Error> {
    let mut text = String::new();
    response.into_body().into_reader().take(1 << 20).read_to_string(&mut text).map_err(|e| error(Failure::Network, format!("The endpoint stopped answering: {e}")))?;
    Ok(text)
}

fn http_error(status: u16, body: &str) -> Error {
    let said: String = serde_json::from_str::<Value>(body).ok()
        .and_then(|v| v["error"]["message"].as_str().or_else(|| v["error"].as_str()).or_else(|| v["message"].as_str()).map(str::to_owned))
        .unwrap_or_else(|| body.trim().to_owned()).chars().take(ERROR_CHARS).collect();
    let what = match status {
        401 | 403 => "The endpoint refused the key",
        404 => "The endpoint does not know this address or model",
        429 => "The endpoint is rate limiting; try again shortly",
        500..=599 => "The endpoint failed",
        _ => "The endpoint refused the request",
    };
    error(Failure::Refused(status), if said.is_empty() { format!("{what} ({status})") } else { format!("{what} ({status}): {said}") })
}

/// Server-sent events from `reader`: each event's name and data, until `on` says stop or the stream ends.
fn sse(reader: impl BufRead, stop: &AtomicBool, mut on: impl FnMut(&str, &str) -> Result<bool, Error>) -> Result<(), Error> {
    let (mut name, mut data) = (String::new(), String::new());
    for line in reader.lines() {
        if stop.load(Ordering::Relaxed) { return Err(cancelled()); }
        let line = line.map_err(|e| error(Failure::Network, format!("The endpoint stopped answering: {e}")))?;
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if !data.is_empty() && !on(&name, &data)? { return Ok(()); }
            name.clear();
            data.clear();
        } else if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() { data.push('\n'); }
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
        } else if let Some(value) = line.strip_prefix("event:") {
            name = value.trim().to_owned();
        }
    }
    if !data.is_empty() { on(&name, &data)?; }
    Ok(())
}

fn malformed() -> Error { error(Failure::Malformed, "The endpoint sent a reply Lenz cannot read") }

fn stop_of(reason: &str) -> Stop {
    match reason {
        "stop" | "end_turn" | "stop_sequence" | "eos" => Stop::EndTurn,
        "tool_calls" | "tool_use" | "function_call" => Stop::ToolUse,
        "length" | "max_tokens" => Stop::MaxTokens,
        "refusal" | "content_filter" => Stop::Refusal(String::new()),
        other => Stop::Other(other.to_owned()),
    }
}

/// An OpenAI-style count: its prompt tokens include the ones read from the cache, which some endpoints do not report.
fn openai_usage(usage: &Value) -> Option<Usage> {
    let cached = usage["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
    usage.is_object().then(|| Usage {
        input: usage["prompt_tokens"].as_u64().unwrap_or(0).saturating_sub(cached), cached,
        output: usage["completion_tokens"].as_u64().unwrap_or(0), cost: usage["cost"].as_f64(),
    })
}

/// Anthropic's count, from its API or Claude Code: new input, cache writes and cache reads apart.
pub(crate) fn anthropic_usage(usage: &Value) -> Usage {
    let count = |field: &str| usage[field].as_u64().unwrap_or(0);
    Usage { input: count("input_tokens") + count("cache_creation_input_tokens"), cached: count("cache_read_input_tokens"), output: count("output_tokens"), cost: None }
}

fn arguments(value: &Value) -> String {
    match value { Value::String(s) => s.clone(), Value::Null => String::new(), other => other.to_string() }
}

/// OpenAI's streamed reply: text deltas, tool calls assembled by index, usage in the last chunk.
fn openai_stream(reader: impl BufRead, stop: &AtomicBool, on_text: &mut dyn FnMut(&str)) -> Result<Turn, Error> {
    let mut turn = Turn { text: String::new(), calls: Vec::new(), usage: Usage::default(), stop: Stop::EndTurn, raw: None };
    let mut reason = None;
    sse(reader, stop, |_, data| {
        if data.trim() == "[DONE]" { return Ok(false); }
        let chunk: Value = serde_json::from_str(data).map_err(|_| malformed())?;
        if let Some(message) = chunk["error"]["message"].as_str().or_else(|| chunk["error"].as_str()) {
            return Err(error(Failure::Refused(500), format!("The endpoint failed: {}", message.chars().take(ERROR_CHARS).collect::<String>())));
        }
        if let Some(usage) = openai_usage(&chunk["usage"]) { turn.usage = usage; }
        let Some(choice) = chunk["choices"].get(0) else { return Ok(true) };
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
            turn.text.push_str(text);
            on_text(text);
        }
        keep_thinking(&mut turn.raw, delta);
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = call["index"].as_u64().map_or(turn.calls.len().saturating_sub(1), |i| i as usize);
            while turn.calls.len() <= index { turn.calls.push(ToolCall { id: String::new(), name: String::new(), arguments: String::new() }); }
            if let Some(slot) = turn.calls.get_mut(index) {
                if let Some(id) = call["id"].as_str() { slot.id = id.to_owned(); }
                if let Some(name) = call["function"]["name"].as_str() { slot.name.push_str(name); }
                slot.arguments.push_str(&arguments(&call["function"]["arguments"]));
            }
        }
        if let Some(r) = choice["finish_reason"].as_str() { reason = Some(r.to_owned()); }
        Ok(true)
    })?;
    turn.stop = reason.as_deref().map_or(Stop::EndTurn, stop_of);
    finish_calls(&mut turn);
    Ok(turn)
}

fn openai_whole(value: &Value) -> Result<Turn, Error> {
    let choice = value["choices"].get(0).ok_or_else(malformed)?;
    let message = &choice["message"];
    let calls = message["tool_calls"].as_array().into_iter().flatten().map(|c| ToolCall {
        id: c["id"].as_str().unwrap_or_default().to_owned(), name: c["function"]["name"].as_str().unwrap_or_default().to_owned(), arguments: arguments(&c["function"]["arguments"]),
    }).collect();
    let mut turn = Turn {
        text: message["content"].as_str().unwrap_or_default().to_owned(), calls, usage: openai_usage(&value["usage"]).unwrap_or_default(),
        stop: choice["finish_reason"].as_str().map_or(Stop::EndTurn, stop_of), raw: None,
    };
    keep_thinking(&mut turn.raw, message);
    finish_calls(&mut turn);
    Ok(turn)
}

/// Adds the thinking in `message`, a whole one or a stream's next piece, to what goes back with the next request. Without
/// it a model forgets every turn why it looked something up, and DeepSeek refuses a request with tools.
/// shortcut: plain text only; OpenRouter's `reasoning_details` (signed or encrypted) when its Claude or GPT models need it.
fn keep_thinking(raw: &mut Option<Value>, message: &Value) {
    let Some((name, text)) = ["reasoning_content", "reasoning"].into_iter().find_map(|name| Some((name, message[name].as_str().filter(|t| !t.is_empty())?))) else { return };
    let kept = raw.as_ref().and_then(|r| r[name].as_str()).unwrap_or_default();
    *raw = Some(json!({ name: format!("{kept}{text}") }));
}

/// Gives calls without an id one, and recovers calls a model wrote as text (`<tool_call>{…}</tool_call>`, or the
/// whole reply as `{"name": …, "arguments": …}`), which many local models do.
fn finish_calls(turn: &mut Turn) {
    turn.calls.retain(|c| !c.name.is_empty());
    if turn.calls.is_empty() { turn.calls = written_calls(&turn.text); }
    if !turn.calls.is_empty() && turn.stop == Stop::EndTurn { turn.stop = Stop::ToolUse; }
    for (n, call) in turn.calls.iter_mut().enumerate() {
        if call.id.is_empty() { call.id = format!("call_{n}"); }
    }
}

fn written_calls(text: &str) -> Vec<ToolCall> {
    let parse = |json: &str| -> Option<ToolCall> {
        let v: Value = serde_json::from_str(json.trim()).ok()?;
        let name = v["name"].as_str().or_else(|| v["function"]["name"].as_str())?.to_owned();
        let args = [&v["arguments"], &v["parameters"], &v["function"]["arguments"]].into_iter().find(|a| !a.is_null()).map_or_else(|| "{}".into(), arguments);
        Some(ToolCall { id: String::new(), name, arguments: args })
    };
    let tagged: Vec<ToolCall> = text.split("<tool_call>").skip(1).filter_map(|part| parse(part.split("</tool_call>").next().unwrap_or(part))).collect();
    if !tagged.is_empty() { return tagged; }
    let trimmed = text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```");
    parse(trimmed).into_iter().collect()
}

/// Anthropic's streamed reply: content blocks assembled by index (thinking kept as sent), usage from the start and
/// the end of the message.
fn anthropic_stream(reader: impl BufRead, stop: &AtomicBool, on_text: &mut dyn FnMut(&str)) -> Result<Turn, Error> {
    let mut blocks: Vec<Value> = Vec::new();
    let mut inputs: Vec<String> = Vec::new();
    let mut usage = Usage::default();
    let mut reason = None;
    let mut text = String::new();
    sse(reader, stop, |_, data| {
        let event: Value = serde_json::from_str(data).map_err(|_| malformed())?;
        let index = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                usage = anthropic_usage(&event["message"]["usage"]);
            }
            "content_block_start" => {
                while blocks.len() <= index { blocks.push(Value::Null); inputs.push(String::new()); }
                if let Some(slot) = blocks.get_mut(index) { *slot = event["content_block"].clone(); }
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                let Some(block) = blocks.get_mut(index) else { return Err(malformed()) };
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        let t = delta["text"].as_str().unwrap_or_default();
                        text.push_str(t);
                        on_text(t);
                        block["text"] = json!(format!("{}{t}", block["text"].as_str().unwrap_or_default()));
                    }
                    "thinking_delta" => block["thinking"] = json!(format!("{}{}", block["thinking"].as_str().unwrap_or_default(), delta["thinking"].as_str().unwrap_or_default())),
                    "signature_delta" => block["signature"] = delta["signature"].clone(),
                    "input_json_delta" => if let Some(input) = inputs.get_mut(index) { input.push_str(delta["partial_json"].as_str().unwrap_or_default()) },
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(r) = event["delta"]["stop_reason"].as_str() { reason = Some(r.to_owned()); }
                if let Some(out) = event["usage"]["output_tokens"].as_u64() { usage.output = out; }
            }
            "message_stop" => return Ok(false),
            "error" => return Err(error(Failure::Refused(500), format!("The endpoint failed: {}", event["error"]["message"].as_str().unwrap_or("unknown error")))),
            _ => {}
        }
        Ok(true)
    })?;
    let mut calls = Vec::new();
    for (block, input) in blocks.iter_mut().zip(&inputs) {
        if block["type"] == "tool_use" {
            let parsed = if input.trim().is_empty() { Some(json!({})) } else { serde_json::from_str::<Value>(input).ok() };
            block["input"] = parsed.clone().unwrap_or_else(|| json!({}));
            calls.push(ToolCall { id: block["id"].as_str().unwrap_or_default().to_owned(), name: block["name"].as_str().unwrap_or_default().to_owned(),
                arguments: if parsed.is_some() { block["input"].to_string() } else { input.clone() } });
        }
    }
    blocks.retain(|b| !b.is_null());
    let stop = reason.as_deref().map_or(Stop::EndTurn, stop_of);
    Ok(Turn { text, calls, usage, stop, raw: Some(Value::Array(blocks)) })
}

fn anthropic_whole(value: &Value) -> Result<Turn, Error> {
    let content = value["content"].as_array().ok_or_else(malformed)?;
    let text = content.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    let calls = content.iter().filter(|b| b["type"] == "tool_use").map(|b| ToolCall {
        id: b["id"].as_str().unwrap_or_default().to_owned(), name: b["name"].as_str().unwrap_or_default().to_owned(), arguments: b["input"].to_string(),
    }).collect();
    let usage = anthropic_usage(&value["usage"]);
    Ok(Turn { text, calls, usage, stop: value["stop_reason"].as_str().map_or(Stop::EndTurn, stop_of), raw: Some(value["content"].clone()) })
}

/// The schema with every object closed (`additionalProperties: false`), as Anthropic's structured outputs need.
fn closed(mut schema: Value) -> Value {
    if let Value::Object(map) = &mut schema {
        if map.get("type").and_then(Value::as_str) == Some("object") { map.insert("additionalProperties".into(), Value::Bool(false)); }
        for value in map.values_mut() { *value = closed(value.take()); }
    } else if let Value::Array(items) = &mut schema {
        for item in items { *item = closed(item.take()); }
    }
    schema
}

/// The JSON value a reply holds: all of it, inside a code fence, or from its first `{` to its last `}`.
pub fn json_in(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    let fenced = trimmed.strip_prefix("```json").or_else(|| trimmed.strip_prefix("```")).and_then(|t| t.rsplit_once("```")).map(|(inside, _)| inside);
    let braces = trimmed.find('{').zip(trimmed.rfind('}')).and_then(|(a, b)| trimmed.get(a..=b));
    [Some(trimmed), fenced, braces].into_iter().flatten().find_map(|t| serde_json::from_str::<Value>(t.trim()).ok().filter(Value::is_object))
}

#[cfg(test)]
pub(crate) mod tests;
