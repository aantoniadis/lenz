//! A connection to a debug adapter, over a Unix domain socket or over the input and output of one Lenz starts: a reader
//! thread that hands each message to the owner, and a writer the owner sends requests through.
//!
//! The reader drops `loadedSource` events: the Ruby debug gem sends one for every file a program loads (2,505
//! while a small Rails app boots, about 560 KB), and nothing Lenz shows needs them. Only their count is kept.

// Without Unix domain sockets only the refusing `connect` remains.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::{
    io::BufReader,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::wire::{self, Read};

/// What the reader thread hands to its owner.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    Message(Value),
    /// The stream ended; `stray` lines were skipped before frames over the connection's life. `said` is the end of what an
    /// adapter Lenz started wrote to its error output.
    Closed { stray: usize, said: String },
}

/// Events the reader drops instead of handing over.
const DROPPED_EVENTS: &[&str] = &["loadedSource", "module"];

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;

/// How much of an adapter's error output is kept.
const SAID: usize = 4 << 10;
/// How long an adapter may take to go once its input is closed.
const LEAVES: Duration = Duration::from_secs(2);

enum Writer {
    #[cfg(unix)]
    Socket(Stream),
    /// Its input, and what its [`leave`] waits for: both go with the connection.
    Adapter { input: ChildStdin, _connected: mpsc::Sender<()> },
}

/// An open connection. Dropping it shuts the socket, or the input of the adapter Lenz started, which ends the reader
/// thread.
pub struct Connection {
    writer: Mutex<Writer>,
    dropped: Arc<AtomicUsize>,
}

