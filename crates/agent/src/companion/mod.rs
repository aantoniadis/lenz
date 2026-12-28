//! Claude Code and pi beside Lenz. A `claude` the user runs in Lenz's terminal finds this listener by that terminal's
//! variables. One address on loopback takes everything it says: the editor connection (a WebSocket), its reports of
//! what happens (HTTP hooks) and Lenz's tools (MCP over HTTP), which the app names ([`Offer`]). pi, started with Lenz's
//! extension, says all of it over the editor connection. Each becomes an [`Event`], and those that wait for an answer
//! carry a [`Reply`]; a Lenz that is busy costs the agent a short wait and never an error. Nothing here knows a session,
//! and nothing reads or changes a file of the project.
use std::collections::VecDeque;
use std::io::{self, BufReader, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

mod claude;
mod files;
mod offer;
mod pi;
#[cfg(any(test, feature = "test-support"))]
pub mod stand_in;
mod wire;

pub use files::folders;
pub use offer::{Offer, Skill, Tool};

/// Connections at a time. Each Claude keeps one; a report and a call of the tool take one for a moment.
const CONNECTIONS: usize = 16;
/// Time a new connection has to say what it wants.
const FIRST_WORD: Duration = Duration::from_secs(5);
/// Time the other side has to take what Lenz writes.
const WRITE: Duration = Duration::from_secs(10);
/// Claude Code takes no note in the first moment of a connection (2.1.351: about 150 ms); notes wait that long.
const SETTLES: Duration = Duration::from_millis(500);
/// Answers and notes that wait for a Claude that does not read; with more it is cut off.
const WAITING: usize = 64;

/// The agents that know Lenz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent { Claude, Pi }

impl Agent {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Pi];
    /// What a sentence calls it.
    pub fn name(self) -> &'static str { match self { Self::Claude => "Claude", Self::Pi => "pi" } }
    /// What its tab is called.
    pub fn title(self) -> &'static str { match self { Self::Claude => "Claude Code", Self::Pi => "pi" } }
    pub fn program(self) -> &'static str { match self { Self::Claude => "claude", Self::Pi => "pi" } }
}

/// What an agent says.
#[derive(Debug)]
pub enum Event {
    /// An editor connection opened; it comes a second time with the process once the agent names it.
    Connected { id: u64, agent: Agent, pid: Option<u32> },
    Gone(u64),
    /// The model pi uses from now on, and whether it runs on this computer. Claude Code does not say.
    Model { id: u64, name: String, provider: String, local: bool },
    /// A prompt was sent, and the answer to it ended, in the session of this name. Claude Code's reports do not say which
    /// connection the session has; pi's session is the number of its connection.
    Working(Agent, String),
    Rested(Agent, String),
    /// What Lenz adds to the prompt just sent.
    Prompt(Agent, Reply<String>),
    /// A call of one of the app's tools, with its arguments as given. An error tells the agent what to do instead.
    Call { agent: Agent, tool: &'static str, given: Value, reply: Reply<Result<String, String>> },
    /// The errors of one file, or of every file.
    Problems(Option<PathBuf>, Reply<Vec<FileProblems>>),
}

/// Where an answer goes. Dropped without one, Claude goes on as if Lenz had nothing to say.
#[derive(Debug)]
pub struct Reply<T>(mpsc::Sender<T>);

impl<T> Reply<T> {
    pub fn send(self, answer: T) { let _ = self.0.send(answer); }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileProblems { pub file: PathBuf, pub problems: Vec<Problem> }

/// Lines and UTF-16 columns count from 0, as editors tell them to each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem { pub message: String, pub error: bool, pub start: (u32, u32), pub end: (u32, u32) }

/// What Lenz tells Claude of its own accord. Lines and columns as in [`Problem`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// What the user has selected; only the newest one is worth sending.
    Selected { file: PathBuf, text: String, start: (u32, u32), end: (u32, u32) },
    /// A place for the prompt the user is writing.
    Mentioned { file: PathBuf, lines: Option<(u32, u32)> },
}

/// Where the listener keeps its files.
#[derive(Clone, Debug)]
pub struct Folders {
    /// Claude Code's own settings folder; None when the user has none.
    pub claude: Option<PathBuf>,
    /// Where Lenz makes its private folder.
    pub runtime: PathBuf,
}

/// The address a window listens on. Dropping it ends every connection and removes its files.
pub struct Listener { shared: Arc<Shared>, files: files::Files }

struct Shared {
    port: u16,
    token: String,
    offer: Offer,
    events: Box<dyn Fn(Event) + Send + Sync>,
    closed: AtomicBool,
    open: Mutex<Vec<Open>>,
}

struct Open { id: u64, stream: TcpStream, editor: Option<Arc<Outbox>> }

/// Connections are numbered across listeners, so a late word about one of an earlier listener fits none of a new one.
static IDS: AtomicU64 = AtomicU64::new(1);

impl Listener {
    /// Listens on a free port of this computer and writes the files a `claude` finds it by. `events` is called from the
    /// connections' threads.
    pub fn open(folders: &Folders, offer: Offer, events: impl Fn(Event) + Send + Sync + 'static) -> io::Result<Listener> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let (port, token) = (listener.local_addr()?.port(), files::random_hex(32)?);
        let files = files::Files::write(folders, &offer, port)?;
        let shared = Arc::new(Shared { port, token, offer, events: Box::new(events), closed: AtomicBool::new(false), open: Mutex::default() });
        let accepting = shared.clone();
        thread::Builder::new().name("lenz-claude".into()).spawn(move || accept(&accepting, &listener))?;
        Ok(Listener { shared, files })
    }

