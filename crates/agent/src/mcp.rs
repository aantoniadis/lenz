//! Lenz's tools for a command-line agent, over MCP. The agent's CLI starts `lenz-code mcp <file>` as a stdio MCP
//! server; that process ([`relay`]) connects back to the Lenz that started the run over loopback and presents the
//! run's token, read from `<file>`: a file only this user can read, removed once the agent is connected or the run
//! ends ([`Bridge`]). Lenz answers MCP itself ([`handle`]), against the [`Toolbox`] of the question being asked, so the
//! relay only copies lines and no other process can call the tools.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::tools::{self, Cancel, Toolbox};

/// MCP versions Lenz answers, newest first; a client asking for another gets the newest.
pub(crate) const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Time a new connection has to present the token.
const TOKEN_WAIT: Duration = Duration::from_secs(5);
/// The longest message Lenz reads from an agent; a submission is far smaller.
const MAX_LINE: u64 = 8 * 1024 * 1024;
/// How often the accept loop looks for its stop flag.
const ACCEPT_POLL: Duration = Duration::from_millis(25);

/// What arrives from the agent's MCP connections.
#[derive(Debug)]
pub enum Inbound {
    /// An authenticated connection: its number and where replies go.
    Connected(u64, TcpStream),
    /// One JSON-RPC message.
    Line(u64, String),
    Gone(u64),
}

/// One run's listener on loopback, its token, and the private file the relay reads them from.
pub struct Bridge {
    /// None once it takes no more connections.
    listener: Option<TcpListener>,
    token: Arc<str>,
    folder: PathBuf,
    file: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Bridge {
    /// Listens on a free loopback port and writes `address` and the token to a new file in a new folder only this
    /// user can open.
    pub fn open() -> io::Result<Bridge> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let token = random_hex(32)?;
        let folder = std::env::temp_dir().join(format!("lenz-mcp-{}", random_hex(8)?));
        private_folder(&folder)?;
        let file = folder.join("bridge");
        let written = private_file(&file).and_then(|mut f| writeln!(f, "{}\n{token}", listener.local_addr()?));
        if let Err(e) = written {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(e);
        }
        Ok(Bridge { listener: Some(listener), token: token.into(), folder, file, stop: Arc::new(AtomicBool::new(false)) })
    }

    /// The file `lenz-code mcp` is given.
    pub fn file(&self) -> &Path { &self.file }

    /// Accepts connections on a thread until [`Bridge::shut`]; each one that presents the token gets a reader
    /// thread sending its messages to `events`, wrapped by `wrap`.
    pub fn serve<E: Send + 'static>(&self, events: mpsc::Sender<E>, wrap: fn(Inbound) -> E) -> io::Result<()> {
        let Some(listener) = &self.listener else { return Ok(()) };
        let listener = listener.try_clone()?;
        listener.set_nonblocking(true)?;
        let (token, stop) = (self.token.clone(), self.stop.clone());
        let ids = Arc::new(AtomicU64::new(0));
        thread::Builder::new().name("lenz-mcp-accept".into()).spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (token, events, id) = (token.clone(), events.clone(), ids.fetch_add(1, Ordering::Relaxed));
                        let _ = thread::Builder::new().name("lenz-mcp-read".into()).spawn(move || read_connection(stream, &token, id, &events, wrap));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
                    Err(_) => thread::sleep(ACCEPT_POLL),
                }
            }
        })?;
        Ok(())
    }

    /// Takes no more connections and removes the token's file. The open ones go on. A folder that holds more stays
    /// until the bridge is dropped: pi runs in it.
    pub fn shut(&mut self) {
        if self.listener.take().is_none() { return; }
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_dir(&self.folder);
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.shut();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn read_connection<E>(stream: TcpStream, token: &str, id: u64, events: &mpsc::Sender<E>, wrap: fn(Inbound) -> E) {
    let Ok(writer) = stream.try_clone() else { return };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(TOKEN_WAIT));
    let mut reader = BufReader::new(stream);
    let mut presented = String::new();
    if reader.by_ref().take(256).read_line(&mut presented).is_err() || !same(presented.trim_end().as_bytes(), token.as_bytes()) { return; }
    let _ = reader.get_ref().set_read_timeout(None);
    let _ = writer.set_nodelay(true);
    if events.send(wrap(Inbound::Connected(id, writer))).is_err() { return; }
    loop {
        let mut line = String::new();
        match reader.by_ref().take(MAX_LINE).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if !line.ends_with('\n') && line.len() as u64 >= MAX_LINE => break,
            Ok(_) => {
                let line = line.trim_end();
                if !line.is_empty() && events.send(wrap(Inbound::Line(id, line.to_owned()))).is_err() { return; }
            }
        }
    }
    let _ = events.send(wrap(Inbound::Gone(id)));
}

/// Compares in time independent of where they differ.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0 }

