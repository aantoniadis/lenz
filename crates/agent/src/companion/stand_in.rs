//! A Claude Code for tests: it finds Lenz by the variables of a terminal, opens the editor connection, sends reports and
//! calls the tool as the installed one does (recorded from Claude Code 2.1.351). Its connection can also be a pi's.
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{Value, json};

pub struct Claude {
    stream: BufReader<TcpStream>,
    port: u16,
    token: String,
    calls: u64,
    /// What Lenz sent that no one asked for, oldest first, until [`Claude::told`] takes it.
    told: Vec<Value>,
}

/// The port and the token a terminal's variables name.
pub fn address(env: &[(OsString, OsString)]) -> Option<(u16, String)> {
    let of = |name: &str| env.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.to_str());
    Some((of("CLAUDE_CODE_SSE_PORT")?.parse().ok()?, of("LENZ_TOKEN")?.to_owned()))
}

/// Sends one HTTP request and reads the answer to its end: the status, the body.
pub fn request(port: u16, head: &str, body: &str) -> io::Result<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    write!(stream, "{head}\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}", body.len())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    Ok((head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), body.to_owned()))
}

impl Claude {
    /// Connects as a `claude` started with these variables does, up to the list of tools.
    pub fn start(env: &[(OsString, OsString)], pid: u32) -> io::Result<Claude> {
        let (port, token) = address(env).ok_or_else(|| io::Error::other("no Lenz in the variables"))?;
        let mut claude = Claude::open(port, &token)?;
        claude.ask("initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": { "roots": { "listChanged": true } }, "clientInfo": { "name": "claude-code", "version": "2.1.351" } }))?;
        claude.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        claude.send(&json!({ "jsonrpc": "2.0", "method": "ide_connected", "params": { "pid": pid } }))?;
        claude.ask("tools/list", json!({}))?;
        Ok(claude)
    }

    /// Only the WebSocket, with nothing said yet.
    pub fn open(port: u16, token: &str) -> io::Result<Claude> { Claude::open_with(port, token, "") }

    /// Connects as Lenz's extension in pi does, with the model it uses and that model's host.
    pub fn start_pi(env: &[(OsString, OsString)], pid: u32, (model, host): (&str, &str)) -> io::Result<Claude> {
        let (port, token) = address(env).ok_or_else(|| io::Error::other("no Lenz in the variables"))?;
        let mut pi = Claude::open_with(port, &token, "X-Lenz-Agent: pi\r\n")?;
        pi.send(&json!({ "jsonrpc": "2.0", "method": "ide_connected", "params": { "pid": pid } }))?;
        pi.model(model, host)?;
        Ok(pi)
    }

    /// Says which model pi uses now.
    pub fn model(&mut self, name: &str, host: &str) -> io::Result<()> {
        self.send(&json!({ "jsonrpc": "2.0", "method": "lenz/model", "params": { "name": name, "provider": "somewhere", "host": host } }))
    }

    fn open_with(port: u16, token: &str, more: &str) -> io::Result<Claude> {
        let mut stream = BufReader::new(TcpStream::connect(("127.0.0.1", port))?);
        stream.get_ref().set_read_timeout(Some(Duration::from_secs(15)))?;
        write!(stream.get_mut(), "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
            Sec-WebSocket-Extensions: permessage-deflate; client_max_window_bits\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Protocol: mcp\r\n\
            X-Claude-Code-Ide-Authorization: {token}\r\n{more}\r\n")?;
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") { if stream.read_line(&mut head)? == 0 { break; } }
        if !head.starts_with("HTTP/1.1 101 ") || !head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=") || head.to_lowercase().contains("extensions") { return Err(io::Error::other(head)); }
        Ok(Claude { stream, port, token: token.to_owned(), calls: 0, told: Vec::new() })
    }

    /// Writes one masked frame.
    pub fn frame(&mut self, first: u8, data: &[u8]) -> io::Result<()> {
        let mask = [7, 99, 200, 41];
        let mut frame = vec![first];
        match data.len() {
            n @ 0..126 => frame.push(0x80 | n as u8),
            n @ 126..65_536 => { frame.push(0x80 | 126); frame.extend((n as u16).to_be_bytes()); }
            n => { frame.push(0x80 | 127); frame.extend((n as u64).to_be_bytes()); }
        }
        frame.extend(mask);
        frame.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        self.stream.get_mut().write_all(&frame)
    }

    pub fn send(&mut self, message: &Value) -> io::Result<()> { self.frame(0x81, message.to_string().as_bytes()) }

    /// The next frame from Lenz: its kind, its data.
    pub fn read(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut head = [0; 2];
        self.stream.read_exact(&mut head)?;
        let length = match head[1] {
            126 => { let mut b = [0; 2]; self.stream.read_exact(&mut b)?; u16::from_be_bytes(b).into() }
            127 => { let mut b = [0; 8]; self.stream.read_exact(&mut b)?; u64::from_be_bytes(b) as usize }
            short => usize::from(short),
        };
        let mut data = vec![0; length];
        self.stream.read_exact(&mut data)?;
        Ok((head[0] & 0x0f, data))
    }

    fn message(&mut self) -> io::Result<Value> {
        loop {
            let (kind, data) = self.read()?;
            if kind == 8 { return Err(io::Error::other("closed by Lenz")); }
            if kind == 1 { return serde_json::from_slice(&data).map_err(io::Error::other); }
        }
    }

    /// Asks on the editor connection and returns the answer whole, an error too.
    pub fn ask(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.calls += 1;
        let id = self.calls;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let message = self.message()?;
            if message["id"] == id { return Ok(message); }
            self.told.push(message);
        }
    }

    pub fn call(&mut self, tool: &str, arguments: Value) -> io::Result<Value> { self.ask("tools/call", json!({ "name": tool, "arguments": arguments })) }

    /// The errors Lenz gives for a file, or for all of them, as Claude Code reads them.
    pub fn problems(&mut self, file: Option<&str>) -> io::Result<Value> {
        let answer = self.call("getDiagnostics", file.map_or(json!({}), |f| json!({ "uri": format!("file://{f}") })))?;
        serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap_or_default()).map_err(io::Error::other)
    }

    /// What Lenz tells Claude next; None when nothing comes within `wait`.
    pub fn told(&mut self, wait: Duration) -> Option<Value> {
        if !self.told.is_empty() { return Some(self.told.remove(0)); }
        let _ = self.stream.get_ref().set_read_timeout(Some(wait));
        let message = self.message().ok();
        let _ = self.stream.get_ref().set_read_timeout(Some(Duration::from_secs(15)));
        message
    }

    /// Sends a report as Claude Code's hooks do, and returns Lenz's answer.
    pub fn report(&self, event: &str, more: Value) -> io::Result<Value> { report(self.port, &self.token, event, more) }

    /// Calls Lenz's tool, and returns the text of the answer and whether it is a refusal.
    pub fn show(&self, arguments: &Value) -> io::Result<(String, bool)> { show(self.port, &self.token, arguments) }

    /// The same for a tool of another app.
    pub fn tool(&self, name: &str, arguments: &Value) -> io::Result<(String, bool)> { tool(self.port, &self.token, name, arguments) }

    /// Where Lenz listens, and its token: to call from another thread.
    pub fn address(&self) -> (u16, String) { (self.port, self.token.clone()) }
}

pub fn report(port: u16, token: &str, event: &str, more: Value) -> io::Result<Value> {
    let mut body = json!({ "session_id": "e860179c", "cwd": "/shop", "permission_mode": "default", "hook_event_name": event });
    if let (Some(body), Value::Object(more)) = (body.as_object_mut(), more) { body.extend(more); }
    let (status, answer) = request(port, &format!("POST /hook HTTP/1.1\r\nAuthorization: Bearer {token}"), &body.to_string())?;
    if status != 200 { return Err(io::Error::other(format!("{status}: {answer}"))); }
    serde_json::from_str(&answer).map_err(io::Error::other)
}

pub fn show(port: u16, token: &str, arguments: &Value) -> io::Result<(String, bool)> { tool(port, token, "show", arguments) }

pub fn tool(port: u16, token: &str, name: &str, arguments: &Value) -> io::Result<(String, bool)> {
    let call = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    let (_, answer) = request(port, &format!("POST /mcp HTTP/1.1\r\nAuthorization: Bearer {token}"), &call.to_string())?;
    let answer: Value = serde_json::from_str(&answer).map_err(io::Error::other)?;
    Ok((answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_owned(), answer["result"]["isError"] == true))
}
