//! Blood's test results. `blood test --json` tells them all when the run is over: from that come the lines that the other
//! runners' reporters write as they go ([`super::Reader`]). It names no test's file: the project's sources say where each is.

use std::{collections::HashMap, fs::File, io::{Read, Write}, path::{Path, PathBuf}};

use lenz_content::highlight::blood_namespace;
use serde::Deserialize;
use serde_json::json;

use super::{RUN_LIMIT, java::{cut, lost, push}};
use crate::run_config::blood::{PACKAGE, WORKSPACE, sources, tests::tests_in, text};

/// The most shown of a test's message.
const MESSAGE: usize = 64 << 10;

/// Where Blood's results are, and where they go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BloodTap {
    /// The run's report.
    pub file: PathBuf,
    /// The file Blood writes.
    pub json: PathBuf,
    pub cwd: PathBuf,
    /// The files that were asked for.
    pub files: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct Results {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    exclusions: Vec<Refused>,
    #[serde(default)]
    refusals: Vec<Refused>,
}

/// A test that was chosen.
#[derive(Deserialize)]
struct Choice {
    name: String,
    /// Why it does not compile, else empty.
    #[serde(default)]
    refusal: String,
    observation: Option<Observation>,
}

#[derive(Deserialize)]
struct Observation {
    stop: String,
    #[serde(default)]
    detail: String,
}

/// A test that was left out, or the whole run (`request`).
#[derive(Deserialize)]
struct Refused {
    name: String,
    why: String,
}

impl BloodTap {
    pub(super) fn end(&self) -> std::io::Result<()> {
        let mut text = Vec::new();
        // One that was stopped has written nothing.
        let Ok(file) = File::open(&self.json) else { return Ok(()) };
        file.take(RUN_LIMIT).read_to_end(&mut text)?;
        let mut out = Vec::new();
        if !text.is_empty() { self.read(&text, &mut out) }
        File::options().create(true).append(true).open(&self.file)?.write_all(&out)
    }

    /// Writes the results in `text` to `out`.
    fn read(&self, text: &[u8], out: &mut Vec<u8>) {
        let Ok(results) = serde_json::from_slice::<Results>(text) else { return lost(out) };
        let top = self.top();
        let names = results.choices.iter().map(|c| &c.name).chain(results.exclusions.iter().chain(&results.refusals).map(|r| &r.name)).map(String::as_str).collect();
        let places = self.places(names, &top);
        let mut write = |name: &str, status: &str, why: &str| {
            let at = Place::of(why);
            let own = at.as_ref().map(|at| (top.join(at.file), at.line)).filter(|(file, _)| file.is_file());
            let whole = name == "request";
            let (file, line) = match places.get(name) {
                Some((file, line)) => (file.clone(), *line),
                // What keeps the run from beginning is said at its place.
                None => own.clone().or_else(|| Some((self.files.first()?.clone(), 1))).unwrap_or_else(|| (top.join(PACKAGE), 1)),
            };
            let shown = if whole { format!("{}: did not load", file.strip_prefix(&top).unwrap_or(&file).display()) } else { name.to_owned() };
            let (message, values) = match &at { Some(at) if status == "failed" || !at.refused => at.message(why), _ => (why.trim_end().to_owned(), None) };
            let (actual, expected) = values.unzip();
            push(out, &json!({"event": "example", "file": file, "name": shown, "line": line, "status": status, "extent": if whole { "package" } else { "test" },
                "message": Some(cut(&message, MESSAGE)).filter(|m| !m.is_empty()), "kind": expected.as_ref().map(|_| "text"), "expected": expected, "actual": actual,
                "backtrace": own.map(|(file, line)| json!({"file": file, "line": line, "label": ""})).into_iter().collect::<Vec<_>>()}));
        };
        for c in &results.choices {
            match &c.observation {
                Some(o) if o.stop == "Complete" => write(&c.name, "passed", ""),
                Some(o) if o.detail.starts_with(FAILURE) => write(&c.name, "failed", &o.detail),
                Some(o) => write(&c.name, "error", if o.detail.is_empty() { &o.stop } else { &o.detail }),
                None if !c.refusal.is_empty() => write(&c.name, "error", &c.refusal),
                None => {}
            }
        }
        for r in &results.exclusions { write(&r.name, "skipped", &r.why) }
        // Those of chosen tests are said with them.
        for r in results.refusals.iter().filter(|r| !results.choices.iter().any(|c| c.name == r.name)) { write(&r.name, "error", &r.why) }
    }

