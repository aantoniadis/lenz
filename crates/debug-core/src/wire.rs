//! The Debug Adapter Protocol's framing: a `Content-Length` header, a blank line and a JSON body.
//!
//! Ruby's `debug` gem may write a few lines of its console listing (`out [1, 4] in bin/rails`) to the socket before
//! the first frame when the client connects while the program is still starting (seen in 5 of 20 immediate
//! connections, docs/research/ruby-debugger-dap.md). The reader skips any line before a header instead of
//! failing, so a client can connect as soon as the socket exists.

use std::io::{BufRead, Write};

use serde_json::Value;

/// The largest message the reader accepts; anything larger ends the connection.
pub const MAX_MESSAGE: usize = 64 << 20;
/// The most stray bytes skipped before a header, so a peer that never speaks the protocol ends the connection.
pub const MAX_STRAY: usize = 1 << 20;

/// One frame read from the stream.
#[derive(Debug, PartialEq)]
pub enum Read {
    Message(Value),
    /// A frame whose body is not JSON: it is skipped, and the stream goes on.
    Malformed,
    /// End of stream, an oversized frame, or too many stray bytes: the connection is over.
    End,
}

/// Read the next frame, skipping stray lines before its header. `stray` counts the lines skipped.
pub fn read_message(input: &mut impl BufRead, stray: &mut usize) -> Read {
    let mut length: Option<usize> = None;
    let mut skipped = 0usize;
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return Read::End,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            if length.is_some() { break }
            continue;
        }
        let header = text.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
        match header {
            Some((_, value)) => match value.trim().parse::<usize>() {
                Ok(n) => length = Some(n),
                Err(_) => return Read::End,
            },
            // Another header of a frame (`Content-Type`) is allowed once a length was read.
            None if length.is_some() => {}
            None => {
                *stray += 1;
                skipped += line.len();
                if skipped > MAX_STRAY { return Read::End }
            }
        }
    }
    let Some(n) = length.filter(|&n| n <= MAX_MESSAGE) else { return Read::End };
    let mut body = vec![0; n];
    if input.read_exact(&mut body).is_err() { return Read::End }
    match serde_json::from_slice(&body) {
        Ok(v) => Read::Message(v),
        Err(_) => Read::Malformed,
    }
}

/// Write one framed message.
pub fn write_message(output: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(&body)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame(v: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        write_message(&mut out, v).unwrap();
        out
    }

    #[test]
    fn frames_round_trip_in_sequence() {
        let mut bytes = frame(&json!({"seq": 1, "type": "event", "event": "initialized"}));
        bytes.extend(frame(&json!({"seq": 2, "type": "response", "request_seq": 1, "success": true})));
        let mut input = std::io::Cursor::new(bytes);
        let mut stray = 0;
        assert_eq!(read_message(&mut input, &mut stray), Read::Message(json!({"seq": 1, "type": "event", "event": "initialized"})));
        assert!(matches!(read_message(&mut input, &mut stray), Read::Message(v) if v["seq"] == 2));
        assert_eq!(read_message(&mut input, &mut stray), Read::End);
        assert_eq!(stray, 0);
    }

    #[test]
    fn stray_console_lines_before_a_header_are_skipped() {
        // What the debug gem wrote in the measured race, escape sequences included.
        let mut bytes = b"out [1, 4] in bin/rails\nout   \x1b[2m   1|\x1b[0m #!/usr/bin/env ruby\ninput breakpoint\n".to_vec();
        bytes.extend(frame(&json!({"seq": 1, "type": "response", "command": "initialize", "success": true})));
        let mut stray = 0;
        let read = read_message(&mut std::io::Cursor::new(bytes), &mut stray);
        assert!(matches!(read, Read::Message(v) if v["command"] == "initialize"));
        assert_eq!(stray, 3);
    }

    #[test]
    fn a_malformed_body_is_skipped_and_the_stream_continues() {
        let mut bytes = b"Content-Length: 3\r\n\r\n{x}".to_vec();
        bytes.extend(frame(&json!({"seq": 5})));
        let mut input = std::io::Cursor::new(bytes);
        let mut stray = 0;
        assert_eq!(read_message(&mut input, &mut stray), Read::Malformed);
        assert!(matches!(read_message(&mut input, &mut stray), Read::Message(v) if v["seq"] == 5));
    }

    #[test]
    fn oversized_truncated_and_endless_stray_input_end_the_connection() {
        let mut stray = 0;
        let huge = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE + 1);
        assert_eq!(read_message(&mut std::io::Cursor::new(huge.into_bytes()), &mut stray), Read::End);
        assert_eq!(read_message(&mut std::io::Cursor::new(b"Content-Length: 10\r\n\r\n{}".to_vec()), &mut stray), Read::End);
        assert_eq!(read_message(&mut std::io::Cursor::new(b"Content-Length: x\r\n\r\n".to_vec()), &mut stray), Read::End);
        let noise = "x".repeat(1000) + "\n";
        assert_eq!(read_message(&mut std::io::Cursor::new(noise.repeat(MAX_STRAY / 1000 + 2).into_bytes()), &mut stray), Read::End);
    }

    #[test]
    fn extra_headers_and_crlf_variants_are_accepted() {
        let body = br#"{"seq":9}"#;
        let bytes = [format!("Content-Length: {}\r\nContent-Type: application/vscode-jsonrpc\r\n\r\n", body.len()).into_bytes(), body.to_vec()].concat();
        let mut stray = 0;
        assert!(matches!(read_message(&mut std::io::Cursor::new(bytes), &mut stray), Read::Message(v) if v["seq"] == 9));
        assert_eq!(stray, 0);
    }
}
