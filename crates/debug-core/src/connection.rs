//! A connection to a debug adapter over a Unix domain socket: a reader thread that hands each message to the owner,
//! and a writer the owner sends requests through.
//!
//! The reader drops `loadedSource` events: the Ruby debug gem sends one for every file a program loads (2,505
//! while a small Rails app boots, about 560 KB), and nothing Lenz shows needs them. Only their count is kept.

// Without Unix domain sockets only the refusing `connect` remains.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::{
    io::BufReader,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::wire::{self, Read};

/// What the reader thread hands to its owner.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    Message(Value),
    /// The stream ended; `stray` lines were skipped before frames over the connection's life.
    Closed { stray: usize },
}

/// Events the reader drops instead of handing over.
const DROPPED_EVENTS: &[&str] = &["loadedSource", "module"];

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;

/// An open connection. Dropping it shuts the socket, which ends the reader thread.
pub struct Connection {
    #[cfg(unix)]
    writer: Mutex<Stream>,
    dropped: Arc<AtomicUsize>,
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

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => f.write_str("the debugger did not open its socket in time"),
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
        let reader = stream.try_clone().map_err(|e| ConnectError::Failed(e.to_string()))?;
        let dropped = Arc::new(AtomicUsize::new(0));
        let counted = dropped.clone();
        std::thread::Builder::new().name("debug-adapter-reader".into()).spawn(move || {
            let mut input = BufReader::with_capacity(64 << 10, reader);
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
            deliver(Incoming::Closed { stray });
        }).map_err(|e| ConnectError::Failed(e.to_string()))?;
        Ok(Self { writer: Mutex::new(stream), dropped })
    }

    /// Debugging needs Unix domain sockets, which this platform's debug gem connection does not have here.
    #[cfg(not(unix))]
    pub fn connect(_path: &Path, _timeout: Duration, _cancel: &AtomicBool, _deliver: impl Fn(Incoming) + Send + 'static) -> Result<Self, ConnectError> {
        Err(ConnectError::Failed("Debugging is currently supported on Linux and macOS".into()))
    }

    /// Send one message; an error means the connection is gone (the reader reports [`Incoming::Closed`]).
    pub fn send(&self, message: &Value) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            let mut w = self.writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            wire::write_message(&mut *w, message)
        }
        #[cfg(not(unix))]
        {
            let _ = message;
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }

    /// How many events the reader dropped (see [`DROPPED_EVENTS`]).
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Ok(w) = self.writer.lock() {
            let _ = w.shutdown(std::net::Shutdown::Both);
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
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Incoming::Closed { stray: 1 });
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
}