    /// The folder that Blood's own paths start from: the workspace's, else the package's.
    fn top(&self) -> PathBuf {
        let above = |file: &str| self.cwd.ancestors().find(|d| d.join(file).is_file());
        above(WORKSPACE).or_else(|| above(PACKAGE)).unwrap_or(&self.cwd).to_path_buf()
    }

    /// The file and line of each of `missing`, by its name. The files that were asked for are read first, the others of the
    /// project as long as a name has no place.
    fn places(&self, mut missing: Vec<&str>, top: &Path) -> HashMap<String, (PathBuf, u32)> {
        let mut found = HashMap::new();
        missing.retain(|name| *name != "request");
        let mut look = |file: &Path, missing: &mut Vec<&str>| {
            let text = text(file);
            let of = |name: &str| text.lines().filter_map(blood_namespace).any(|space| name.strip_prefix(space).is_some_and(|rest| rest.starts_with('.')));
            if !missing.iter().any(|name| of(name)) { return }
            for test in tests_in(text) {
                let Some(at) = missing.iter().position(|name| *name == test.name) else { continue };
                missing.swap_remove(at);
                found.insert(test.name, (file.to_path_buf(), test.first_line + 1));
            }
        };
        for file in &self.files { look(file, &mut missing) }
        if !missing.is_empty() { for file in sources(top) { if missing.is_empty() { break } look(&file, &mut missing) } }
        found
    }
}

const FAILURE: &str = "blood failure: ";

/// Where Blood says that something failed: `… in shop:shop.cart.adds (cart.blood:17)`, `… at cart.blood:27: …`.
struct Place<'a> {
    file: &'a str,
    line: u32,
    /// What stands before the place and the name in front of it, and what follows it.
    before: &'a str,
    after: &'a str,
    /// It does not compile.
    refused: bool,
}

impl<'a> Place<'a> {
    fn of(why: &'a str) -> Option<Self> {
        const END: &str = ".blood:";
        let refused = !why.starts_with("blood ");
        // A refusal names its file alone before its place.
        let (at, _) = why.match_indices(END).find(|(at, _)| why.get(at + END.len()..).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())))?;
        let (head, rest) = (why.get(..at + END.len() - 1)?, why.get(at + END.len()..)?);
        let start = [" at ", " ("].iter().filter_map(|mark| Some(head.rfind(mark)? + mark.len())).max()?;
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let (line, after) = rest.split_at(digits);
        let told = head.strip_prefix(FAILURE).or_else(|| head.strip_prefix("blood trap: ")).unwrap_or(head);
        Some(Self { file: head.get(start..)?, line: line.parse().ok()?, before: told.split(" in ").next().unwrap_or(told), after, refused })
    }

    /// What failed, without what the test's own place says, and the two values that differ.
    fn message(&self, why: &str) -> (String, Option<(String, String)>) {
        if self.refused { return (why.trim_end().to_owned(), None) }
        let after = self.after.trim_start_matches([')', ':']).split("\nbacktrace:").next().unwrap_or_default();
        let after = after.trim_matches([' ', '\n']);
        let message = if after.is_empty() { self.before.to_owned() } else { format!("{}: {after}", self.before) };
        (message, values(after).filter(|_| why.starts_with(FAILURE)))
    }
}

