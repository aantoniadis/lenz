//! The results of GoogleTest and Catch2. Both write an XML file when a program is over; from that come the lines that the
//! other runners' reporters write as they go ([`super::Reader`]). GoogleTest's own text says which test runs, for a program
//! that ends in the middle of one: its file is missing then.

use std::{collections::HashSet, fs::File, io::{Read, Write}, path::{Path, PathBuf}};

use roxmltree::Node;
use serde_json::{Value, json};

use super::{RUN_LIMIT, cargo::plain, java::{cut, lost, push}};
use crate::run_config::cpp::tests::{places, within};

/// The most shown of a test's message.
const MESSAGE: usize = 64 << 10;
/// The longest line of the program's text that is read.
const LINE: usize = 4 << 10;

/// A test as its file has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CppCase {
    pub name: String,
    pub file: PathBuf,
    pub line: u32,
}

/// Where the results of a run of C++ tests are, and where they go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CppTap {
    /// The run's report.
    pub file: PathBuf,
    /// The folder of the files that the programs write, `1.xml` the first one's.
    pub folder: PathBuf,
    pub cwd: PathBuf,
    /// The tests of the files that were asked for.
    pub cases: Vec<CppCase>,
}

/// Reads one run.
pub struct CppText {
    tap: CppTap,
    out: File,
    line: Vec<u8>,
    /// The project's folder without links, when that is another path.
    real: Option<PathBuf>,
    /// Those with a result.
    done: HashSet<String>,
    /// What the text said of tests whose place is not known: that one began, or passed in so many seconds.
    apart: Vec<(String, Option<f64>)>,
}

/// The most of them.
const APART: usize = 20_000;

impl CppText {
    pub(super) fn new(tap: &CppTap) -> std::io::Result<Self> {
        Ok(Self { out: File::options().create(true).append(true).open(&tap.file)?, real: std::fs::canonicalize(&tap.cwd).ok().filter(|real| *real != tap.cwd), tap: tap.clone(), line: Vec::new(), done: HashSet::new(), apart: Vec::new() })
    }

