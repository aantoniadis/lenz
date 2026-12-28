//! Rattle's test results, read from the text of the run. Bazel shows what each target printed under its label, and there
//! `rattle_test` says each test's result. In the end Bazel says how each target went: one that did not build has no tests.

use std::{collections::HashMap, fs::File, io::Write, path::PathBuf};

use lenz_content::highlight::{TestItem, Want, detect, parse_with};
use serde_json::json;

use super::{cargo::plain, java::{cut, push}};
use crate::run_config::{blood::text, rattle::bazel::{package, rules, target}};

/// The most read of a line, and shown of a test's message.
const LINE: usize = 64 << 10;
const MESSAGE: usize = 64 << 10;

/// A run of `bazel test`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RattleTap {
    /// The run's report.
    pub file: PathBuf,
    pub cwd: PathBuf,
}

/// A test target, as far as its Bazel file says what it is.
struct Tested {
    label: String,
    /// The Bazel file and the target's line in it.
    file: PathBuf,
    line: u32,
    /// The crate's name, and the folder of its root module.
    of: String,
    src: PathBuf,
}

/// Reads such a run.
pub(crate) struct RattleText {
    tap: RattleTap,
    out: File,
    /// Results to write once the bytes at hand are read.
    pending: Vec<u8>,
    line: Vec<u8>,
    /// The target whose text the lines are.
    current: Option<Tested>,
    /// What came since the last result.
    said: String,
    /// The targets that said why they failed.
    failed: Vec<String>,
    /// The last words of those that did not name a test.
    last: HashMap<String, String>,
    tests: HashMap<PathBuf, Vec<TestItem>>,
}

const HEADER: &str = "==================== Test output for ";

impl RattleText {
    pub(crate) fn new(tap: &RattleTap) -> std::io::Result<Self> {
        let out = File::options().create(true).append(true).open(&tap.file)?;
        Ok(Self { tap: tap.clone(), out, pending: Vec::new(), line: Vec::new(), current: None, said: String::new(), failed: Vec::new(), last: HashMap::new(), tests: HashMap::new() })
    }