    pub fn port(&self) -> u16 { self.shared.port }

    /// The variables by which a `claude` started in a terminal of this window finds it.
    pub fn env(&self) -> Vec<(std::ffi::OsString, std::ffi::OsString)> { self.files.env(self.shared.port, &self.shared.token) }

    /// The extension to start pi with (`pi -e`).
    pub fn extension(&self) -> PathBuf { self.files.extension() }

    /// Names the folder this window has open, for a `claude` that looks for its editor; None says it has none.
    pub fn project(&self, root: Option<&std::path::Path>) -> io::Result<()> { self.files.project(root, self.shared.port, &self.shared.token) }

    /// Tells one connection, or every one, without waiting for it.
    pub fn tell(&self, to: Option<u64>, note: Note) {
        for open in self.shared.open().iter().filter(|open| to.is_none_or(|id| id == open.id)) {
            if let Some(editor) = &open.editor { editor.put(Out::Note(note.clone())); }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for connections.
        let _ = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.shared.port)), Duration::from_millis(200));
        for open in self.shared.open().drain(..) { let _ = open.stream.shutdown(Shutdown::Both); }
    }
}

impl Shared {
    fn open(&self) -> MutexGuard<'_, Vec<Open>> { self.open.lock().unwrap_or_else(|e| e.into_inner()) }

    fn say(&self, event: Event) { if !self.closed.load(Ordering::SeqCst) { (self.events)(event); } }

    /// Says something that wants an answer, and waits for it at most this long.
    fn ask<T>(&self, wait: Duration, event: impl FnOnce(Reply<T>) -> Event) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        self.say(event(Reply(tx)));
        rx.recv_timeout(wait).ok()
    }

    /// Whether a request comes from a program that knows the token. A web page cannot, and names itself besides.
    fn allows(&self, request: &wire::Request) -> bool {
        let token = request.header("authorization").and_then(|v| v.strip_prefix("Bearer ")).or_else(|| request.header("x-claude-code-ide-authorization"));
        request.header("origin").is_none() && token.is_some_and(|t| same(t.as_bytes(), self.token.as_bytes()))
    }
}

/// Compares in time independent of where they differ.
fn same(a: &[u8], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0 }

fn accept(shared: &Arc<Shared>, listener: &TcpListener) {
    loop {
        let accepted = listener.accept();
        if shared.closed.load(Ordering::SeqCst) { return; }
        // Out of file handles, most likely: the next try must not come at once.
        let Ok((stream, _)) = accepted else { thread::sleep(Duration::from_millis(200)); continue };
        let Ok(kept) = stream.try_clone() else { continue };
        let id = IDS.fetch_add(1, Ordering::Relaxed);
        {
            let mut open = shared.open();
            if open.len() >= CONNECTIONS { continue; }
            open.push(Open { id, stream: kept, editor: None });
        }
        let serving = shared.clone();
        let started = thread::Builder::new().name("lenz-claude-read".into()).spawn(move || {
            // A connection that breaks off concerns only Claude, which says so where the user sees it.
            let _ = converse(&serving, &stream, id);
            serving.open().retain(|open| open.id != id);
            let _ = stream.shutdown(Shutdown::Both);
        });
        if started.is_err() { shared.open().retain(|open| open.id != id); }
    }
}

