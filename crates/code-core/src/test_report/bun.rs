//! Bun's test results. It has no way to add a reporter, but writes a JUnit file when the run is over: from that come the lines
//! that the other runners' reporters write as they go ([`super::Reader`]).

use std::{fs::File, io::{Read, Write}, path::{Path, PathBuf}};

use super::{RUN_LIMIT, java::{cut, lost, push}};
use crate::run_config::javascript::tests::{APART, within};

/// The most shown of a test's message.
const MESSAGE: usize = 64 << 10;

/// Where Bun's results are, and where they go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BunTap {
    /// The run's report.
    pub file: PathBuf,
    /// The file Bun writes.
    pub xml: PathBuf,
    pub cwd: PathBuf,
    /// The test files that were asked for, from `cwd`.
    pub files: Vec<String>,
    /// The names of the tests that were: Bun lists all the others as skipped.
    pub names: Vec<String>,
}

impl BunTap {
    pub(super) fn end(&self) -> std::io::Result<()> {
        let mut text = Vec::new();
        // One that was stopped has written nothing.
        let Ok(file) = File::open(&self.xml) else { return Ok(()) };
        file.take(RUN_LIMIT).read_to_end(&mut text)?;
        let mut out = Vec::new();
        self.read(&String::from_utf8_lossy(&text), &mut out);
        File::options().create(true).append(true).open(&self.file)?.write_all(&out)
    }

    /// Writes the results in `xml` to `out`.
    fn read(&self, xml: &str, out: &mut Vec<u8>) {
        let Ok(document) = roxmltree::Document::parse(xml) else { return lost(out) };
        let mut seen: Vec<&str> = Vec::new();
        for case in document.descendants().filter(|n| n.has_tag_name("testcase")) {
            // The outermost suite is the file.
            let mut suites: Vec<_> = case.ancestors().filter(|n| n.has_tag_name("testsuite")).filter_map(|n| n.attribute("name")).collect();
            let top = suites.pop();
            let Some(file) = case.attribute("file").or(top) else { continue };
            if !seen.contains(&file) { seen.push(file) }
            suites.reverse();
            let title = case.attribute("name").unwrap_or_default();
            // What fails around a suite's tests has no line, and no name of its own.
            let line = |n: roxmltree::Node| n.attribute("line").and_then(|l| l.parse::<u32>().ok());
            let around = line(case).is_none() && title == "(unnamed)";
            let name = suites.iter().copied().chain((!around).then_some(title)).collect::<Vec<_>>().join(APART);
            let failure = case.children().find(|n| n.has_tag_name("failure") || n.has_tag_name("error"));
            let skipped = case.children().find(|n| n.has_tag_name("skipped"));
            if skipped.is_some() && !self.names.is_empty() && !self.names.iter().any(|of| within(&name, of)) { continue }
            let status = match (failure, skipped) {
                (Some(f), _) if f.attribute("type") == Some("AssertionError") => "failed",
                (Some(_), _) => "error",
                (_, Some(s)) if s.attribute("message") == Some("TODO") => "pending",
                (_, Some(_)) => "skipped",
                _ => "passed",
            };
            let text = failure.and_then(|f| f.text()).unwrap_or_default();
            // Before 1.4 it does not say what is wrong.
            let message = failure.and_then(|f| f.attribute("message")).map(|m| cut(m.trim(), MESSAGE)).filter(|m| !m.is_empty());
            let (expected, actual) = message.as_deref().and_then(values).unzip();
            let name = if name.is_empty() { format!("{file}: did not load") } else { name };
            push(out, &serde_json::json!({"event": "example", "file": file, "name": name, "line": line(case).or_else(|| case.parent().and_then(line)).unwrap_or(1), "status": status,
                "extent": if around { "package" } else { "test" }, "duration": case.attribute("time").and_then(|t| t.parse::<f64>().ok()).unwrap_or_default(), "message": message,
                "kind": expected.as_ref().map(|_| "text"), "expected": expected, "actual": actual, "backtrace": self.frames(text)}));
        }
        // It leaves out a file it cannot load.
        for file in self.files.iter().filter(|f| self.names.is_empty() && !seen.contains(&f.trim_start_matches("./"))) {
            let Ok(text) = std::fs::read_to_string(self.cwd.join(file)) else { continue };
            if !["test", "it"].iter().any(|call| text.contains(&format!("{call}("))) { continue }
            let file = file.trim_start_matches("./");
            push(out, &serde_json::json!({"event": "example", "file": file, "name": format!("{file}: did not load"), "line": 1, "status": "error", "extent": "package", "message": "The run's tab says why"}));
        }
    }

    /// The project's own places in the end of a failure's text: `at total (src/cart.ts:12:5)`.
    fn frames(&self, text: &str) -> Vec<serde_json::Value> {
        text.lines().filter_map(|line| {
            let place = line.trim_start().strip_prefix("at ")?;
            let (label, place) = place.strip_suffix(')').and_then(|p| p.rsplit_once(" (")).unwrap_or(("", place));
            let (rest, column) = place.rsplit_once(':')?;
            column.parse::<u32>().ok()?;
            let (file, line) = rest.rsplit_once(':')?;
            let line: u32 = line.parse().ok()?;
            (!Path::new(file).components().any(|c| c.as_os_str() == "node_modules") && self.cwd.join(file).is_file()).then(|| serde_json::json!({"file": file, "line": line, "label": label}))
        }).take(50).collect()
    }
}

/// The two values a message shows: each on lines of its own, or as a list of lines with those that differ marked.
fn values(message: &str) -> Option<(String, String)> {
    if let Some((_, both)) = message.split_once("\nExpected: ") {
        let (expected, actual) = both.split_once("\nReceived: ")?;
        return Some((expected.trim_end().to_owned(), actual.trim_end().to_owned()));
    }
    let list = message.split_once("\n\n")?.1.split_once("\n\n- Expected  - ")?.0;
    let side = |other: char| list.lines().filter(|l| !l.starts_with(other) && !l.starts_with("@@")).map(|l| l.get(2..).unwrap_or_default()).collect::<Vec<_>>().join("\n");
    Some((side('+'), side('-')))
}