    pub(crate) fn read(&mut self, mut bytes: &[u8]) -> std::io::Result<()> {
        while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            let (line, rest) = bytes.split_at(end);
            self.keep(line);
            self.line_over();
            bytes = rest.get(1..).unwrap_or_default();
        }
        self.keep(bytes);
        self.write()
    }

    pub(crate) fn end(&mut self) -> std::io::Result<()> {
        self.line_over();
        self.write()
    }

    fn write(&mut self) -> std::io::Result<()> { self.out.write_all(&std::mem::take(&mut self.pending)) }

    fn keep(&mut self, bytes: &[u8]) {
        let room = LINE.saturating_sub(self.line.len()).min(bytes.len());
        self.line.extend_from_slice(bytes.get(..room).unwrap_or_default());
    }

    fn line_over(&mut self) {
        let line = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&line);
        let line = plain(&line);
        // Bazel draws its progress over itself.
        let line = line.trim_end_matches('\r');
        self.text(line.rsplit('\r').next().unwrap_or(line));
    }

    fn text(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix(HEADER) {
            // `//cart:cart_test:` or `//cart:cart_test (shard 1 of 2):`.
            let label = rest.split(" (").next().unwrap_or(rest).trim_end_matches(':');
            self.over();
            self.current = self.tested(label);
        } else if line.len() >= 40 && line.bytes().all(|b| b == b'=') {
            self.over();
        } else if line.starts_with("//") && let Some((label, how)) = line.split_once(' ') {
            self.ended(label, how.trim().trim_start_matches("(cached) "));
        } else if let Some(tested) = &self.current {
            let result = [("ok      ", "passed"), ("FAILED  ", "failed"), ("ignored ", "skipped")].iter().find_map(|(word, status)| Some((line.strip_prefix(word)?, *status)));
            // What a test printed itself does not begin with its crate.
            let Some((rest, status)) = result.filter(|(rest, _)| rest.strip_prefix(tested.of.as_str()).is_some_and(|r| r.starts_with("::"))) else {
                if self.said.len() < MESSAGE { self.said.push_str(line); self.said.push('\n') }
                return;
            };
            let (name, why) = rest.split_once(": ").unwrap_or((rest, ""));
            let (name, why) = (name.to_owned(), why.to_owned());
            self.example(&name, status, &why);
        }
    }

    /// The current target says no more.
    fn over(&mut self) {
        let said = std::mem::take(&mut self.said);
        if let Some(tested) = self.current.take() { self.last.insert(tested.label, said); }
    }

    fn example(&mut self, name: &str, status: &str, why: &str) {
        let said = std::mem::take(&mut self.said);
        let Some(tested) = &self.current else { return };
        if status == "failed" { self.failed.push(tested.label.clone()) }
        let (file, line, own) = place(&mut self.tests, tested, name).unwrap_or_else(|| (tested.file.clone(), tested.line, name.to_owned()));
        let message = (status == "failed").then(|| cut(format!("{why}\n{}", said.trim()).trim(), MESSAGE));
        push(&mut self.pending, &json!({"event": "example", "file": file, "line": line, "name": own, "status": status, "message": message}));
    }

    /// Bazel says how the target `label` went. A failure that no test has said is the target's own.
    fn ended(&mut self, label: &str, how: &str) {
        let bad = ["FAILED", "TIMEOUT", "NO STATUS", "INCOMPLETE", "REMOTE FAILURE"].iter().any(|word| how.starts_with(word));
        if !bad || self.failed.iter().any(|l| l == label) { return }
        let Some(tested) = self.tested(label) else { return };
        let said = self.last.get(label).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("The run's tab says why");
        let what = if how.starts_with("FAILED TO BUILD") || how.starts_with("NO STATUS") { "did not build" } else { "did not end" };
        push(&mut self.pending, &json!({"event": "example", "file": tested.file, "line": tested.line, "name": format!("{label}: {what}"), "status": "error", "extent": "package", "message": cut(said, MESSAGE)}));
    }

    fn tested(&self, label: &str) -> Option<Tested> {
        let (dir, name) = target(label, &self.tap.cwd)?;
        let (_, file) = package(&dir).filter(|(own, _)| *own == dir)?;
        let rule = rules(&text(&file)).into_iter().find(|r| r.name == name)?;
        let (home, of) = target(rule.of.as_deref()?, &dir)?;
        let root = package(&home).and_then(|(_, file)| rules(&text(&file)).into_iter().find(|r| r.name == of)?.root);
        let src = root.map_or_else(|| home.join("src"), |root| home.join(root.trim_start_matches(':')).parent().unwrap_or(&home).to_path_buf());
        Some(Tested { label: label.to_owned(), file, line: rule.line, of: of.split('.').next().unwrap_or(&of).to_owned(), src })
    }
}