/// The left and the right of `"tea" != "cup"`, which Blood writes as they are: a text that holds the mark itself is not split.
fn values(text: &str) -> Option<(String, String)> {
    let one = |mark: &str| text.split_once(mark).filter(|(_, right)| !right.contains(mark));
    if let Some((left, right)) = one("\" != \"") { return Some((left.strip_prefix('"')?.to_owned(), right.strip_suffix('"')?.to_owned())) }
    let (left, right) = one(" != ")?;
    Some((left.to_owned(), right.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Event, Extent, Reader, Status};
    use crate::run_config::javascript::fixture::put;

    /// The results of `json`, from the package `shop` of a workspace.
    fn read(json: serde_json::Value, files: &[&str]) -> (tempfile::TempDir, Vec<super::super::Example>) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "workspace.blood", "Workspace {\n  members: [\"shop\"]\n}\n");
        put(root, "shop/package.blood", "Package {\n  name: \"shop\"\n}\n");
        put(root, "shop/cart.blood", "namespace shop.cart\n\ntest \"adds\" {\n  assert 1u64 == 2\n}\n\n@skip(\"later\")\ntest \"waits\" { }\n\nnamespace shop.other\ntest \"adds\" { }\n");
        put(root, "shop/src/tea.blood", "namespace shop.tea\ntest \"is \\\"hot\\\"\" { }\n");
        put(root, "out.json", &json.to_string());
        let tap = BloodTap { file: root.join("report.jsonl"), json: root.join("out.json"), cwd: root.join("shop"), files: files.iter().map(|f| root.join("shop").join(f)).collect() };
        tap.end().unwrap();
        let mut reader = Reader::new(tap.file);
        let events = reader.poll().unwrap();
        assert_eq!(reader.malformed(), 0);
        (d, events.into_iter().map(|e| if let Event::Example(e) = e { e } else { panic!("{e:?}") }).collect())
    }

    #[test]
    fn results_are_found_by_name() {
        let done = |stop: &str, detail: &str| json!({"stop": stop, "detail": detail, "engine": "native"});
        let (d, all) = read(json!({"exit_code": 1, "choices": [
            {"name": "shop.cart.adds", "refusal": "", "observation": done("Failed", "blood failure: assert failed in shop:shop.cart.adds (shop/cart.blood:4)\n1 != 2\n")},
            {"name": "shop.other.adds", "refusal": "", "observation": done("Failed", "blood trap: bounds_check in shop:shop.cart.nth at shop/cart.blood:3: index 9 out of bounds for len 0\nbacktrace:\n  #0 shop\n")},
            {"name": "shop.tea.is \"hot\"", "refusal": "", "observation": done("Complete", "")},
            {"name": "shop.tea.bad", "refusal": "[check] rejected type_mismatch: expected `()` (shop.tea.bad) at shop/src/tea.blood:2:21 (expr 1)\n --> shop/src/tea.blood:2:21\n", "observation": null},
        ], "exclusions": [{"name": "shop.cart.waits", "why": "later"}], "refusals": [{"name": "shop.tea.bad", "why": "said above"}, {"name": "shop.none", "why": "no matching tests"}]}), &["cart.blood"]);
        let rows: Vec<_> = all.iter().map(|e| (e.name.as_str(), e.file.strip_prefix(d.path()).unwrap().to_str().unwrap(), e.line, e.status, e.message.as_deref().unwrap_or(""), e.backtrace.first().map(|f| f.line))).collect();
        assert_eq!(rows, [("shop.cart.adds", "shop/cart.blood", 3, Status::Failed, "assert failed: 1 != 2", Some(4)), ("shop.other.adds", "shop/cart.blood", 11, Status::Error, "bounds_check: index 9 out of bounds for len 0", Some(3)),
            ("shop.tea.is \"hot\"", "shop/src/tea.blood", 2, Status::Passed, "", None),
            ("shop.tea.bad", "shop/src/tea.blood", 2, Status::Error, "[check] rejected type_mismatch: expected `()` (shop.tea.bad) at shop/src/tea.blood:2:21 (expr 1)\n --> shop/src/tea.blood:2:21", Some(2)),
            ("shop.cart.waits", "shop/cart.blood", 8, Status::Skipped, "later", None), ("shop.none", "shop/cart.blood", 1, Status::Error, "no matching tests", None)]);
        assert_eq!((all[0].actual.as_deref(), all[0].expected.as_deref(), all[1].expected.as_deref()), (Some("1"), Some("2"), None));
    }

    #[test]
    fn a_run_that_did_not_begin_says_where() {
        let why = "[load] rejected syntax_error: expected a newline (shop/cart.blood) at shop/cart.blood:4:18\n --> shop/cart.blood:4:18\n";
        let (d, all) = read(json!({"choices": [], "exclusions": [], "refusals": [{"name": "request", "why": why}]}), &[]);
        let e = &all[0];
        assert_eq!((all.len(), e.name.as_str(), e.file.clone(), e.line, e.status, e.extent), (1, "shop/cart.blood: did not load", d.path().join("shop/cart.blood"), 4, Status::Error, Extent::Package));
        // One without a place is the first file's, else the package's.
        let none = || json!({"refusals": [{"name": "request", "why": "the store is locked"}]});
        assert_eq!((read(none(), &["src/tea.blood"]).1[0].name.as_str(), read(none(), &[]).1[0].name.as_str()), ("shop/src/tea.blood: did not load", "package.blood: did not load"));
    }

    #[test]
    fn the_two_values_of_a_failure_are_taken_apart() {
        let both = |l: &str, r: &str| Some((l.to_owned(), r.to_owned()));
        for (text, of) in [("3 != 4", both("3", "4")), ("\"tea\" != \"cup\"", both("tea", "cup")), ("\"a\nb != \"q\"\" != \"a\nc\"", both("a\nb != \"q\"", "a\nc")), ("\"x\" == \"x\"", None), ("1 != 2 != 3", None), ("sum", None), ("", None)] { assert_eq!(values(text), of, "{text}") }
    }
}