    pub(super) fn read(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if self.line.len() < LINE { self.line.extend(part.iter().take(LINE)) }
            if !part.ends_with(b"\n") { break }
            let line = std::mem::take(&mut self.line);
            self.said(&String::from_utf8_lossy(&line))?;
        }
        Ok(())
    }

    /// `[ RUN      ] Cart.Adds`, then `[       OK ] Cart.Adds (0 ms)`, or `[  FAILED  ] …`, after which the file says more.
    fn said(&mut self, line: &str) -> std::io::Result<()> {
        let line = plain(line);
        let Some((word, rest)) = line.trim().strip_prefix('[').and_then(|l| l.split_once(']')) else { return Ok(()) };
        let name = rest.split([',', '(']).next().unwrap_or_default().trim();
        let passed = match word.trim() {
            "RUN" => None,
            "OK" => Some(rest.rsplit_once('(').and_then(|(_, t)| t.strip_suffix(" ms)")?.parse::<f64>().ok()).unwrap_or_default() / 1000.0),
            _ => return Ok(()),
        };
        let mut out = Vec::new();
        match self.tap.cases.iter().find(|c| within(name, &c.name)) {
            Some(case) => if passed.is_none() || self.done.insert(name.to_owned()) { push(&mut out, &said(name, case, passed)) },
            None => if self.apart.len() < APART { self.apart.push((name.to_owned(), passed)) },
        }
        self.out.write_all(&out)
    }

    pub(super) fn end(&mut self) -> std::io::Result<()> {
        let mut out = Vec::new();
        // A program that crashed wrote none.
        let mut numbers: Vec<u32> = std::fs::read_dir(&self.tap.folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".xml")?.parse().ok()).collect();
        numbers.sort_unstable();
        for number in numbers {
            let Ok(file) = File::open(self.tap.folder.join(format!("{number}.xml"))) else { continue };
            let mut text = Vec::new();
            file.take(RUN_LIMIT).read_to_end(&mut text)?;
            self.file(&String::from_utf8_lossy(&text), &mut out);
        }
        let apart: Vec<_> = std::mem::take(&mut self.apart).into_iter().filter(|(name, _)| !self.done.contains(name)).collect();
        if !apart.is_empty() {
            let cases = places(&self.tap.cwd, &apart.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>());
            for (name, passed) in &apart {
                if let Some(case) = cases.iter().find(|c| within(name, &c.name)) { push(&mut out, &said(name, case, *passed)) }
            }
        }
        // They are read once.
        let _ = std::fs::remove_dir_all(&self.tap.folder);
        self.out.write_all(&out)
    }

    /// Writes the results in one program's `xml` to `out`.
    fn file(&mut self, xml: &str, out: &mut Vec<u8>) {
        // A program that crashed has begun its file and not finished it.
        if xml.trim().is_empty() { return }
        let Ok(document) = roxmltree::Document::parse(xml) else { return lost(out) };
        for case in document.descendants() {
            let found = match case.tag_name().name() { "testcase" => self.google(case), "TestCase" => self.catch(case), _ => None };
            if let Some((name, event)) = found && self.done.insert(name) { push(out, &event) }
        }
    }

    /// The compiler writes real paths into a program: a project that was opened by a link has them by the link.
    fn path(&self, file: &str) -> PathBuf {
        let path = crate::run_config::normal(&self.tap.cwd.join(file));
        match self.real.as_ref().and_then(|real| path.strip_prefix(real).ok()) { Some(rel) => self.tap.cwd.join(rel), None => path }
    }

    /// The project's own place, as a failure names it.
    fn frame(&self, file: &str, line: u32) -> Option<Value> {
        let path = self.path(file);
        path.is_file().then(|| json!({"file": path, "line": line, "label": ""}))
    }

    fn google(&self, case: Node) -> Option<(String, Value)> {
        let of = |name: &str| case.attribute(name);
        // `notrun`: it is disabled.
        if of("status") != Some("run") { return None }
        let name = format!("{}.{}", of("classname")?, of("name")?);
        // Before 1.12 the file does not say where a test is.
        let own = self.tap.cases.iter().find(|c| within(&name, &c.name));
        let (file, line) = of("file").map(|f| self.path(f)).zip(of("line").and_then(|l| l.parse::<u32>().ok())).or_else(|| own.map(|c| (c.file.clone(), c.line)))?;
        let failures: Vec<&str> = case.children().filter(|n| n.has_tag_name("failure")).filter_map(|n| n.attribute("message")).collect();
        // A failure begins with its place: `/shop/cart_test.cpp:12`, or `unknown file`.
        let parts = failures.iter().map(|f| f.split_once('\n').unwrap_or(("", f)));
        let backtrace: Vec<Value> = parts.clone().filter_map(|(at, _)| { let (file, line) = at.rsplit_once(':')?; self.frame(file, line.parse().ok()?) }).take(50).collect();
        let message = parts.map(|(_, m)| m.trim_end()).collect::<Vec<_>>().join("\n\n");
        let (expected, actual) = failures.first().and_then(|f| google_values(f)).unzip();
        let threw = failures.first().is_some_and(|f| f.contains("C++ exception"));
        let status = match (failures.is_empty(), of("result")) { (false, _) if threw => "error", (false, _) => "failed", (_, Some("skipped")) => "skipped", _ => "passed" };
        let event = json!({"event": "example", "file": file, "name": name, "line": line, "status": status, "duration": of("time").and_then(|t| t.trim_end_matches('s').parse::<f64>().ok()).unwrap_or_default(),
            "message": (!message.is_empty()).then(|| cut(&message, MESSAGE)), "kind": expected.as_ref().map(|_| "text"), "expected": expected, "actual": actual, "backtrace": backtrace});
        Some((name, event))
    }

    fn catch(&self, case: Node) -> Option<(String, Value)> {
        let name = case.attribute("name")?.to_owned();
        let place = |n: Node| Some((n.attribute("filename")?.to_owned(), n.attribute("line")?.parse::<u32>().ok()?));
        let (file, line) = place(case)?;
        let text = |n: Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(|t| outdent(t).to_owned()).unwrap_or_default();
        let (mut messages, mut backtrace, mut values, mut error) = (Vec::new(), Vec::new(), None, false);
        for n in case.descendants() {
            let said = match n.tag_name().name() {
                "Expression" if n.attribute("success") == Some("false") => {
                    let (own, expanded) = (text(n, "Original"), text(n, "Expanded"));
                    if values.is_none() { values = Some(catch_values(&expanded)) }
                    // The sections it is in, the outermost first.
                    let sections: Vec<&str> = n.ancestors().filter(|a| a.has_tag_name("Section")).filter_map(|a| a.attribute("name")).collect();
                    let inside = if sections.is_empty() { String::new() } else { format!("{}\n", sections.into_iter().rev().collect::<Vec<_>>().join(" › ")) };
                    let thrown = n.children().find(|c| c.has_tag_name("Exception")).and_then(|c| c.text()).map(|t| format!("\nIt threw: {}", t.trim())).unwrap_or_default();
                    let with = if own == expanded || !thrown.is_empty() { String::new() } else { format!("\nwith {expanded}") };
                    format!("{inside}{}( {own} ){with}{thrown}", n.attribute("type").unwrap_or_default())
                }
                "Exception" if !n.parent().is_some_and(|p| p.has_tag_name("Expression")) => { error = true; format!("It threw: {}", n.text().unwrap_or_default().trim()) }
                "FatalErrorCondition" => { error = true; format!("It ended the program: {}", n.text().unwrap_or_default().trim()) }
                "Failure" => n.text().unwrap_or_default().trim().to_owned(),
                _ => continue,
            };
            messages.push(said);
            backtrace.extend(place(n).and_then(|(file, line)| self.frame(&file, line)));
        }
        backtrace.truncate(50);
        let result = case.children().find(|n| n.has_tag_name("OverallResult"));
        let skipped = result.and_then(|r| r.attribute("skips")).is_some_and(|n| n != "0");
        let passed = result.is_some_and(|r| r.attribute("success") == Some("true"));
        let status = if passed && skipped { "skipped" } else if passed { "passed" } else if error { "error" } else { "failed" };
        // One that may fail says what failed too.
        let (expected, actual) = values.flatten().filter(|_| !passed).unzip();
        let message = (!passed && !messages.is_empty()).then(|| cut(&messages.join("\n\n"), MESSAGE));
        let event = json!({"event": "example", "file": self.path(&file), "name": name, "line": line, "status": status, "duration": result.and_then(|r| r.attribute("durationInSeconds")).and_then(|t| t.parse::<f64>().ok()).unwrap_or_default(),
            "message": message, "kind": expected.as_ref().map(|_| "text"), "expected": expected, "actual": actual, "backtrace": if passed { Vec::new() } else { backtrace }});
        Some((name, event))
    }
}

