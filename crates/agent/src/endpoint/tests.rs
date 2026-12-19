use std::collections::HashMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Instant;

use super::*;

/// One scripted answer of the fake server.
enum Answer {
    /// A streamed reply: server-sent events.
    Events(String),
    /// A plain reply with this status and JSON body.
    Json(u16, String),
    /// Headers of a stream that never sends anything more.
    Silent,
}

/// What the fake server received: the request line, headers (lowercase names) and body.
#[derive(Debug, Clone)]
struct Received { line: String, headers: HashMap<String, String>, body: String }

impl Received {
    fn json(&self) -> Value { serde_json::from_str(&self.body).unwrap() }
}

/// A local HTTP server answering each connection with the next scripted answer.
struct Fake { base: String, received: Arc<Mutex<Vec<Received>>> }

fn serve(answers: Vec<Answer>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let received = Arc::new(Mutex::new(Vec::new()));
    let log = received.clone();
    std::thread::spawn(move || {
        for answer in answers {
            let Ok((mut stream, _)) = listener.accept() else { return };
            log.lock().unwrap().push(read_request(&mut stream));
            let head = |status: u16, kind: &str| format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nConnection: close\r\n");
            match answer {
                Answer::Events(events) => { let _ = write!(stream, "{}\r\n{events}", head(200, "text/event-stream")); }
                Answer::Json(status, body) => { let _ = write!(stream, "{}Content-Length: {}\r\n\r\n{body}", head(status, "application/json"), body.len()); }
                Answer::Silent => { let _ = write!(stream, "{}\r\n", head(200, "text/event-stream")); let _ = stream.flush(); std::thread::sleep(Duration::from_secs(3)); }
            }
        }
    });
    Fake { base, received }
}

fn read_request(stream: &mut TcpStream) -> Received {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() { break; }
        if let Some((k, v)) = h.split_once(':') { headers.insert(k.trim().to_lowercase(), v.trim().to_owned()); }
    }
    let length: usize = headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Received { line: line.trim_end().to_owned(), headers, body: String::from_utf8(body).unwrap() }
}

fn events(list: &[&str]) -> String { list.iter().map(|data| format!("data: {data}\n\n")).collect() }
fn named(list: &[(&str, &str)]) -> String { list.iter().map(|(name, data)| format!("event: {name}\ndata: {data}\n\n")).collect() }

fn openai(fake: &Fake) -> Endpoint {
    let agent = Agent { base_url: Some(format!("{}/v1/", fake.base)), model: Some("qwen".into()), ..Agent::new("local", Kind::OpenAiCompatible) };
    Endpoint::new(&agent, Some("sk-secret".into())).unwrap()
}

fn anthropic(fake: &Fake) -> Endpoint {
    let agent = Agent { base_url: Some(fake.base.clone()), ..Agent::new("claude-api", Kind::Anthropic) };
    Endpoint::new(&agent, Some("sk-ant-secret".into())).unwrap()
}

fn read_tool() -> Definition {
    Definition { name: "read", description: "Read lines.", input_schema: json!({ "type": "object", "properties": { "file": { "type": "string" } }, "required": ["file"] }) }
}

fn ask(endpoint: &Endpoint, messages: &[Message], tools: &[Definition]) -> (Result<Turn, Error>, String) {
    let mut streamed = String::new();
    let result = endpoint.chat(&Request { messages, tools, max_tokens: 1000, structured: None }, &Cancel::default(), &mut |t| streamed.push_str(t));
    (result, streamed)
}