/// One connection: the editor connection until it ends, or one request and its answer.
fn converse(shared: &Arc<Shared>, stream: &TcpStream, id: u64) -> io::Result<()> {
    stream.set_read_timeout(Some(FIRST_WORD))?;
    stream.set_write_timeout(Some(WRITE))?;
    stream.set_nodelay(true)?;
    let mut reader = BufReader::new(stream);
    let Some(mut request) = wire::read_head(&mut reader)? else { return Ok(()) };
    if !shared.allows(&request) { return wire::answer(&mut &*stream, "401 Unauthorized", b""); }
    if let (Some(_), Some(key)) = (request.header("upgrade").filter(|u| u.eq_ignore_ascii_case("websocket")), request.header("sec-websocket-key")) {
        let protocol = if request.header("sec-websocket-protocol").is_some() { "Sec-WebSocket-Protocol: mcp\r\n" } else { "" };
        write!(&mut &*stream, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n{protocol}\r\n", wire::accept_key(key))?;
        stream.set_read_timeout(None)?;
        let agent = if request.header("x-lenz-agent") == Some("pi") { Agent::Pi } else { Agent::Claude };
        return editor(shared, stream, reader, id, agent);
    }
    wire::read_body(&mut reader, &mut request)?;
    let (status, body) = claude::request(shared, &request);
    wire::answer(&mut &*stream, status, &body)
}

fn editor(shared: &Arc<Shared>, stream: &TcpStream, reader: BufReader<&TcpStream>, id: u64, agent: Agent) -> io::Result<()> {
    let outbox = Arc::new(Outbox::default());
    let (writing, to) = (outbox.clone(), stream.try_clone()?);
    thread::Builder::new().name("lenz-claude-write".into()).spawn(move || {
        // Ends the reading side too when the other side takes nothing more.
        let _ = writing.write_to(&to);
        let _ = to.shutdown(Shutdown::Both);
    })?;
    if let Some(open) = shared.open().iter_mut().find(|open| open.id == id) { open.editor = Some(outbox.clone()); }
    shared.say(Event::Connected { id, agent, pid: None });
    let mut messages = wire::Messages::new(reader);
    let ended = loop {
        match messages.next() {
            Ok(wire::Message::Text(text)) => match claude::editor(shared, id, agent, &text) {
                claude::Said::Nothing => {}
                claude::Said::Answer(answer) => outbox.put(Out::Text(answer)),
                // A query may take a while: pi's other words are heard meanwhile.
                claude::Said::Call(call) => {
                    let (shared, outbox) = (shared.clone(), outbox.clone());
                    // Without a thread for it, pi goes on without an answer.
                    let _ = thread::Builder::new().name("lenz-claude-call".into()).spawn(move || outbox.put(Out::Text(call.run(&shared, agent))));
                }
            },
            Ok(wire::Message::Ping(data)) => outbox.put(Out::Pong(data)),
            Ok(wire::Message::Close) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    outbox.close();
    shared.say(Event::Gone(id));
    ended
}

enum Out { Text(String), Note(Note), Pong(Vec<u8>) }

/// What waits for a connection's writing thread.
#[derive(Default)]
struct Outbox { waiting: Mutex<Waiting>, some: Condvar }

#[derive(Default)]
struct Waiting { answers: VecDeque<Out>, mentioned: VecDeque<Note>, selected: Option<Note>, closed: bool }

impl Outbox {
    fn waiting(&self) -> MutexGuard<'_, Waiting> { self.waiting.lock().unwrap_or_else(|e| e.into_inner()) }

    fn put(&self, out: Out) {
        let mut waiting = self.waiting();
        match out {
            Out::Note(note @ Note::Selected { .. }) => waiting.selected = Some(note),
            _ if waiting.answers.len() + waiting.mentioned.len() >= WAITING => waiting.closed = true,
            Out::Note(note) => waiting.mentioned.push_back(note),
            answer => waiting.answers.push_back(answer),
        }
        self.some.notify_one();
    }

    fn close(&self) {
        self.waiting().closed = true;
        self.some.notify_one();
    }

    fn write_to(&self, mut to: &TcpStream) -> io::Result<()> {
        let settled = Instant::now() + SETTLES;
        loop {
            let next = {
                let mut waiting = self.waiting();
                loop {
                    if waiting.closed { return wire::write_close(&mut to); }
                    if let Some(answer) = waiting.answers.pop_front() { break answer; }
                    let left = settled.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        if let Some(note) = waiting.mentioned.pop_front().or_else(|| waiting.selected.take()) { break Out::Note(note); }
                        waiting = self.some.wait(waiting).unwrap_or_else(|e| e.into_inner());
                    } else {
                        waiting = self.some.wait_timeout(waiting, left).unwrap_or_else(|e| e.into_inner()).0;
                    }
                }
            };
            match next {
                Out::Text(text) => wire::write_text(&mut to, &text)?,
                Out::Note(note) => wire::write_text(&mut to, &claude::note(&note))?,
                Out::Pong(data) => wire::write_pong(&mut to, &data)?,
            }
        }
    }
}

#[cfg(test)]
mod tests;