/// That the test `name` of `case` began, or that it passed in so many seconds.
fn said(name: &str, case: &CppCase, passed: Option<f64>) -> Value {
    match passed {
        None => json!({"event": "begin", "file": case.file, "line": case.line, "name": name}),
        Some(time) => json!({"event": "example", "file": case.file, "name": name, "line": case.line, "status": "passed", "duration": time}),
    }
}

/// `text` without the line's end and the blanks that the XML's own form put around it.
fn outdent(text: &str) -> &str { text.trim() }

/// The two values of an `EXPECT_EQ`: the one written in the code as it is, or the second, is the expected one.
fn google_values(failure: &str) -> Option<(String, String)> {
    let mut lines = failure.split_once("\nExpected equality of these values:\n")?.1.lines().peekable();
    let mut value = || {
        let own = lines.next()?.strip_prefix("  ")?;
        let is = lines.next_if(|l| l.starts_with("    Which is: ")).and_then(|l| l.strip_prefix("    Which is: "));
        Some((written(is.unwrap_or(own)), is.is_none()))
    };
    let ((first, literal), (second, other)) = (value()?, value()?);
    Some(if literal && !other { (first, second) } else { (second, first) })
}

/// The two sides of `"cup" == "mug"`, the second being the expected one.
fn catch_values(expanded: &str) -> Option<(String, String)> {
    let mut sides = expanded.split(" == ");
    let (Some(actual), Some(expected), None) = (sides.next(), sides.next(), sides.next()) else {
        let (actual, expected) = expanded.split_once("\n==\n")?;
        return Some((written(expected.trim()), written(actual.trim())));
    };
    Some((written(expected.trim()), written(actual.trim())))
}