#[test]
fn openai_streams_text_tool_calls_split_across_chunks_and_usage() {
    let fake = serve(vec![Answer::Events(events(&[
        r#"{"choices":[{"delta":{"role":"assistant","content":"Let me "}}]}"#,
        r#"{"choices":[{"delta":{"content":"look."}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"read","arguments":"{\"fi"}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"le\": \"a.py\"}"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":120,"prompt_tokens_details":{"cached_tokens":100},"completion_tokens":30,"cost":0.0012}}"#,
        "[DONE]",
    ]))]);
    let endpoint = openai(&fake);
    let messages = [Message::System("Be brief.".into()), Message::User("What is in a.py?".into())];
    let (turn, streamed) = ask(&endpoint, &messages, &[read_tool()]);
    let turn = turn.unwrap();
    assert_eq!(streamed, "Let me look.");
    assert_eq!(turn.text, "Let me look.");
    assert_eq!(turn.calls, vec![ToolCall { id: "call_a".into(), name: "read".into(), arguments: r#"{"file": "a.py"}"#.into() }]);
    assert_eq!(turn.stop, Stop::ToolUse);
    assert_eq!(turn.usage, Usage { input: 20, cached: 100, output: 30, cost: Some(0.0012) });
    let sent = fake.received.lock().unwrap()[0].clone();
    assert_eq!(sent.line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(sent.headers["authorization"], "Bearer sk-secret");
    let body = sent.json();
    assert_eq!((body["model"].as_str(), body["stream"].as_bool(), body["max_tokens"].as_u64()), (Some("qwen"), Some(true), Some(1000)));
    assert_eq!(body["messages"][0], json!({ "role": "system", "content": "Be brief." }));
    assert_eq!(body["tools"][0]["function"]["name"], "read");
    assert!(body.get("usage").is_none(), "only OpenRouter is asked for cost");
    // The reply and a tool result, as the next request sends them.
    let next = [turn.message(), Message::Tool { id: "call_a".into(), content: "print(1)".into(), is_error: false }];
    let body = endpoint.openai_body(&Request { messages: &next, tools: &[], max_tokens: 10, structured: None });
    assert_eq!(body["messages"][0]["tool_calls"][0], json!({ "id": "call_a", "type": "function", "function": { "name": "read", "arguments": "{\"file\": \"a.py\"}" } }));
    assert_eq!(body["messages"][1], json!({ "role": "tool", "tool_call_id": "call_a", "content": "print(1)" }));
}

/// Without its own thinking a model forgets every turn why it looked something up, and DeepSeek refuses the request.
#[test]
fn an_openai_compatible_models_thinking_goes_back_under_the_name_it_came_under() {
    let call = r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#;
    let fake = serve(vec![
        Answer::Events(events(&[r#"{"choices":[{"delta":{"role":"assistant","content":null,"reasoning_content":"The form calls "}}]}"#, r#"{"choices":[{"delta":{"reasoning_content":"the route."}}]}"#, call, "[DONE]"])),
        Answer::Json(200, r#"{"choices":[{"message":{"content":"Hi","reasoning":"Short."},"finish_reason":"stop"}]}"#.into()),
        Answer::Events(events(&[r#"{"choices":[{"delta":{"content":"Hi","reasoning_content":""}}]}"#, "[DONE]"])),
    ]);
    let endpoint = openai(&fake);
    let sent_back = || {
        let (turn, streamed) = ask(&endpoint, &[Message::User("q".into())], &[read_tool()]);
        let body = endpoint.openai_body(&Request { messages: &[turn.unwrap().message()], tools: &[], max_tokens: 10, structured: None });
        (body["messages"][0].clone(), streamed)
    };
    let (message, streamed) = sent_back();
    assert_eq!((message["reasoning_content"].as_str(), message["tool_calls"][0]["id"].as_str()), (Some("The form calls the route."), Some("call_a")));
    assert_eq!(streamed, "", "thinking is not the answer's text");
    assert_eq!(sent_back().0, json!({ "role": "assistant", "content": "Hi", "reasoning": "Short." }));
    assert_eq!(sent_back().0, json!({ "role": "assistant", "content": "Hi" }), "a model that does not think is sent no such field");
}

#[test]
fn anthropic_keeps_thinking_as_sent_and_assembles_tool_input() {
    let fake = serve(vec![Answer::Events(named(&[
        ("message_start", r#"{"type":"message_start","message":{"usage":{"input_tokens":50,"cache_creation_input_tokens":200,"cache_read_input_tokens":1000,"output_tokens":1}}}"#),
        ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Read it."}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig=="}}"#),
        ("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
        ("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Reading."}}"#),
        ("content_block_start", r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"read","input":{}}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"file\":"}}"#),
        ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":" \"a.py\"}"}}"#),
        ("ping", r#"{"type":"ping"}"#),
        ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":42}}"#),
        ("message_stop", r#"{"type":"message_stop"}"#),
    ]))]);
    let endpoint = anthropic(&fake);
    assert_eq!(endpoint.model(), ANTHROPIC_MODEL);
    let messages = [Message::System("Be brief.".into()), Message::User("What is in a.py?".into())];
    let (turn, streamed) = ask(&endpoint, &messages, &[read_tool()]);
    let turn = turn.unwrap();
    assert_eq!((streamed.as_str(), turn.stop.clone()), ("Reading.", Stop::ToolUse));
    assert_eq!(turn.usage, Usage { input: 250, cached: 1000, output: 42, cost: None });
    assert_eq!(turn.calls, vec![ToolCall { id: "toolu_1".into(), name: "read".into(), arguments: r#"{"file":"a.py"}"#.into() }]);
    let raw = turn.raw.clone().unwrap();
    assert_eq!(raw[0], json!({ "type": "thinking", "thinking": "Read it.", "signature": "sig==" }));
    assert_eq!(raw[2]["input"], json!({ "file": "a.py" }));
    let sent = fake.received.lock().unwrap()[0].clone();
    assert_eq!(sent.line, "POST /v1/messages HTTP/1.1");
    assert_eq!((sent.headers["x-api-key"].as_str(), sent.headers["anthropic-version"].as_str()), ("sk-ant-secret", ANTHROPIC_VERSION));
    assert!(!sent.headers.contains_key("authorization"));
    let body = sent.json();
    assert_eq!(body["system"], "Be brief.");
    assert_eq!(body["model"], ANTHROPIC_MODEL);
    assert_eq!(body["tools"][0]["input_schema"]["required"][0], "file");
    for field in ["temperature", "top_p", "top_k", "thinking", "tool_choice"] { assert!(body.get(field).is_none(), "{field}"); }
    // The reply goes back exactly as received; tool results and a note share one user message.
    let next = [Message::User("q".into()), turn.message(), Message::Tool { id: "toolu_1".into(), content: "print(1)".into(), is_error: false }, Message::User("Now submit.".into())];
    let body = endpoint.anthropic_body(&Request { messages: &next, tools: &[], max_tokens: 10, structured: None });
    assert_eq!(body["messages"][1], json!({ "role": "assistant", "content": raw }));
    assert_eq!(body["messages"][2]["content"], json!([
        { "type": "tool_result", "tool_use_id": "toolu_1", "content": "print(1)", "is_error": false },
        { "type": "text", "text": "Now submit." },
    ]));
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
}

#[test]
fn errors_say_what_happened_and_never_quote_the_key() {
    let fake = serve(vec![
        Answer::Json(401, r#"{"error":{"message":"Incorrect API key provided"}}"#.into()),
        Answer::Json(400, r#"{"error":{"message":"response_format json_schema is not supported"}}"#.into()),
        Answer::Json(404, r#"{"error":{"message":"model qwen not found"}}"#.into()),
        Answer::Events(events(&[r#"{"error":{"message":"overloaded"}}"#])),
    ]);
    let endpoint = openai(&fake);
    let messages = [Message::User("hi".into())];
    let (e, _) = ask(&endpoint, &messages, &[]);
    let e = e.unwrap_err();
    assert_eq!(e.failure, Failure::Refused(401));
    assert_eq!(e.message, "The endpoint refused the key (401): Incorrect API key provided");
    let schema = json!({ "type": "object" });
    let e = endpoint.chat(&Request { messages: &messages, tools: &[], max_tokens: 10, structured: Some(("x", &schema)) }, &Cancel::default(), &mut |_| {}).unwrap_err();
    assert_eq!(e.failure, Failure::NoStructured);
    assert!(ask(&endpoint, &messages, &[]).0.unwrap_err().message.contains("does not know this address or model (404): model qwen not found"));
    assert_eq!(ask(&endpoint, &messages, &[]).0.unwrap_err().message, "The endpoint failed: overloaded");
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", closed.local_addr().unwrap());
    drop(closed);
    let agent = Agent { base_url: Some(base), model: Some("m".into()), ..Agent::new("x", Kind::OpenAiCompatible) };
    let e = ask(&Endpoint::new(&agent, Some("sk-secret".into())).unwrap(), &messages, &[]).0.unwrap_err();
    assert_eq!(e.failure, Failure::Network);
    assert!(!e.message.contains("sk-secret") && !format!("{:?}", Endpoint::new(&agent, Some("sk-secret".into()))).contains("sk-secret"));
}

#[test]
fn a_whole_reply_and_tool_calls_written_as_text_are_read_too() {
    let fake = serve(vec![
        Answer::Json(200, r#"{"choices":[{"message":{"content":"Hi","tool_calls":[{"id":"x","function":{"name":"read","arguments":{"file":"a.py"}}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":5,"completion_tokens":2}}"#.into()),
        Answer::Events(events(&[r#"{"choices":[{"delta":{"content":"<tool_call>{\"name\": \"read\", \"arguments\": {\"file\": \"b.py\"}}</tool_call>"},"finish_reason":"stop"}]}"#, "[DONE]"])),
    ]);
    let endpoint = openai(&fake);
    let messages = [Message::User("hi".into())];
    let turn = ask(&endpoint, &messages, &[read_tool()]).0.unwrap();
    assert_eq!((turn.text.as_str(), turn.calls[0].arguments.as_str(), turn.usage.total()), ("Hi", r#"{"file":"a.py"}"#, 7));
    let turn = ask(&endpoint, &messages, &[read_tool()]).0.unwrap();
    assert_eq!(turn.calls, vec![ToolCall { id: "call_0".into(), name: "read".into(), arguments: r#"{"file":"b.py"}"#.into() }]);
    assert_eq!(turn.stop, Stop::ToolUse);
}

#[test]
fn cancelling_stops_waiting_at_once() {
    let fake = serve(vec![Answer::Silent]);
    let endpoint = openai(&fake);
    let cancel = Cancel::default();
    let later = cancel.clone();
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(200)); later.cancel(); });
    let started = Instant::now();
    let messages = [Message::User("hi".into())];
    let e = endpoint.chat(&Request { messages: &messages, tools: &[], max_tokens: 10, structured: None }, &cancel, &mut |_| {}).unwrap_err();
    assert_eq!(e.failure, Failure::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
}

#[test]
fn test_lists_models_and_finds_tool_calls_and_structured_answers() {
    let fake = serve(vec![
        Answer::Json(200, r#"{"data":[{"id":"other"},{"id":"qwen","context_length":32768}]}"#.into()),
        Answer::Events(events(&[r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"p","function":{"name":"ping","arguments":"{\"word\":\"hello\"}"}}]},"finish_reason":"tool_calls"}]}"#, "[DONE]"])),
        Answer::Json(400, r#"{"error":{"message":"response_format is not supported"}}"#.into()),
    ]);
    let found = openai(&fake).probe(&Cancel::default()).unwrap();
    assert_eq!(found.models.len(), 2);
    assert_eq!((found.model_listed, found.context, found.tools, found.structured, found.mode), (Some(true), Some(32768), true, false, Mode::Explore));
    let received = fake.received.lock().unwrap();
    assert_eq!(received[0].line, "GET /v1/models HTTP/1.1");
    assert!(received[2].json()["response_format"]["json_schema"]["schema"].is_object());
}

#[test]
fn openrouter_is_asked_for_cost_and_anthropic_structured_schemas_are_closed() {
    let agent = Agent { base_url: Some("https://openrouter.ai/api/v1".into()), model: Some("m".into()), ..Agent::new("or", Kind::OpenAiCompatible) };
    let endpoint = Endpoint::new(&agent, None).unwrap();
    let body = endpoint.openai_body(&Request { messages: &[], tools: &[], max_tokens: 1, structured: None });
    assert_eq!(body["usage"], json!({ "include": true }));
    assert_eq!(closed(json!({ "type": "object", "properties": { "a": { "type": "array", "items": { "type": "object" } } } })),
        json!({ "type": "object", "additionalProperties": false, "properties": { "a": { "type": "array", "items": { "type": "object", "additionalProperties": false } } } }));
    assert_eq!(json_in("Sure:\n```json\n{\"a\": 1}\n```"), Some(json!({ "a": 1 })));
    assert_eq!(json_in("no json"), None);
    assert!(Endpoint::new(&Agent::new("c", Kind::ClaudeCode), None).is_none());
}
