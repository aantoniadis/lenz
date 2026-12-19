use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use super::*;

/// A local server answering `/v1/models` once with `body`; its port.
fn models_server(body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 2) { line.clear(); }
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    });
    port
}

#[test]
fn first_use_offers_what_is_installed_and_keys_in_the_environment_without_reading_them() {
    let program = |name: &str| ["claude", "pi"].contains(&name).then(|| PathBuf::from("/usr/bin").join(name));
    let env = |name: &str| match name { "OPENROUTER_API_KEY" => Some("sk-or-secret".to_owned()), "OPENAI_API_KEY" => Some("  ".to_owned()), _ => None };
    let found = detect(&program, &env, &["claude".to_owned()]);
    let shown: Vec<(&str, &str, &str)> = found.iter().map(|d| (d.label.as_str(), d.agent.id.as_str(), d.detail.as_str())).collect();
    assert_eq!(shown, [
        ("Claude Code", "claude-2", "claude on PATH; it signs in on its own"),
        ("Pi", "pi", "pi on PATH; choose one of its models"),
        ("OpenRouter", "openrouter", "a key in the OPENROUTER_API_KEY environment variable; choose a model"),
    ], "a taken id gets a suffix; an empty variable is not a key");
    assert_eq!(found[2].agent.key, Key::Env("OPENROUTER_API_KEY".into()), "the key stays in the environment");
    assert_eq!(found[2].agent.base_url.as_deref(), Some("https://openrouter.ai/api/v1"));
    assert!(!format!("{found:?}").contains("sk-or-secret"));
    assert!(detect(&|_| None, &|_| None, &[]).is_empty());
}

#[test]
fn local_servers_are_offered_with_their_first_model_and_silent_ports_are_skipped() {
    let ollama = models_server(r#"{"object":"list","data":[{"id":"qwen3:8b"},{"id":"llama3"}]}"#);
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let found = servers_at(&[("Ollama", "ollama", ollama), ("vLLM", "vllm", closed)], &[], &Cancel::default());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].label, "Ollama");
    assert_eq!(found[0].agent.base_url, Some(format!("http://127.0.0.1:{ollama}/v1")));
    assert_eq!(found[0].agent.model.as_deref(), Some("qwen3:8b"));
    assert!(found[0].agent.is_local() && found[0].detail.ends_with("2 model(s)"));
    let cancel = Cancel::default();
    cancel.cancel();
    assert!(servers_at(&[("Ollama", "ollama", ollama)], &[], &cancel).is_empty());
}

#[test]
fn a_failed_test_says_why() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut agent = Agent::new("local", Kind::OpenAiCompatible);
    assert_eq!(test(&agent, None, Path::new("lenz"), &Cancel::default()).unwrap_err(), "Give the endpoint's base URL and model");
    agent.base_url = Some(format!("http://127.0.0.1:{closed}/v1"));
    agent.model = Some("qwen".into());
    assert!(test(&agent, None, Path::new("lenz"), &Cancel::default()).unwrap_err().contains("Nothing answers"));
    let mut cli = Agent::new("claude", Kind::ClaudeCode);
    cli.command = Some("/nonexistent/claude".into());
    assert!(test(&cli, None, Path::new("lenz"), &Cancel::default()).unwrap_err().starts_with("Claude Code: Lenz could not run /nonexistent/claude"));
}

#[cfg(unix)]
#[test]
fn pi_names_its_models() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let mut agent = Agent::new("pi", Kind::Pi);
    let mut script = |text: &str| {
        let path = folder.path().join("pi");
        std::fs::write(&path, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        agent.command = Some(path.to_string_lossy().into_owned());
        models(&agent, None).map(|m| m.into_iter().map(|m| m.id).collect::<Vec<_>>())
    };
    // More than a pipe holds, so a reader that waits for the program to end first would hang.
    let many = "printf 'provider model context\\n'; i=0; while [ $i -lt 4000 ]; do printf 'home model-%s 262.1K 16.4K yes\\n' $i; i=$((i+1)); done";
    let listed = script(many).unwrap();
    assert_eq!((listed.len(), listed[0].as_str()), (4000, "home/model-0"));
    assert_eq!(script("exit 3").unwrap(), Vec::<String>::new());
    agent.command = Some("/nonexistent/pi".into());
    assert!(models(&agent, None).unwrap_err().starts_with("Pi: Lenz could not run /nonexistent/pi"));
}

#[test]
fn models_come_from_the_endpoint() {
    let port = models_server(r#"{"data":[{"id":"a","context_length":8192},{"id":"b"}]}"#);
    let mut agent = Agent::new("local", Kind::OpenAiCompatible);
    assert_eq!(models(&agent, None).unwrap_err(), "Give the endpoint's base URL first");
    agent.base_url = Some(format!("http://127.0.0.1:{port}/v1"));
    assert_eq!(models(&agent, None).unwrap(), [Model { id: "a".into(), context: Some(8192) }, Model { id: "b".into(), context: None }]);
}

#[test]
fn numbers_read_in_thousands() {
    assert_eq!([0, 999, 1000, 200_000, 1_234_567].map(thousands), ["0", "999", "1,000", "200,000", "1,234,567"]);
}