/// A value as text: a string without its quotes, its lines apart.
fn written(value: &str) -> String {
    match value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        Some(inner) => inner.replace("\\n", "\n").replace("\\t", "\t").replace("\\\"", "\"").replace("\\\\", "\\"),
        None => value.to_owned(),
    }
}

/// Makes `folder` new for a run's files.
pub(crate) fn fresh(folder: &Path) -> std::io::Result<()> {
    if folder.exists() { std::fs::remove_dir_all(folder)? }
    std::fs::create_dir_all(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cases: &[(&str, u32)], said: &str, xml: &[&str]) -> Vec<Value> {
        let d = tempfile::tempdir().unwrap();
        for file in ["cart_test.cpp", "price_tests.cpp"] { std::fs::write(d.path().join(file), "").unwrap() }
        let tap = CppTap { file: d.path().join("run.jsonl"), folder: d.path().join("run.jsonl.d"), cwd: d.path().into(), cases: cases.iter().map(|(name, line)| CppCase { name: (*name).into(), file: d.path().join("cart_test.cpp"), line: *line }).collect() };
        fresh(&tap.folder).unwrap();
        for (i, text) in xml.iter().enumerate() { std::fs::write(tap.folder.join(format!("{}.xml", i + 1)), text.replace("ROOT", &d.path().to_string_lossy())).unwrap() }
        let mut text = CppText::new(&tap).unwrap();
        for part in said.as_bytes().chunks(7) { text.read(part).unwrap() }
        text.end().unwrap();
        assert!(!tap.folder.exists());
        let root = d.path().to_string_lossy().into_owned();
        std::fs::read_to_string(&tap.file).unwrap().lines().map(|l| serde_json::from_str(&l.replace(&root, "ROOT")).unwrap()).collect()
    }

    fn has(event: &Value, wanted: Value) {
        for (key, value) in wanted.as_object().unwrap() { assert_eq!(&event[key], value, "{key} of {event:#}") }
    }

    const GOOGLE: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<testsuites tests="5"><testsuite name="CartTest">
<testcase name="Total" file="ROOT/cart_test.cpp" line="5" status="run" result="completed" time="0.25" classname="CartTest" />
<testcase name="Wrong" file="ROOT/cart_test.cpp" line="10" status="run" result="completed" time="0." classname="CartTest">
<failure message="ROOT/cart_test.cpp:12&#x0A;Expected equality of these values:&#x0A;  cart.total()&#x0A;    Which is: 3.5&#x0A;  4.0&#x0A;    Which is: 4&#x0A;a total&#x0A;" type=""></failure>
<failure message="ROOT/cart_test.cpp:13&#x0A;Expected: x&#x0A;" type=""></failure></testcase>
<testcase name="DISABLED_Old" file="ROOT/cart_test.cpp" line="28" status="notrun" result="suppressed" classname="CartTest" />
<testcase name="Skipped" file="ROOT/cart_test.cpp" line="17" status="run" result="skipped" time="0." classname="Fix"><skipped message="x"></skipped></testcase>
<testcase name="Throws" file="ROOT/cart_test.cpp" line="18" status="run" result="completed" time="0." classname="Fix"><failure message="unknown file&#x0A;C++ exception with description &quot;no&quot; thrown in the test body.&#x0A;" type=""></failure></testcase>
<testcase name="Small/2" file="ROOT/cart_test.cpp" line="21" status="run" result="completed" time="0." classname="Some/Sizes" />
<testcase name="Old" status="run" time="0" classname="CartTest" />
</testsuite></testsuites>"##;

    #[test]
    fn googletests_file_says_the_results() {
        let all = run(&[("CartTest.Old", 40)], "", &[GOOGLE]);
        assert_eq!(all.iter().map(|e| (e["name"].as_str().unwrap(), e["status"].as_str().unwrap(), e["line"].as_u64().unwrap())).collect::<Vec<_>>(),
            [("CartTest.Total", "passed", 5), ("CartTest.Wrong", "failed", 10), ("Fix.Skipped", "skipped", 17), ("Fix.Throws", "error", 18), ("Some/Sizes.Small/2", "passed", 21), ("CartTest.Old", "passed", 40)]);
        has(&all[0], json!({"file": "ROOT/cart_test.cpp", "duration": 0.25, "message": null}));
        has(&all[1], json!({"message": "Expected equality of these values:\n  cart.total()\n    Which is: 3.5\n  4.0\n    Which is: 4\na total\n\nExpected: x", "expected": "4", "actual": "3.5", "kind": "text",
            "backtrace": [{"file": "ROOT/cart_test.cpp", "line": 12, "label": ""}, {"file": "ROOT/cart_test.cpp", "line": 13, "label": ""}]}));
        has(&all[3], json!({"backtrace": [], "message": "C++ exception with description \"no\" thrown in the test body."}));
    }

    #[cfg(unix)]
    #[test]
    fn a_project_behind_a_link_keeps_its_own_paths() {
        let d = tempfile::tempdir().unwrap();
        let (real, link) = (d.path().canonicalize().unwrap().join("real"), d.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut text = CppText::new(&CppTap { file: d.path().join("run.jsonl"), cwd: link.clone(), ..CppTap::default() }).unwrap();
        let mut out = Vec::new();
        text.file(&GOOGLE.replace("ROOT", &real.to_string_lossy()), &mut out);
        assert!(String::from_utf8(out).unwrap().lines().all(|l| serde_json::from_str::<Value>(l).unwrap()["file"] == json!(link.join("cart_test.cpp"))));
    }

    #[test]
    fn a_program_that_ends_in_a_test_says_which() {
        let said = "[----------] 2 tests from CartTest\r\n\x1b[0;32m[ RUN      ] \x1b[mCartTest.Total\r\n\x1b[0;32m[       OK ] \x1b[mCartTest.Total (120 ms)\r\n[ RUN      ] CartTest.Dies\r\nfree(): invalid pointer\r\nAborted\r\n";
        let all = run(&[("CartTest.Total", 5), ("CartTest.Dies", 9)], said, &["", ""]);
        assert_eq!(all, [json!({"event": "begin", "file": "ROOT/cart_test.cpp", "line": 5, "name": "CartTest.Total"}),
            json!({"event": "example", "file": "ROOT/cart_test.cpp", "line": 5, "name": "CartTest.Total", "status": "passed", "duration": 0.12}),
            json!({"event": "begin", "file": "ROOT/cart_test.cpp", "line": 9, "name": "CartTest.Dies"})]);
        // The programs after one that wrote no file have theirs.
        let d = tempfile::tempdir().unwrap();
        let tap = CppTap { file: d.path().join("run.jsonl"), folder: d.path().join("run.jsonl.d"), cwd: d.path().into(), cases: Vec::new() };
        fresh(&tap.folder).unwrap();
        for number in [2, 10] { std::fs::write(tap.folder.join(format!("{number}.xml")), GOOGLE.replace("Total", &format!("Total{number}"))).unwrap() }
        CppText::new(&tap).unwrap().end().unwrap();
        let text = std::fs::read_to_string(&tap.file).unwrap();
        assert!(text.find("Total2").unwrap() < text.find("Total10").unwrap());
        // The file does not repeat what the text said.
        let all = run(&[("CartTest.Total", 5)], "[       OK ] CartTest.Total (0 ms)\n", &[GOOGLE]);
        assert_eq!(all.iter().filter(|e| e["name"] == "CartTest.Total").count(), 1);
    }

    #[test]
    fn catch2s_file_says_the_results() {
        let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<Catch2TestRun name="t">
  <TestCase name="throws" filename="ROOT/price_tests.cpp" line="17">
    <Exception filename="ROOT/price_tests.cpp" line="17">
      no
    </Exception>
    <OverallResult success="false" skips="0"/>
  </TestCase>
  <TestCase name="skips" filename="ROOT/price_tests.cpp" line="18"><Skip filename="ROOT/price_tests.cpp" line="18">later</Skip><OverallResult success="true" skips="1"/></TestCase>
  <TestCase name="typed - int" filename="ROOT/price_tests.cpp" line="19"><OverallResult success="true" skips="0" durationInSeconds="0.5"/></TestCase>
  <TestCase name="prices, added" filename="ROOT/price_tests.cpp" line="6">
    <Section name="one more" filename="ROOT/price_tests.cpp" line="9">
      <Expression success="false" type="CHECK" filename="ROOT/price_tests.cpp" line="11">
        <Original>
          cart.items[1].name == "mug"
        </Original>
        <Expanded>
          "cup" == "mug"
        </Expanded>
      </Expression>
      <Expression success="false" type="REQUIRE" filename="ROOT/price_tests.cpp" line="12"><Original>f()</Original><Expanded>f()</Expanded><Exception filename="ROOT/price_tests.cpp" line="12">bad</Exception></Expression>
    </Section>
    <Failure filename="ROOT/price_tests.cpp" line="14">by hand</Failure>
    <OverallResult success="false" skips="0"/>
  </TestCase>
  <TestCase name="dies" filename="price_tests.cpp" line="30"><FatalErrorCondition filename="ROOT/price_tests.cpp" line="31">SIGSEGV - Segmentation violation signal</FatalErrorCondition><OverallResult success="false"/></TestCase>
</Catch2TestRun>"##;
        let all = run(&[], "", &[GOOGLE, xml, "<broken"]);
        let all = &all[5..];
        assert_eq!(all.iter().map(|e| (e["name"].as_str().unwrap_or("-"), e["status"].as_str().unwrap_or("-"))).collect::<Vec<_>>(),
            [("throws", "error"), ("skips", "skipped"), ("typed - int", "passed"), ("prices, added", "failed"), ("dies", "error"), ("-", "-")]);
        has(&all[0], json!({"message": "It threw: no", "line": 17, "backtrace": [{"file": "ROOT/price_tests.cpp", "line": 17, "label": ""}]}));
        has(&all[2], json!({"duration": 0.5}));
        has(&all[3], json!({"message": "one more\nCHECK( cart.items[1].name == \"mug\" )\nwith \"cup\" == \"mug\"\n\none more\nREQUIRE( f() )\nIt threw: bad\n\nby hand", "expected": "mug", "actual": "cup", "kind": "text"}));
        has(&all[4], json!({"file": "ROOT/price_tests.cpp", "message": "It ended the program: SIGSEGV - Segmentation violation signal"}));
        assert_eq!(all[5]["event"], "lost");
    }

    #[test]
    fn compared_values_are_told_apart() {
        let of = |text: &str| google_values(&format!("a.cpp:1\nExpected equality of these values:\n{text}"));
        assert_eq!(of("  \"mug\"\n  name\n    Which is: \"cu\\np\"\n"), Some(("mug".into(), "cu\np".into())), "what is written in the test is expected");
        assert_eq!(of("  name\n    Which is: \"cup\"\n  \"mug\"\n"), Some(("mug".into(), "cup".into())));
        assert_eq!(of("  1\n  2\n"), Some(("2".into(), "1".into())));
        assert_eq!((of("  a\n"), google_values("a.cpp:1\nExpected: (a) < (b)")), (None, None));
        assert_eq!(catch_values("\"a\nb\"\n==\n\"a\nc\""), Some(("a\nc".into(), "a\nb".into())));
        for text in ["3 < 3", "a == b == c", "false"] { assert_eq!(catch_values(text), None, "{text}") }
    }
}