/// Hand over each message of `input`, then its end with what `said` gives.
fn read(input: impl std::io::Read + Send + 'static, mut deliver: impl FnMut(Incoming) + Send + 'static, said: impl FnOnce() -> String + Send + 'static) -> std::io::Result<Arc<AtomicUsize>> {
    let dropped = Arc::new(AtomicUsize::new(0));
    let counted = dropped.clone();
    std::thread::Builder::new().name("debug-adapter-reader".into()).spawn(move || {
        let mut input = BufReader::with_capacity(64 << 10, input);
        let mut stray = 0;
        loop {
            match wire::read_message(&mut input, &mut stray) {
                Read::Message(v) => {
                    let event = v.get("event").and_then(Value::as_str);
                    if event.is_some_and(|e| DROPPED_EVENTS.contains(&e)) {
                        counted.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    deliver(Incoming::Message(v));
                }
                Read::Malformed => {}
                Read::End => break,
            }
        }
        deliver(Incoming::Closed { stray, said: said() });
    })?;
    Ok(dropped)
}

/// Wait until the connection to `child` is dropped, then for `child` to go, and end it when it does not.
fn leave(mut child: Child, connected: &mpsc::Receiver<()>) {
    let _ = connected.recv();
    let deadline = Instant::now() + LEAVES;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Why no connection was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    /// The socket did not appear, or refused connections, until the deadline.
    TimedOut,
    /// The owner gave up waiting (the program ended, or the user stopped it).
    Cancelled,
    Failed(String),
}

/// A socket of Lenz's that a debugger connects to ([`Connection::accept`]).
#[cfg(unix)]
pub type Listener = std::os::unix::net::UnixListener;
#[cfg(not(unix))]
pub enum Listener {}

/// Listens at `path`.
pub fn listen(path: &Path) -> Result<Listener, ConnectError> {
    #[cfg(unix)]
    return Listener::bind(path).map_err(|e| ConnectError::Failed(e.to_string()));
    #[cfg(not(unix))]
    { let _ = path; Err(ConnectError::Failed("Debugging is currently supported on Linux and macOS".into())) }
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => f.write_str("the debugger did not answer in time"),
            Self::Cancelled => f.write_str("stopped before the debugger connected"),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

impl Connection {
    /// Wait for the socket at `path` to accept a connection (polling every 20 ms until `timeout`, or until `cancel`
    /// is set), then start reading. `deliver` runs on the reader thread for every message kept, then once with
    /// [`Incoming::Closed`].
    #[cfg(unix)]
    pub fn connect(path: &Path, timeout: Duration, cancel: &AtomicBool, deliver: impl Fn(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        let deadline = Instant::now() + timeout;
        let stream = loop {
            if cancel.load(Ordering::Relaxed) { return Err(ConnectError::Cancelled) }
            // The file exists from bind; connecting fails until the server listens.
            match Stream::connect(path) {
                Ok(s) => break s,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => {}
                Err(e) => return Err(ConnectError::Failed(format!("could not connect to the debugger: {e}"))),
            }
            if Instant::now() >= deadline { return Err(ConnectError::TimedOut) }
            std::thread::sleep(Duration::from_millis(20));
        };
        Self::over(stream, deliver)
    }

    /// As [`Self::connect`], for a debugger that connects to `listener`.
    #[cfg(unix)]
    pub fn accept(listener: Listener, timeout: Duration, cancel: &AtomicBool, deliver: impl Fn(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        let failed = |e: std::io::Error| ConnectError::Failed(e.to_string());
        let deadline = Instant::now() + timeout;
        listener.set_nonblocking(true).map_err(failed)?;
        let stream = loop {
            if cancel.load(Ordering::Relaxed) { return Err(ConnectError::Cancelled) }
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(failed(e)),
            }
            if Instant::now() >= deadline { return Err(ConnectError::TimedOut) }
            std::thread::sleep(Duration::from_millis(20));
        };
        // macOS gives it the listener's mode.
        stream.set_nonblocking(false).map_err(failed)?;
        Self::over(stream, deliver)
    }

    #[cfg(unix)]
    fn over(stream: Stream, deliver: impl Fn(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        let failed = |e: std::io::Error| ConnectError::Failed(e.to_string());
        let dropped = read(stream.try_clone().map_err(failed)?, deliver, String::new).map_err(failed)?;
        Ok(Self { writer: Mutex::new(Writer::Socket(stream)), dropped })
    }

    /// Debugging needs Unix domain sockets, which this platform's debug gem connection does not have here.
    #[cfg(not(unix))]
    pub fn connect(_path: &Path, _timeout: Duration, _cancel: &AtomicBool, _deliver: impl Fn(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        Err(ConnectError::Failed("Debugging is currently supported on Linux and macOS".into()))
    }

    #[cfg(not(unix))]
    pub fn accept(listener: Listener, _timeout: Duration, _cancel: &AtomicBool, _deliver: impl Fn(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        match listener {}
    }

    /// Start `command`, an adapter that speaks over its input and output, and read from it; `deliver` as in
    /// [`Self::connect`]. It goes when the connection is dropped: its input closes, and one that is still there after two
    /// seconds is killed, on a thread of its own.
    pub fn spawn(mut command: Command, deliver: impl FnMut(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        let failed = |e: std::io::Error| ConnectError::Failed(e.to_string());
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
        let (Some(input), Some(output), Some(mut errors)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else { return Err(failed(std::io::ErrorKind::BrokenPipe.into())) };
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        // From here on it ends as it does when a connection is dropped, whatever fails.
        let (connected, ended) = mpsc::channel();
        thread("debug-adapter-end").spawn(move || leave(child, &ended)).map_err(failed)?;
        let (tx, rx) = mpsc::channel();
        thread("debug-adapter-errors").spawn(move || {
            let mut piece = [0; 1 << 10];
            while let Some(n) = std::io::Read::read(&mut errors, &mut piece).ok().filter(|&n| n > 0) {
                if tx.send(piece.get(..n).unwrap_or_default().to_vec()).is_err() { break }
            }
        }).map_err(failed)?;
        // Its last words may come after its end, and whatever it started can hold its error output open.
        let said = move || {
            let mut said = Vec::new();
            while let Ok(piece) = rx.recv_timeout(Duration::from_millis(300)) {
                said.extend(piece);
                said.drain(..said.len().saturating_sub(SAID));
            }
            String::from_utf8_lossy(&said).into_owned()
        };
        let dropped = read(output, deliver, said).map_err(failed)?;
        Ok(Self { writer: Mutex::new(Writer::Adapter { input, _connected: connected }), dropped })
    }

    /// Send one message; an error means the connection is gone (the reader reports [`Incoming::Closed`]).
    pub fn send(&self, message: &Value) -> std::io::Result<()> {
        match &mut *self.writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            #[cfg(unix)]
            Writer::Socket(s) => wire::write_message(s, message),
            Writer::Adapter { input, .. } => wire::write_message(input, message),
        }
    }

    /// Tell a debugger that connected to Lenz that this is the end, and wait until it let go of its program, a second at most.
    pub fn end(&self) {
        #[cfg(unix)]
        if let Writer::Socket(s) = &*self.writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            let _ = s.shutdown(std::net::Shutdown::Write);
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        // The reader has the other one until its end.
        while Arc::strong_count(&self.dropped) > 1 && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(1)) }
    }

    /// How many events the reader dropped (see [`DROPPED_EVENTS`]).
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Writer::Socket(s) = self.writer.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{io::Write, os::unix::net::UnixListener, sync::mpsc};

    #[test]
    fn waits_for_the_socket_drops_loaded_sources_and_reports_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dap.sock");
        let server_path = path.clone();
        let server = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            let listener = UnixListener::bind(&server_path).unwrap();
            let (mut s, _) = listener.accept().unwrap();
            let mut input = BufReader::new(s.try_clone().unwrap());
            let mut stray = 0;
            let Read::Message(request) = wire::read_message(&mut input, &mut stray) else { panic!("no request") };
            s.write_all(b"out [1, 4] in bin/rails\n").unwrap();
            for i in 0..3 {
                wire::write_message(&mut s, &json!({"seq": i, "type": "event", "event": "loadedSource", "body": {}})).unwrap();
            }
            wire::write_message(&mut s, &json!({"seq": 9, "type": "response", "request_seq": request["seq"], "success": true})).unwrap();
        });
        let (tx, rx) = mpsc::channel();
        let cancel = AtomicBool::new(false);
        let c = Connection::connect(&path, Duration::from_secs(5), &cancel, move |m| tx.send(m).unwrap()).unwrap();
        c.send(&json!({"seq": 1, "type": "request", "command": "initialize"})).unwrap();
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(first, Incoming::Message(ref v) if v["request_seq"] == 1), "{first:?}");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Incoming::Closed { stray: 1, said: String::new() });
        assert_eq!(c.dropped(), 3);
        server.join().unwrap();
    }

    #[test]
    fn a_missing_socket_times_out_and_cancellation_is_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let r = Connection::connect(&dir.path().join("none.sock"), Duration::from_millis(80), &cancel, |_| {});
        assert_eq!(r.err(), Some(ConnectError::TimedOut));
        cancel.store(true, Ordering::Relaxed);
        let started = Instant::now();
        let r = Connection::connect(&dir.path().join("none.sock"), Duration::from_secs(30), &cancel, |_| {});
        assert_eq!(r.err(), Some(ConnectError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// Lenz quits: Java's debugger must have ended its program first, but one that does not answer keeps nobody.
    #[test]
    fn the_end_waits_for_the_debugger_a_second_at_most() {
        for answers in [true, false] {
            let (mut debugger, lenz) = Stream::pair().unwrap();
            let c = Connection::over(lenz, |_| {}).unwrap();
            let (tx, rx) = mpsc::channel::<Instant>();
            let ends = std::thread::spawn(move || {
                assert_eq!(std::io::Read::read(&mut debugger, &mut [0; 8]).unwrap(), 0, "it is told");
                if answers { std::thread::sleep(Duration::from_millis(60)) } else { std::thread::sleep(Duration::from_millis(1500)) }
                let _ = tx.send(Instant::now());
            });
            c.end();
            assert_eq!(rx.try_recv().is_ok(), answers);
            ends.join().unwrap();
        }
    }

    /// Java's debugger connects to Lenz: accepted, given up and not come.
    #[test]
    fn a_debugger_connects_to_lenz() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let listener = || { let _ = std::fs::remove_file(&path); UnixListener::bind(&path).unwrap() };
        let cancel = AtomicBool::new(false);
        let (tx, rx) = mpsc::channel();
        let waiting = listener();
        let to = path.clone();
        let debugger = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            let mut s = Stream::connect(to).unwrap();
            // Longer than one poll after it connected: reading waits.
            std::thread::sleep(Duration::from_millis(60));
            wire::write_message(&mut s, &json!({"seq": 1, "type": "event", "event": "initialized"})).unwrap();
            let Read::Message(request) = wire::read_message(&mut BufReader::new(s), &mut 0) else { panic!("no request") };
            request
        });
        let c = Connection::accept(waiting, Duration::from_secs(5), &cancel, move |m| { let _ = tx.send(m); }).unwrap();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Incoming::Message(v) if v["event"] == "initialized"));
        c.send(&json!({"seq": 1, "command": "initialize"})).unwrap();
        assert_eq!(debugger.join().unwrap()["command"], "initialize");
        assert_eq!(Connection::accept(listener(), Duration::from_millis(80), &cancel, |_| {}).err(), Some(ConnectError::TimedOut));
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(Connection::accept(listener(), Duration::from_secs(30), &cancel, |_| {}).err(), Some(ConnectError::Cancelled));
    }

    /// A stand-in adapter that runs `script`, and what is delivered from it.
    fn adapter(script: &str) -> (Connection, mpsc::Receiver<Incoming>) {
        let (tx, rx) = mpsc::channel();
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        (Connection::spawn(command, move |m| { let _ = tx.send(m); }).unwrap(), rx)
    }

    #[test]
    fn an_adapter_is_spoken_to_over_its_input_and_output() {
        // `cat` sends back what it is sent.
        let (c, rx) = adapter("cat; echo some words >&2; echo the last >&2");
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for i in 0..3 {
            let sent = json!({"seq": i, "type": "request", "command": "é".repeat(9000)});
            c.send(&sent).unwrap();
            assert_eq!(next(), Incoming::Message(sent));
        }
        // One that waits for its input ends with it.
        drop(c);
        assert_eq!(next(), Incoming::Closed { stray: 0, said: "some words\nthe last\n".into() });
    }

    #[test]
    fn an_adapters_last_words_are_kept_when_it_ends() {
        let (c, rx) = adapter("printf 'x%.0s' $(seq 9000) >&2; echo >&2; echo No module named debugpy >&2; exit 1");
        let Incoming::Closed { said, .. } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!("it goes on") };
        assert!(said.len() == 4 << 10 && said.ends_with("x\nNo module named debugpy\n"), "{}", said.len());
        drop(c);
        assert!(matches!(Connection::spawn(Command::new("/none/python3"), |_| {}), Err(ConnectError::Failed(_))));
        // What it started may keep its error output open: its end is told all the same.
        let (_c, rx) = adapter("echo gone >&2; sleep 20 >/dev/null & exit 1");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Incoming::Closed { stray: 0, said: "gone\n".into() });
    }

    #[test]
    fn an_adapter_that_does_not_go_is_ended_without_blocking() {
        let (c, rx) = adapter("exec sleep 60");
        let started = Instant::now();
        drop(c);
        assert!(started.elapsed() < Duration::from_millis(500), "{:?}", started.elapsed());
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Incoming::Closed { stray: 0, said: String::new() });
        assert!(started.elapsed() >= Duration::from_secs(2), "it is given time to go: {:?}", started.elapsed());
    }
}