pub(crate) fn random_hex(bytes: usize) -> io::Result<String> {
    use ring::rand::SecureRandom;
    let mut buffer = vec![0u8; bytes];
    ring::rand::SystemRandom::new().fill(&mut buffer).map_err(|_| io::Error::other("no system randomness"))?;
    Ok(buffer.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn private_folder(folder: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

pub(crate) fn private_file(file: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)
}

/// A `tools/call` the agent made: what it asked and what Lenz replied.
#[derive(Debug)]
pub struct Call {
    pub name: String,
    pub arguments: String,
    pub reply: tools::Reply,
}

/// What [`handle`] did with one message.
#[derive(Debug, Default)]
pub struct Handled {
    /// The JSON-RPC response to send back; none for notifications.
    pub response: Option<String>,
    pub call: Option<Call>,
}

/// Answers one JSON-RPC message from the agent. Without a `question` (none is being asked, or Lenz has not checked the
/// agent yet) its tool calls are refused; listing tools and the handshake still work. An agent asked `one` question is
/// offered only its submit tool.
pub fn handle(line: &str, question: Option<(&mut Toolbox<'_>, &Cancel)>, one: bool) -> Handled {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(_) => return respond(&Value::Null, Err((-32700, "Parse error".into()))),
    };
    if !message.is_object() { return respond(&Value::Null, Err((-32600, "Invalid Request: send one message at a time".into()))); }
    let (Some(method), id) = (message["method"].as_str(), message.get("id")) else { return Handled::default() };
    let Some(id) = id else { return Handled::default() };
    let params = &message["params"];
    match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
            respond(id, Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "lenz", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Lenz's view of the user's project. Finish each question by calling the submit tool it names.",
            })))
        }
        "ping" => respond(id, Ok(json!({}))),
        "tools/list" => {
            let offered = match &question { Some((toolbox, _)) if one => tools::definitions(&toolbox.task), _ => tools::every_definition() };
            let tools: Vec<Value> = offered.into_iter().map(|d| json!({
                "name": d.name,
                "description": d.description,
                "inputSchema": d.input_schema,
                // A proposed change is the user's to apply, in Lenz. A drawing changes nothing of theirs.
                "annotations": { "readOnlyHint": d.name != tools::Tool::ProposeChange.name(), "destructiveHint": false, "openWorldHint": false },
            })).collect();
            respond(id, Ok(json!({ "tools": tools })))
        }
        "tools/call" => {
            let Some(name) = params["name"].as_str() else { return respond(id, Err((-32602, "Invalid params: name is required".into()))) };
            let arguments = match &params["arguments"] {
                Value::Null => "{}".to_owned(),
                arguments => arguments.to_string(),
            };
            let reply = match question {
                Some((toolbox, cancel)) => toolbox.call(name, &arguments, cancel),
                None => tools::Reply { text: "Lenz is not taking calls now; try again.".into(), is_error: true, submitted: None },
            };
            let mut handled = respond(id, Ok(json!({ "content": [{ "type": "text", "text": reply.text }], "isError": reply.is_error })));
            handled.call = Some(Call { name: name.to_owned(), arguments, reply });
            handled
        }
        _ => respond(id, Err((-32601, format!("Method not found: {method}")))),
    }
}

pub(crate) fn respond(id: &Value, result: Result<Value, (i64, String)>) -> Handled {
    let message = match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    };
    Handled { response: Some(message.to_string()), call: None }
}

/// `lenz-code mcp <file>`: connects to the Lenz whose run wrote `file` and copies stdin to it and its replies to
/// stdout. Closing stdin tells Lenz no more requests come; the relay ends when Lenz closes the connection, after its
/// last reply.
pub fn relay(file: &Path) -> io::Result<()> {
    relay_with(file, io::stdin(), io::stdout())
}

/// [`relay`] over any input and output.
pub fn relay_with(file: &Path, input: impl Read + Send + 'static, output: impl Write + Send + 'static) -> io::Result<()> {
    let text = std::fs::read_to_string(file)?;
    let mut lines = text.lines();
    let (Some(address), Some(token)) = (lines.next(), lines.next()) else { return Err(io::Error::other("not a Lenz bridge file")) };
    let address: SocketAddr = address.parse().map_err(|_| io::Error::other("not a Lenz bridge file"))?;
    if !address.ip().is_loopback() { return Err(io::Error::other("a Lenz bridge is on this computer only")); }
    let mut stream = TcpStream::connect_timeout(&address, TOKEN_WAIT)?;
    stream.set_nodelay(true)?;
    writeln!(stream, "{token}")?;
    let (mut from_lenz, mut to_lenz) = (stream.try_clone()?, stream);
    thread::Builder::new().name("lenz-mcp-in".into()).spawn(move || {
        let mut input = input;
        let _ = io::copy(&mut input, &mut to_lenz);
        let _ = to_lenz.shutdown(std::net::Shutdown::Write);
    })?;
    let mut output = output;
    copy_lines(&mut from_lenz, &mut output)
}

/// Copies whole lines, flushing after each, so a message reaches the agent as soon as Lenz sends it.
fn copy_lines(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut reader = BufReader::new(from);
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 { return Ok(()); }
        to.write_all(&line)?;
        to.flush()?;
    }
}

#[cfg(test)]
mod tests;