/// The file and line of the test called `name` (`shop::cart::tests::adds`), and its name in that file.
fn place(tests: &mut HashMap<PathBuf, Vec<TestItem>>, tested: &Tested, name: &str) -> Option<(PathBuf, u32, String)> {
    let parts: Vec<&str> = name.split("::").skip(1).collect();
    // The innermost module that has a file holds it.
    (0..parts.len()).rev().find_map(|n| {
        let (modules, own) = parts.split_at_checked(n)?;
        let (own, folder) = (own.join("::"), modules.iter().fold(tested.src.clone(), |dir, part| dir.join(part)));
        let files = if modules.is_empty() { ["lib", "main", &tested.of].map(|n| folder.join(n)).to_vec() } else { vec![folder.clone(), folder.join("mod")] };
        files.into_iter().flat_map(|f| ["rt", "rs"].map(|e| f.with_extension(e))).find_map(|file| {
            let known = tests.entry(file.clone()).or_insert_with(|| {
                let text = text(&file);
                detect(&file, "").and_then(|l| parse_with(l, text.into(), Want { tests: true, ..Want::default() }, || true)).and_then(|s| s.tests).map(|t| t.items).unwrap_or_default()
            });
            known.iter().find(|t| t.name == own).map(|t| (file, t.first_line + 1, own.clone()))
        })
    })
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::javascript::fixture::put;

    /// The results that `text`, a run's, gives, and one that comes byte by byte.
    fn read(root: &std::path::Path, text: &str) -> Vec<String> {
        let of = |pieces: &mut dyn Iterator<Item = &[u8]>| {
            let file = root.join("report.jsonl");
            let _ = std::fs::remove_file(&file);
            let mut reader = RattleText::new(&RattleTap { file: file.clone(), cwd: root.join("cart") }).unwrap();
            for piece in pieces { reader.read(piece).unwrap() }
            reader.end().unwrap();
            std::fs::read_to_string(file).unwrap().lines().map(|l| {
                let e: serde_json::Value = serde_json::from_str(l).unwrap();
                format!("{}:{} {} {} {}", std::path::Path::new(e["file"].as_str().unwrap()).strip_prefix(root).unwrap().display(), e["line"], e["name"].as_str().unwrap(), e["status"].as_str().unwrap(), e["message"].as_str().unwrap_or("-"))
            }).collect::<Vec<_>>()
        };
        let whole = of(&mut std::iter::once(text.as_bytes()));
        assert_eq!(of(&mut text.as_bytes().chunks(1)), whole);
        whole
    }

    fn shop() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("MODULE.bazel", ""), ("cart/BUILD.bazel", "rattle_library(name = \"cart\")\n\nrattle_test(\n    name = \"cart_test\",\n    crate = \":cart\",\n)\n"),
            ("cart/src/lib.rt", "pub mod total;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() ensures { ⊤ } {}\n}\n"), ("cart/src/total.rt", "mod tests;\n#[test]\nfn sums() {}\n"), ("cart/src/total/tests.rs", "#[test]\n#[ignore]\nfn waits() {}\n"),
            ("odd/BUILD.bazel", "rattle_binary(name = \"odd\", root = \"odd.rt\")\nrattle_test(name = \"odd_test\", crate = \"odd\")\nrattle_test(name = \"far_test\", crate = \"//cart\")\n"), ("odd/odd.rt", "#[test]\nfn here() {}\n")] { put(d.path(), file, text) }
        d
    }

    #[test]
    fn each_test_has_its_result_at_its_place() {
        let d = shop();
        let text = "INFO: Found 2 test targets...\n\x1b[1A\x1b[K==================== Test output for //cart:cart_test:\nok      cart::tests::adds\nok      not::mine\npanicked at x\r\nFAILED  cart::total::sums: panicked\nignored cart::total::tests::waits\nFAILED  cart::made::by_macro: returned an error\n1 passed, 2 failed\n================================================================================\n\
            ==================== Test output for //odd:odd_test:\nok      odd::here\n================================================================================\n//cart:cart_test       FAILED in 1.2s\n  /x/test.log\n//odd:odd_test   (cached) PASSED in 0.1s\n";
        assert_eq!(read(d.path(), text), ["cart/src/lib.rt:6 tests::adds passed -", "cart/src/total.rt:3 sums failed panicked\nok      not::mine\npanicked at x", "cart/src/total/tests.rs:3 waits skipped -",
            "cart/BUILD.bazel:3 cart::made::by_macro failed returned an error", "odd/odd.rt:2 here passed -"]);
    }

    #[test]
    fn a_target_without_a_test_says_why() {
        let d = shop();
        let text = "==================== Test output for //odd:far_test (shard 1 of 2):\nthere are no tests\n================================================================================\n//cart:cart_test  FAILED TO BUILD\n//odd:far_test  FAILED in 0.1s\n//odd:odd_test NO STATUS\n//gone:x_test FAILED TO BUILD\n//cart:cart_test";
        assert_eq!(read(d.path(), text), ["cart/BUILD.bazel:3 //cart:cart_test: did not build error The run's tab says why", "odd/BUILD.bazel:3 //odd:far_test: did not end error there are no tests",
            "odd/BUILD.bazel:2 //odd:odd_test: did not build error The run's tab says why"]);
        assert_eq!(read(d.path(), "ERROR: no such package\n€"), Vec::<String>::new());
    }
}
