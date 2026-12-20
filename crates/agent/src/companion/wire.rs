//! What the companion's listener reads and writes on a connection: one HTTP request and its answer, and the frames of
//! a WebSocket (RFC 6455) without extensions. Every length is bounded before anything is read into memory.
use std::io::{self, BufRead, Read, Write};

use base64::Engine;

/// The longest request line with its headers.
const MAX_HEAD: u64 = 16 * 1024;
/// The longest body and the longest message, its fragments together.
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> { self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()) }
}

fn bad(why: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why) }

/// The head of the next request, without its body; None when the other side closed instead.
pub(crate) fn read_head(r: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut left = r.take(MAX_HEAD);
    let mut line = |first: bool| -> io::Result<Option<String>> {
        let mut line = String::new();
        if left.read_line(&mut line)? == 0 && first { return Ok(None); }
        if !line.ends_with('\n') { return Err(bad("the request's head is cut off or too long")); }
        Ok(Some(line.trim_end().to_owned()))
    };
    let Some(first) = line(true)? else { return Ok(None) };
    let mut words = first.split(' ');
    let (Some(method), Some(path), Some("HTTP/1.1"), None) = (words.next(), words.next(), words.next(), words.next()) else { return Err(bad("not an HTTP/1.1 request")) };
    let mut request = Request { method: method.into(), path: path.into(), headers: Vec::new(), body: Vec::new() };
    while let Some(header) = line(false)?.filter(|l| !l.is_empty()) {
        let (name, value) = header.split_once(':').ok_or_else(|| bad("a header has no name"))?;
        request.headers.push((name.into(), value.trim().into()));
    }
    Ok(Some(request))
}

/// Reads the body the head announces.
pub(crate) fn read_body(r: &mut impl Read, request: &mut Request) -> io::Result<()> {
    if request.header("transfer-encoding").is_some() { return Err(bad("only a body of a known length is read")); }
    let length = request.header("content-length").map_or(Ok(0), str::parse::<usize>).map_err(|_| bad("not a length"))?;
    if length > MAX_BODY { return Err(bad("the body is too long")); }
    request.body = vec![0; length];
    r.read_exact(&mut request.body)
}

/// Answers a request and says that the connection ends with it.
pub(crate) fn answer(w: &mut impl Write, status: &str, body: &[u8]) -> io::Result<()> {
    let mut text = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
    text.extend_from_slice(body);
    w.write_all(&text)
}

/// `Sec-WebSocket-Accept` for a client's key.
pub(crate) fn accept_key(key: &str) -> String {
    // The standard fixes SHA-1 here; it proves that the other side speaks WebSocket and protects nothing.
    let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    base64::engine::general_purpose::STANDARD.encode(digest)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Message { Text(String), Ping(Vec<u8>), Close }

const TEXT: u8 = 1;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// A client's messages. A ping may come between the fragments of a message, so the started one is kept here.
pub(crate) struct Messages<R> { from: R, started: Option<Vec<u8>> }

impl<R: Read> Messages<R> {
    pub fn new(from: R) -> Self { Messages { from, started: None } }

    /// Waits for the next message or ping.
    pub fn next(&mut self) -> io::Result<Message> {
        loop {
            let mut head = [0; 2];
            self.from.read_exact(&mut head)?;
            let (last, kind, masked) = (head[0] & 0x80 != 0, head[0] & 0x0f, head[1] & 0x80 != 0);
            if head[0] & 0x70 != 0 || !masked { return Err(bad("a frame Lenz did not agree to")); }
            let length = match head[1] & 0x7f {
                126 => { let mut b = [0; 2]; self.from.read_exact(&mut b)?; u16::from_be_bytes(b).into() }
                127 => { let mut b = [0; 8]; self.from.read_exact(&mut b)?; u64::from_be_bytes(b) }
                short => u64::from(short),
            };
            let before = if kind < CLOSE { self.started.as_ref().map_or(0, Vec::len) } else { 0 };
            if length > (MAX_BODY - before) as u64 || kind >= CLOSE && (length > 125 || !last) { return Err(bad("a frame is too long")); }
            let mut mask = [0; 4];
            self.from.read_exact(&mut mask)?;
            let mut data = vec![0; length as usize];
            self.from.read_exact(&mut data)?;
            data.iter_mut().zip(mask.iter().cycle()).for_each(|(b, m)| *b ^= m);
            match (kind, self.started.take()) {
                (TEXT, None) => self.started = Some(data),
                (0, Some(mut started)) => { started.append(&mut data); self.started = Some(started); }
                (CLOSE, _) => return Ok(Message::Close),
                (PING, started) => { self.started = started; return Ok(Message::Ping(data)); }
                (PONG, started) => { self.started = started; continue; }
                _ => return Err(bad("a frame out of order")),
            }
            if last {
                let text = String::from_utf8(self.started.take().unwrap_or_default()).map_err(|_| bad("a message is not text"))?;
                return Ok(Message::Text(text));
            }
        }
    }
}

fn write_frame(w: &mut impl Write, kind: u8, data: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(data.len() + 10);
    frame.push(0x80 | kind);
    match data.len() {
        n @ 0..126 => frame.push(n as u8),
        n @ 126..65_536 => { frame.push(126); frame.extend((n as u16).to_be_bytes()); }
        n => { frame.push(127); frame.extend((n as u64).to_be_bytes()); }
    }
    frame.extend_from_slice(data);
    w.write_all(&frame)
}

pub(crate) fn write_text(w: &mut impl Write, text: &str) -> io::Result<()> { write_frame(w, TEXT, text.as_bytes()) }
pub(crate) fn write_pong(w: &mut impl Write, data: &[u8]) -> io::Result<()> { write_frame(w, PONG, data) }
pub(crate) fn write_close(w: &mut impl Write) -> io::Result<()> { write_frame(w, CLOSE, &[]) }
