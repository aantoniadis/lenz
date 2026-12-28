//! Java's and Kotlin's test results: Gradle's, which a script of Lenz's writes test by test, and Maven's, from the files that Surefire
//! leaves for each class. The terminal's thread looks for new ones when the build has printed something, and writes each into
//! the run's report as Ruby's reporter does ([`super::Reader`]).

use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use lenz_content::highlight::{Language, TestItem, Want, parse_with};
use serde::Deserialize;

use super::{CHUNK, LINE_LIMIT, RUN_LIMIT, Status};
use crate::run_config::{java::builds, kotlin};

/// Where a Java build's results come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaTap {
    /// The run's report.
    pub file: PathBuf,
    pub from: JavaResults,
    /// The folders of the build's modules.
    pub modules: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JavaResults {
    /// The file that `lenz.gradle` writes each test's start and end to.
    Gradle(PathBuf),
    /// `target/surefire-reports` of each module: what is written there once the run began.
    Maven,
}

/// The most read of one of Surefire's files, and of a source file; and shown of a test's message and of each value.
const RESULTS: u64 = 16 << 20;
const SOURCE: u64 = 4 << 20;
const MESSAGE: usize = 64 << 10;
const VALUE: usize = 8 << 20;
/// The most frames of a failure.
const FRAMES: usize = 50;

/// How a failure's text gives its two values: before the first, between them, and after.
const VALUES: &[(&str, &str, &str)] = &[
    // JUnit 5, 4 and TestNG, then AssertJ and Hamcrest.
    ("expected: <", "> but was: <", ">"), ("expected:<", "> but was:<", ">"), ("expected [", "] but found [", "]"),
    ("expected: ", "\n but was: ", ""), ("Expected: ", "\n     but: ", ""),
];

pub(crate) struct JavaText {
    tap: JavaTap,
    out: File,
    since: SystemTime,
    looked: Option<Instant>,
    /// Something was printed since.
    printed: bool,
    /// Gradle's file, read so far, and the end of it that is no line yet.
    offset: u64,
    partial: Vec<u8>,
    /// Gradle's test tasks, by path.
    tasks: HashMap<String, Task>,
    /// Surefire's files that were read, as they were then.
    read: HashMap<PathBuf, (SystemTime, u64)>,
    places: Places,
}

/// Whose tests run: the module's folder, and the folders of their sources.
#[derive(Clone, Default)]
struct Task {
    home: PathBuf,
    dirs: Vec<PathBuf>,
}

/// The most Kotlin files looked at for a class whose file its name does not tell.
const KOTLIN: usize = 10_000;

/// Where classes and their tests are.
#[derive(Default)]
struct Places {
    /// The source folders of all modules, once one is needed.
    all: Option<Vec<PathBuf>>,
    /// Files by module and path in a source folder.
    files: HashMap<(PathBuf, String), Option<PathBuf>>,
    /// The lines of each file's tests, from 1.
    lines: HashMap<PathBuf, HashMap<String, u32>>,
    /// All modules' Kotlin files, once one is needed.
    kotlin: Option<Vec<KotlinFile>>,
}

/// A Kotlin file need not be called what its classes are, nor stand in its package's folder.
struct KotlinFile {
    path: PathBuf,
    package: String,
    classes: Vec<String>,
}

/// A line of what `lenz.gradle` writes.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Line {
    Task { task: String, home: PathBuf, dirs: Vec<PathBuf> },
    Begin { task: String, class: Option<String>, name: String },
    End(Box<End>),
}

#[derive(Deserialize)]
struct End {
    task: String,
    class: Option<String>,
    name: String,
    status: String,
    #[serde(default)]
    seconds: f64,
    message: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    trace: Option<String>,
    #[serde(default)]
    assertion: bool,
    expected: Option<String>,
    actual: Option<String>,
    #[serde(default)]
    cut: bool,
}

/// How a test ended.
struct Ended {
    status: Status,
    seconds: f64,
    message: Option<String>,
    values: Option<(String, String)>,
    cut: bool,
    trace: String,
}

impl JavaText {
    pub(crate) fn new(tap: &JavaTap) -> std::io::Result<Self> {
        let out = File::options().create(true).append(true).open(&tap.file)?;
        // The system's own time for files, which is a little behind the clock.
        let since = out.metadata()?.modified()?;
        Ok(Self { tap: tap.clone(), out, since, looked: None, printed: false, offset: 0, partial: Vec::new(), tasks: HashMap::new(), read: HashMap::new(), places: Places::default() })
    }

    /// The build printed something: its next results may be there.
    pub(crate) fn printed(&mut self) { self.printed = true }

    /// When to look for results, from now; `None` while nothing was printed.
    pub(crate) fn due(&self) -> Option<Duration> {
        // A file of a run is read on from where it was; Surefire's folders are listed anew.
        let pause = Duration::from_millis(match self.tap.from { JavaResults::Gradle(_) => 50, JavaResults::Maven => 500 });
        self.printed.then(|| self.looked.map_or(Duration::ZERO, |at| pause.saturating_sub(at.elapsed())))
    }

    /// Writes the results that are new; whether there were any. An error is the report's: nothing more can be written there.
    pub(crate) fn look(&mut self) -> std::io::Result<bool> {
        (self.printed, self.looked) = (false, Some(Instant::now()));
        let mut lines = Vec::new();
        match self.tap.from.clone() {
            JavaResults::Gradle(file) => self.read_events(&file, &mut lines),
            JavaResults::Maven => self.read_files(&mut lines),
        }
        self.out.write_all(&lines).map(|()| !lines.is_empty())
    }

    fn read_events(&mut self, file: &Path, out: &mut Vec<u8>) {
        use std::io::{Seek, SeekFrom};
        let Ok(mut file) = File::open(file) else { return };
        if file.seek(SeekFrom::Start(self.offset)).is_err() { return }
        let mut chunk = vec![0; CHUNK];
        while self.offset < RUN_LIMIT && let Ok(n @ 1..) = file.read(&mut chunk) {
            self.offset += n as u64;
            let mut bytes = chunk.get(..n).unwrap_or_default();
            while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
                let (line, rest) = bytes.split_at(end);
                self.partial.extend_from_slice(line);
                bytes = rest.get(1..).unwrap_or_default();
                let line = std::mem::take(&mut self.partial);
                match serde_json::from_slice(&line) { Ok(line) => self.event(line, out), Err(_) => lost(out) }
            }
            if self.partial.len() < LINE_LIMIT { self.partial.extend_from_slice(bytes) }
        }
    }

    fn event(&mut self, line: Line, out: &mut Vec<u8>) {
        match line {
            Line::Task { task, home, dirs } => { self.tasks.insert(task, Task { home, dirs }); }
            Line::Begin { task, class, name } => {
                let task = self.tasks.get(&task).cloned().unwrap_or_default();
                let (file, line, name) = self.places.test(&task, class.as_deref().unwrap_or_default(), &name, &self.tap.modules);
                push(out, &serde_json::json!({"event": "begin", "file": file, "line": line, "name": name}));
            }
            Line::End(end) => {
                let task = self.tasks.get(&end.task).cloned().unwrap_or_default();
                let status = match end.status.as_str() { "SUCCESS" => Status::Passed, "SKIPPED" => Status::Skipped, _ if end.assertion => Status::Failed, _ => Status::Error };
                let values = end.expected.zip(end.actual).or_else(|| values(end.message.as_deref()?, end.kind.as_deref()));
                let ended = Ended { status, seconds: end.seconds, message: message(status, end.message, end.kind.as_deref()), values, cut: end.cut, trace: end.trace.unwrap_or_default() };
                self.result(&task, end.class.as_deref().unwrap_or_default(), &end.name, ended, out);
            }
        }
    }

    fn read_files(&mut self, out: &mut Vec<u8>) {
        for module in self.tap.modules.clone() {
            let Ok(entries) = std::fs::read_dir(module.join("target/surefire-reports")) else { continue };
            let mut new: Vec<(SystemTime, PathBuf, u64)> = entries.flatten().filter_map(|e| {
                let name = e.file_name();
                let name = name.to_str()?;
                if !name.starts_with("TEST-") || !name.ends_with(".xml") { return None }
                let about = e.metadata().ok()?;
                let written = about.modified().ok()?;
                let path = e.path();
                (written >= self.since && self.read.get(&path) != Some(&(written, about.len()))).then_some((written, path, about.len()))
            }).collect();
            new.sort();
            for (written, path, size) in new {
                let Ok(text) = File::open(&path).and_then(|f| { let mut text = Vec::new(); f.take(RESULTS + 1).read_to_end(&mut text).map(|_| text) }) else { continue };
                if text.len() as u64 > RESULTS { self.read.insert(path, (written, size)); lost(out); continue }
                // One that is still being written is no document yet.
                let text = String::from_utf8_lossy(&text);
                let Ok(xml) = roxmltree::Document::parse(&text) else { continue };
                self.read.insert(path, (written, size));
                let task = Task { home: module.clone(), dirs: builds::sources(&module) };
                let mut before: HashMap<(&str, &str), usize> = HashMap::new();
                for case in xml.descendants().filter(|n| n.has_tag_name("testcase")) {
                    let (class, name) = (case.attribute("classname").unwrap_or_default(), case.attribute("name").unwrap_or_default());
                    let nth = before.entry((class, name)).and_modify(|n| *n += 1).or_insert(1);
                    // Older versions give the rows of a TestNG test one name.
                    let name = if *nth > 1 { format!("{name}[{nth}]") } else { name.to_owned() };
                    self.result(&task, class, &name, ended(case), out);
                }
            }
        }
    }

    fn result(&mut self, task: &Task, class: &str, name: &str, ended: Ended, out: &mut Vec<u8>) {
        let (file, line, name) = self.places.test(task, class, name, &self.tap.modules);
        let modules = &self.tap.modules;
        let mut frames = Vec::new();
        for (class, method, at, line) in ended.trace.lines().filter_map(frame) {
            if frames.len() == FRAMES { break }
            let package = class.rsplit_once('.').map_or("", |(p, _)| p);
            let folder = if package.is_empty() { String::new() } else { format!("{}/", package.replace('.', "/")) };
            let Some(file) = self.places.file(task, &format!("{folder}{at}"), modules).or_else(|| if kotlin::is(at) { self.places.kotlin(task, modules, |f| f.package == package && f.path.ends_with(at)) } else { None }) else { continue };
            let class = class.rsplit('.').next().unwrap_or(class).replace('$', ".");
            frames.push(serde_json::json!({"file": file, "line": line, "label": format!("{class}.{method}")}));
        }
        let shown = ended.values.filter(|(expected, actual)| expected != actual);
        let truncated = ended.cut || shown.as_ref().is_some_and(|(e, a)| e.len() > VALUE || a.len() > VALUE);
        let (expected, actual) = shown.map(|(e, a)| (cut(&e, VALUE), cut(&a, VALUE))).unzip();
        let status = match ended.status { Status::Passed => "passed", Status::Failed => "failed", Status::Error => "error", Status::Pending | Status::Skipped => "skipped" };
        push(out, &serde_json::json!({"event": "example", "file": file, "line": line, "name": name, "status": status, "duration": ended.seconds, "message": ended.message.map(|m| cut(&m, MESSAGE)),
            "kind": expected.as_ref().map(|_| "text"), "expected": expected, "actual": actual, "truncated": truncated, "backtrace": frames}));
    }
}

pub(super) fn push(out: &mut Vec<u8>, event: &serde_json::Value) {
    out.extend(event.to_string().into_bytes());
    out.push(b'\n');
}

/// A result cannot be shown. The reader counts a line it does not know, and the run says that some are missing.
pub(super) fn lost(out: &mut Vec<u8>) { out.extend(b"{\"event\":\"lost\"}\n") }

/// The first `most` bytes of `text`, at a character's end.
pub(super) fn cut(text: &str, most: usize) -> String { text.get(..text.floor_char_boundary(most)).unwrap_or_default().to_owned() }

impl Places {
    /// The file and line of the test that a tool calls `name` in `class`, and the editor's name for it.
    fn test(&mut self, task: &Task, class: &str, name: &str, modules: &[PathBuf]) -> (PathBuf, u32, String) {
        let outer = class.split('$').next().unwrap_or(class);
        let own = class.get(outer.rfind('.').map_or(0, |dot| dot + 1)..).unwrap_or(class).replace('$', ".");
        // What keeps a whole class from running is said in its name, or in one that no test has.
        let whole = name == class || ["initializationError", "executionError", "classMethod"].contains(&name);
        let (package, simple) = outer.rsplit_once('.').unwrap_or(("", outer));
        let file = self.file(task, &format!("{}.java", outer.replace('.', "/")), &[]).or_else(|| self.kotlin(task, modules, |f| f.package == package && f.classes.iter().any(|c| c == simple)));
        let Some(file) = file else {
            let (method, case) = parts(name);
            let shown = if whole || class.is_empty() { class.to_owned() + if class.is_empty() { name } else { "" } } else { format!("{class}.{method}{case}") };
            return (builds::file(&task.home), 1, shown);
        };
        let lines = self.lines.entry(file.clone()).or_insert_with(|| test_lines(&file));
        let (method, case) = known(lines, &own, name).unwrap_or_else(|| parts(name));
        let test = if whole { own.clone() } else { format!("{own}.{method}") };
        // One that the class has from another is shown where the class is.
        let line = lines.get(&test).or_else(|| lines.get(&own)).copied().unwrap_or(1);
        (file, line, if whole { test } else { test + case })
    }

    /// The first Kotlin file of the build that `is` says yes to, the tests' own module's before the others'.
    fn kotlin(&mut self, task: &Task, modules: &[PathBuf], is: impl Fn(&KotlinFile) -> bool) -> Option<PathBuf> {
        let all = self.kotlin.get_or_insert_with(|| kotlin_files(task.dirs.iter().cloned().chain(modules.iter().flat_map(|m| builds::sources(m))).collect()));
        let found = || all.iter().filter(|f| is(f)).map(|f| &f.path);
        found().find(|f| f.starts_with(&task.home)).or_else(|| found().next()).cloned()
    }

    /// The file with the path `rel` in a source folder: the tests' own, else one of the module's, else of these `modules`'.
    fn file(&mut self, task: &Task, rel: &str, modules: &[PathBuf]) -> Option<PathBuf> {
        let key = (task.home.clone(), rel.to_owned());
        if let Some(found) = self.files.get(&key) && (found.is_some() || modules.is_empty()) { return found.clone() }
        let within = |dirs: &[PathBuf]| dirs.iter().map(|d| d.join(rel)).find(|f| f.is_file());
        let mut found = within(&task.dirs).or_else(|| within(&builds::sources(&task.home)));
        if found.is_none() && !modules.is_empty() {
            found = within(self.all.get_or_insert_with(|| modules.iter().flat_map(|m| builds::sources(m)).collect()));
        }
        self.files.insert(key, found.clone());
        found
    }
}

/// The Kotlin files in these folders, by their paths.
fn kotlin_files(mut left: Vec<PathBuf>) -> Vec<KotlinFile> {
    let mut paths = std::collections::BTreeSet::new();
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) { left.push(path) } else if paths.len() < KOTLIN && path.extension().is_some_and(|e| e == "kt") { paths.insert(path); }
        }
    }
    paths.into_iter().filter_map(|path| {
        let mut text = Vec::new();
        File::open(&path).and_then(|f| f.take(SOURCE).read_to_end(&mut text)).ok()?;
        let text = String::from_utf8_lossy(&text);
        // A class of its own begins at the line's.
        let classes = text.lines().filter(|l| !l.starts_with(char::is_whitespace)).filter_map(kotlin::declared).map(str::to_owned).collect();
        Some(KotlinFile { package: kotlin::package(&text).unwrap_or_default(), classes, path })
    }).collect()
}

/// The line of each test and class in `file`, by its name.
fn test_lines(file: &Path) -> HashMap<String, u32> {
    // Of two methods with one name, the first.
    let by_name = |tests: Vec<TestItem>| tests.into_iter().rev().map(|t| (t.name, t.first_line + 1)).collect();
    if kotlin::is(&file.to_string_lossy()) { return by_name(kotlin::tests(file)) }
    let mut text = Vec::new();
    if File::open(file).and_then(|f| f.take(SOURCE).read_to_end(&mut text)).is_err() { return HashMap::new() }
    let text: std::sync::Arc<str> = String::from_utf8_lossy(&text).into();
    let tests = parse_with(Language::Java, text, Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests);
    by_name(tests.map(|t| t.items).unwrap_or_default())
}

/// The same as [`parts`] for a test that the file has in its class `own`: a Kotlin one's name may hold brackets itself.
fn known<'n>(tests: &HashMap<String, u32>, own: &str, name: &'n str) -> Option<(&'n str, &'n str)> {
    let methods = tests.keys().filter_map(|t| t.strip_prefix(own)?.strip_prefix('.'));
    // The compiler adds the module to an `internal` one: `hidden$shop_test()`.
    let method = methods.filter(|m| name.strip_prefix(m).is_some_and(|rest| rest.is_empty() || rest.starts_with(['(', '{', '[', '$']))).map(str::len).max()?;
    let (method, rest) = name.split_at_checked(method)?;
    Some((method, parts(rest).1))
}

/// A method's name without its parameters, and the case of it that ran: `positive(int)[1]`, `positive{int}[1]`,
/// `row[1](1, a)` and `row[1: n is 2]`.
fn parts(name: &str) -> (&str, &str) {
    let (method, rest) = name.split_at(name.find(['(', '{', '[']).unwrap_or(name.len()));
    let case = match rest.as_bytes().first() {
        Some(b'[') if !rest.ends_with(']') => rest.find("](").and_then(|end| rest.get(..end + 1)),
        Some(b'[') => Some(rest),
        _ => rest.find(")[").or_else(|| rest.find("}[")).and_then(|end| rest.get(end + 1..)),
    };
    (method, case.unwrap_or_default())
}

/// A line of a trace, `at app//shop.Cart$Item.total(Cart.java:12)`: its class, method, file name and line.
fn frame(line: &str) -> Option<(&str, &str, &str, u32)> {
    let (place, at) = line.trim_start().strip_prefix("at ")?.rsplit_once('(')?;
    let (file, line) = at.split_once(')')?.0.split_once(':')?;
    let (class, method) = place.rsplit('/').next()?.rsplit_once('.')?;
    Some((class, method, (file.ends_with(".java") || kotlin::is(file)).then_some(file)?, line.parse().ok()?))
}

/// What a failure says: its text, after the kind of one that is no assertion's.
fn message(status: Status, text: Option<String>, kind: Option<&str>) -> Option<String> {
    let text = text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    let kind = kind.map(|k| k.rsplit(['.', '$']).next().unwrap_or(k));
    match (text, kind) {
        (Some(text), Some(kind)) if status != Status::Skipped && !kind.contains("Assert") && !kind.ends_with("ComparisonFailure") => Some(format!("{kind}: {text}")),
        (Some(text), _) => Some(text),
        (None, kind) => kind.filter(|_| matches!(status, Status::Failed | Status::Error)).map(str::to_owned),
    }
}

/// The values a failure's text gives.
fn values(text: &str, kind: Option<&str>) -> Option<(String, String)> {
    let (expected, actual) = VALUES.iter().find_map(|(before, between, after)| {
        let (expected, actual) = text.split_once(before)?.1.split_once(between)?;
        Some((expected, actual.trim_end().strip_suffix(after)?))
    })?;
    if !kind.is_some_and(|k| k.ends_with("ComparisonFailure")) { return Some((expected.to_owned(), actual.to_owned())) }
    // JUnit 4 puts brackets around what differs, in both.
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| a.zip(b).take_while(|(x, y)| x == y).map(|(c, _)| c).collect::<Vec<_>>();
    let before = same(&mut expected.chars(), &mut actual.chars());
    let after = same(&mut expected.chars().rev(), &mut actual.chars().rev());
    let bare = |value: &str| {
        let all: Vec<char> = value.chars().collect();
        let (open, close) = (before.len().checked_sub(1)?, all.len().checked_sub(after.len())?);
        (open < close && all.get(open) == Some(&'[') && all.get(close) == Some(&']')).then(|| all.iter().enumerate().filter(|(i, _)| *i != open && *i != close).map(|(_, c)| c).collect::<String>())
    };
    Some((bare(expected).unwrap_or_else(|| expected.to_owned()), bare(actual).unwrap_or_else(|| actual.to_owned())))
}

/// What a `<testcase>` of Surefire's says.
fn ended(case: roxmltree::Node) -> Ended {
    let why = case.children().find(|n| ["failure", "error", "skipped"].contains(&n.tag_name().name()));
    let status = match why.map(|n| n.tag_name().name()) { None => Status::Passed, Some("failure") => Status::Failed, Some("error") => Status::Error, Some(_) => Status::Skipped };
    let attribute = |name: &str| why.and_then(|n| n.attribute(name));
    let trace = why.and_then(|n| n.text()).unwrap_or_default();
    let kind = attribute("type");
    let message = message(status, attribute("message").map(str::to_owned), kind);
    // `1,234.5`
    let seconds = case.attribute("time").and_then(|t| t.replace(',', "").parse().ok()).unwrap_or_default();
    Ended { status, seconds, message, values: attribute("message").and_then(|m| values(m, kind)), cut: false, trace: trace.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_config::java::tests::put, test_report::{Event, Example, Reader}};

    const KINDS: &str = "package shop;

class KindsTest extends BaseTests {
    @Test void passes() {}
    @Test
    void wrong() {}
    @ParameterizedTest void positive(int n) {}
    @Nested class Empty {
        @Test void costsNothing() {}
    }
}
";

    /// The module `m` with [`KINDS`], and beside it `core`, whose `Cart` the tests use.
    fn build(root: &Path) -> Vec<PathBuf> {
        put(root, "m/pom.xml", "<project/>");
        put(root, "m/src/test/java/shop/KindsTest.java", KINDS);
        put(root, "core/src/main/java/shop/Cart.java", "package shop;\n");
        vec![root.join("m"), root.join("core")]
    }

    fn reader(root: &Path, from: JavaResults) -> (JavaText, PathBuf) {
        let file = root.join("report.jsonl");
        let _ = std::fs::remove_file(&file);
        (JavaText::new(&JavaTap { file: file.clone(), from, modules: build(root) }).unwrap(), file)
    }

    /// Each result in a line: `KindsTest.wrong failed 6 m/src/…: message | expected | actual | frames`.
    fn rows(root: &Path, file: &Path) -> Vec<String> {
        let mut reader = Reader::new(file.to_owned());
        let events = reader.poll().unwrap();
        assert_eq!(reader.malformed(), 0);
        let short = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace("m/src/test/java/shop/", "");
        events.into_iter().map(|e| match e {
            Event::Begin { file, line, name } => format!("{name} begins {}:{line}", short(&file)),
            Event::Example(Example { file, line, name, status, message, expected, actual, backtrace, .. }) => {
                let mut row = format!("{name} {status:?} {}:{line}", short(&file));
                for more in [message, expected, actual].into_iter().flatten() { row += &format!(" | {more}") }
                for f in backtrace { row += &format!(" < {} {}:{}", f.label, short(&f.file), f.line) }
                row
            }
            other => format!("{other:?}"),
        }).collect()
    }

    const WRONG: &str = "org.opentest4j.AssertionFailedError: expected: <3> but was: <0>\n\tat org.junit.jupiter.api.AssertionUtils.fail(AssertionUtils.java:55)\n\tat app//shop.KindsTest.wrong(KindsTest.java:6)\n\tat java.base/java.lang.reflect.Method.invoke(Method.java:580)\n";
    const BREAKS: &str = "java.lang.IllegalStateException: no cart\n\tat shop.Cart$Item.fail(Cart.java:6)\n\tat shop.KindsTest.wrong(KindsTest.java:6)\n";

    fn gradle(root: &Path, events: &[serde_json::Value]) -> Vec<String> {
        let from = root.join("gradle.jsonl");
        let (mut text, file) = reader(root, JavaResults::Gradle(from.clone()));
        let task = serde_json::json!({"event": "task", "task": ":m:test", "home": root.join("m"), "dirs": [root.join("m/src/test/java")]});
        std::fs::write(&from, std::iter::once(&task).chain(events).map(|e| { let mut e = e.clone(); e["task"] = ":m:test".into(); format!("{e}\n") }).collect::<String>()).unwrap();
        text.look().unwrap();
        rows(root, &file)
    }

    fn end(class: &str, name: &str, more: serde_json::Value) -> serde_json::Value {
        let mut e = serde_json::json!({"event": "end", "class": class, "name": name, "status": "SUCCESS", "seconds": 0.25});
        e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        e
    }

    #[test]
    fn gradles_events_become_results() {
        let d = tempfile::tempdir().unwrap();
        let none = serde_json::json!({});
        let failure = |more: serde_json::Value| { let mut f = serde_json::json!({"status": "FAILURE"}); f.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); f };
        assert_eq!(gradle(d.path(), &[
            serde_json::json!({"event": "begin", "class": "shop.KindsTest", "name": "passes()"}),
            end("shop.KindsTest", "passes()", none.clone()),
            end("shop.KindsTest", "wrong()", failure(serde_json::json!({"message": "expected: <3> but was: <0>", "type": "org.opentest4j.AssertionFailedError", "assertion": true, "expected": "3", "actual": "0", "trace": WRONG}))),
            end("shop.KindsTest", "wrong", failure(serde_json::json!({"message": "no cart", "type": "java.lang.IllegalStateException", "assertion": false, "expected": null, "actual": null, "trace": BREAKS}))),
            end("shop.KindsTest", "wrong", failure(serde_json::json!({"message": null, "type": "java.lang.AssertionError", "assertion": true}))),
            end("shop.KindsTest", "skipped()", serde_json::json!({"status": "SKIPPED"})),
            end("shop.KindsTest", "positive(int)[1]", none.clone()),
            end("shop.KindsTest", "positive[1](-1, b)", none.clone()),
            end("shop.KindsTest", "positive[1: n is (2)]", none.clone()),
            end("shop.KindsTest", "made()[2][1]", none.clone()),
            end("shop.KindsTest$Empty", "costsNothing()", none.clone()),
            end("shop.KindsTest", "inherited()", none.clone()),
            end("shop.KindsTest", "initializationError", failure(serde_json::json!({"message": "no cart", "type": "java.lang.IllegalStateException"}))),
            end("shop.KindsTest", "classMethod", failure(serde_json::json!({"message": "no cart", "type": "java.lang.IllegalStateException"}))),
            end("shop.PageSpec", "adds two prices", none),
        ]), [
            "KindsTest.passes begins KindsTest.java:4",
            "KindsTest.passes Passed KindsTest.java:4",
            "KindsTest.wrong Failed KindsTest.java:6 | expected: <3> but was: <0> | 3 | 0 < KindsTest.wrong KindsTest.java:6",
            "KindsTest.wrong Error KindsTest.java:6 | IllegalStateException: no cart < Cart.Item.fail core/src/main/java/shop/Cart.java:6 < KindsTest.wrong KindsTest.java:6",
            "KindsTest.wrong Failed KindsTest.java:6 | AssertionError",
            "KindsTest.skipped Skipped KindsTest.java:3",
            "KindsTest.positive[1] Passed KindsTest.java:7",
            "KindsTest.positive[1] Passed KindsTest.java:7",
            "KindsTest.positive[1: n is (2)] Passed KindsTest.java:7",
            "KindsTest.made[2][1] Passed KindsTest.java:3",
            "KindsTest.Empty.costsNothing Passed KindsTest.java:9",
            "KindsTest.inherited Passed KindsTest.java:3",
            "KindsTest Error KindsTest.java:3 | IllegalStateException: no cart",
            "KindsTest Error KindsTest.java:3 | IllegalStateException: no cart",
            "shop.PageSpec.adds two prices Passed m/pom.xml:1",
        ]);
    }

    fn surefire(root: &Path, class: &str, cases: &str) {
        put(root, &format!("m/target/surefire-reports/TEST-{class}.xml"), &format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"{class}\">\n<properties/>{cases}</testsuite>"));
    }

    fn case(class: &str, name: &str, inner: &str) -> String { format!("<testcase name=\"{name}\" classname=\"{class}\" time=\"1,000.25\">{inner}</testcase>\n") }

    fn why(tag: &str, kind: &str, message: &str, trace: &str) -> String { format!("<{tag} message=\"{message}\" type=\"{kind}\"><![CDATA[{trace}]]></{tag}><system-out>said</system-out>") }

    #[test]
    fn mavens_files_become_results() {
        let d = tempfile::tempdir().unwrap();
        let (mut text, file) = reader(d.path(), JavaResults::Maven);
        text.look().unwrap();
        assert_eq!(rows(d.path(), &file), Vec::<String>::new());
        let kinds = "shop.KindsTest";
        surefire(d.path(), kinds, &[
            case(kinds, "passes", ""),
            case(kinds, "wrong", &why("failure", "org.opentest4j.AssertionFailedError", "the total ==&gt; expected: &lt;one&#10;two&gt; but was: &lt;0&gt;", WRONG)),
            // JUnit 4, TestNG, AssertJ and Hamcrest.
            case(kinds, "wrong4", &why("failure", "org.junit.ComparisonFailure", "the lines expected:&lt;one&#10;t[wo]&gt; but was:&lt;one&#10;t[hree]&gt;", "")),
            case(kinds, "wrongNg", &why("failure", "java.lang.AssertionError", "expected [3] but found [0]", "")),
            case(kinds, "wrongJ", &why("failure", "org.opentest4j.AssertionFailedError", "&#10;expected: 3&#10; but was: 0", "")),
            case(kinds, "wrongH", &why("failure", "java.lang.AssertionError", "&#10;Expected: is &lt;3&gt;&#10;     but: was &lt;0&gt;", "")),
            case(kinds, "breaks", &why("error", "java.lang.IllegalStateException", "no cart", BREAKS)),
            case(kinds, "row", ""), case(kinds, "row", "<failure type=\"java.lang.AssertionError\">java.lang.AssertionError\n</failure>"),
            case(kinds, "skipped", "<skipped message=\"later\"/>"),
            // Surefire 2 and 3.
            case(kinds, "positive{int}[2]", ""), case(kinds, "positive(int)[2]", ""),
            case("shop.KindsTest$Empty", "costsNothing", ""),
            case(kinds, kinds, &why("error", "java.lang.IllegalStateException", "no cart", "")),
        ].concat());
        text.look().unwrap();
        let found = rows(d.path(), &file);
        assert_eq!(found, [
            "KindsTest.passes Passed KindsTest.java:4",
            "KindsTest.wrong Failed KindsTest.java:6 | the total ==> expected: <one\ntwo> but was: <0> | one\ntwo | 0 < KindsTest.wrong KindsTest.java:6",
            "KindsTest.wrong4 Failed KindsTest.java:3 | the lines expected:<one\nt[wo]> but was:<one\nt[hree]> | one\ntwo | one\nthree",
            "KindsTest.wrongNg Failed KindsTest.java:3 | expected [3] but found [0] | 3 | 0",
            "KindsTest.wrongJ Failed KindsTest.java:3 | expected: 3\n but was: 0 | 3 | 0",
            "KindsTest.wrongH Failed KindsTest.java:3 | Expected: is <3>\n     but: was <0> | is <3> | was <0>",
            "KindsTest.breaks Error KindsTest.java:3 | IllegalStateException: no cart < Cart.Item.fail core/src/main/java/shop/Cart.java:6 < KindsTest.wrong KindsTest.java:6",
            "KindsTest.row Passed KindsTest.java:3",
            "KindsTest.row[2] Failed KindsTest.java:3 | AssertionError",
            "KindsTest.skipped Skipped KindsTest.java:3 | later",
            "KindsTest.positive[2] Passed KindsTest.java:7",
            "KindsTest.positive[2] Passed KindsTest.java:7",
            "KindsTest.Empty.costsNothing Passed KindsTest.java:9",
            "KindsTest Error KindsTest.java:3 | IllegalStateException: no cart",
        ]);
        text.look().unwrap();
        assert_eq!(rows(d.path(), &file).len(), found.len(), "each file is read once");
        // One half written is read once it is whole.
        let path = d.path().join("m/target/surefire-reports/TEST-shop.OtherTest.xml");
        std::fs::write(&path, "<testsuite name=\"shop.OtherTest\"><testcase name=\"a\"").unwrap();
        text.look().unwrap();
        assert_eq!(rows(d.path(), &file).len(), found.len());
        surefire(d.path(), "shop.OtherTest", &case("shop.OtherTest", "a", ""));
        text.look().unwrap();
        assert_eq!(rows(d.path(), &file)[found.len()..], ["shop.OtherTest.a Passed m/pom.xml:1"], "without its file it is still listed");
    }

    /// Kotlin's names hold spaces and more, its files need not be called what their classes are, nor stand in their package's folder.
    #[test]
    fn kotlins_results_are_shown_in_their_files() {
        let d = tempfile::tempdir().unwrap();
        const TESTS: &str = "package com.acme.shop

class CartTest {
    @Test
    fun `adds (tea) + 100% #1 {x}`() {}
    @Test fun adds() {}
    @Test internal fun hidden() {}
    @ParameterizedTest fun `price of`(n: Int) {}
    @Nested inner class `When empty` {
        @Test fun `costs nothing`() {}
    }
}
internal class SecondTest {
    @Test fun runs() {}
}
";
        put(d.path(), "m/src/test/kotlin/shop/CartTests.kt", TESTS);
        put(d.path(), "m/src/test/kotlin/com/acme/PriceTest.kt", "package com.acme\n\nclass PriceTest {\n    @Test fun a() {}\n}\n");
        put(d.path(), "core/src/main/kotlin/Cart.kt", "package com.acme.shop\n\nclass Cart\n");
        let trace = "java.lang.IllegalStateException: no cart\n\tat com.acme.shop.CartKt.fail(Cart.kt:3)\n\tat kotlin.test.AssertionsKt.fail(Assertions.kt:9)\n\tat com.acme.shop.CartTest.adds (tea) + 100% #1 {x}(CartTests.kt:5)\n";
        let failed = serde_json::json!({"status": "FAILURE", "message": "no cart", "type": "java.lang.IllegalStateException", "trace": trace});
        let none = serde_json::json!({});
        let class = "com.acme.shop.CartTest";
        assert_eq!(gradle(d.path(), &[
            end(class, "adds (tea) + 100% #1 {x}()", failed),
            end(class, "adds()", none.clone()),
            end(class, "hidden$shop_test()", none.clone()),
            end(class, "price of(int)[2]", none.clone()),
            end(&format!("{class}$When empty"), "costs nothing()", none.clone()),
            end("com.acme.shop.SecondTest", "runs()", none.clone()),
            end("com.acme.PriceTest", "a()", none.clone()),
            end("com.acme.Gone", "a()", none),
        ]).into_iter().map(|r| r.replace("m/src/test/kotlin/", "")).collect::<Vec<_>>(), [
            "CartTest.adds (tea) + 100% #1 {x} Error shop/CartTests.kt:5 | IllegalStateException: no cart < CartKt.fail core/src/main/kotlin/Cart.kt:3 < CartTest.adds (tea) + 100% #1 {x} shop/CartTests.kt:5",
            "CartTest.adds Passed shop/CartTests.kt:6",
            "CartTest.hidden Passed shop/CartTests.kt:7",
            "CartTest.price of[2] Passed shop/CartTests.kt:8",
            "CartTest.When empty.costs nothing Passed shop/CartTests.kt:10",
            "SecondTest.runs Passed shop/CartTests.kt:14",
            "PriceTest.a Passed com/acme/PriceTest.kt:4",
            "com.acme.Gone.a Passed m/pom.xml:1",
        ]);
    }

    #[test]
    fn a_build_that_fails_shows_no_older_result() {
        let d = tempfile::tempdir().unwrap();
        build(d.path());
        surefire(d.path(), "shop.KindsTest", &case("shop.KindsTest", "passes", ""));
        let old = d.path().join("m/target/surefire-reports/TEST-shop.KindsTest.xml");
        File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - Duration::from_secs(5)).unwrap();
        let (mut text, file) = reader(d.path(), JavaResults::Maven);
        text.look().unwrap();
        assert_eq!(rows(d.path(), &file), Vec::<String>::new());
    }

    #[test]
    fn it_looks_when_something_was_printed_and_not_too_often() {
        let d = tempfile::tempdir().unwrap();
        let (mut text, _) = reader(d.path(), JavaResults::Maven);
        assert_eq!(text.due(), None);
        text.printed();
        assert_eq!(text.due(), Some(Duration::ZERO));
        text.look().unwrap();
        assert_eq!(text.due(), None);
        text.printed();
        assert!(text.due().is_some_and(|d| d > Duration::from_millis(100)));
    }

    #[test]
    fn long_values_and_files_are_cut() {
        let d = tempfile::tempdir().unwrap();
        let (mut text, file) = reader(d.path(), JavaResults::Maven);
        surefire(d.path(), "shop.KindsTest", &case("shop.KindsTest", "passes", &why("failure", "x.AssertionError", &format!("expected: &lt;{}&gt; but was: &lt;b&gt;", "é".repeat(VALUE / 2 + 1)), "")));
        put(d.path(), "m/target/surefire-reports/TEST-big.xml", &"x".repeat(RESULTS as usize + 1));
        text.look().unwrap();
        let mut reader = Reader::new(file);
        let events = reader.poll().unwrap();
        let [Event::Example(e)] = &events[..] else { panic!("{}", events.len()) };
        assert!(e.truncated && e.expected.as_ref().unwrap().len() == VALUE && e.message.as_ref().unwrap().len() <= MESSAGE);
        assert_eq!(reader.malformed(), 1, "a file that is too long is said to be missing");
    }

    #[test]
    fn values_with_brackets_of_their_own_stay_whole() {
        let compared = |text: &str| values(text, Some("org.junit.ComparisonFailure")).unwrap();
        assert_eq!(compared("expected:<a[]> but was:<a[b]>"), ("a".into(), "ab".into()));
        assert_eq!(compared("expected:<[[1], 2]> but was:<[[1], 3]>"), ("[[1], 2]".into(), "[[1], 3]".into()), "none of JUnit's");
        assert_eq!(values("nothing of the kind", None), None);
        assert_eq!(values("expected: <3> but was nothing", None), None);
    }
    /// A Maven and a Gradle build of the same three modules, whose tests are JUnit 5's, 4's and TestNG's, of every kind.
    fn kinds(root: &Path) {
        const CART: &str = "package shop;\n\npublic class Cart {\n    public static int total() { return 0; }\n    public static void fail() {\n        throw new IllegalStateException(\"no cart\");\n    }\n}\n";
        const J5: &str = "package shop;

import static org.junit.jupiter.api.Assertions.*;
import java.util.stream.Stream;
import org.junit.jupiter.api.*;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.*;

class KindsTest extends BaseTests {
    @Test @DisplayName(\"another name\") void wrong() { assertEquals(\"a\\nb\", \"a\\nc\", \"the lines\"); }
    @Test void breaks() { Cart.fail(); }
    @Disabled(\"later\") @Test void skipped() {}
    @ParameterizedTest @ValueSource(ints = {1, -1}) void positive(int n) { assertTrue(n > 0, \"not positive\"); }
    @TestFactory Stream<DynamicTest> made() { return Stream.of(\"x\").map(n -> DynamicTest.dynamicTest(n, () -> {})); }
    @Nested class Empty { @Test void costsNothing() {} }
}
";
        const J4: &str = "package shop;

import static org.junit.Assert.*;
import java.util.*;
import org.junit.*;
import org.junit.runner.RunWith;
import org.junit.runners.Parameterized;

public class KindsTest extends BaseTests {
    @Test public void wrong() { assertEquals(\"the lines\", \"a\\nb\", \"a\\nc\"); }
    @Test public void breaks() { Cart.fail(); }
    @Ignore(\"later\") @Test public void skipped() {}
    @RunWith(Parameterized.class) public static class Rows {
        private final int n;
        public Rows(int n) { this.n = n; }
        @Parameterized.Parameters public static Collection<Object[]> rows() { return Arrays.asList(new Object[][] {{1}, {-1}}); }
        @Test public void positive() { assertTrue(\"not positive\", n > 0); }
    }
}
";
        const NG: &str = "package shop;

import static org.testng.Assert.*;
import org.testng.annotations.*;

public class KindsTest extends BaseTests {
    @Test public void wrong() { assertEquals(\"a\\nc\", \"a\\nb\"); }
    @Test public void breaks() { Cart.fail(); }
    @Test public void skipped() { throw new org.testng.SkipException(\"later\"); }
    @DataProvider public Object[][] rows() { return new Object[][] {{1, \"a\"}, {-1, \"b\"}}; }
    @Test(dataProvider = \"rows\") public void positive(int n, String s) { assertTrue(n > 0, \"not positive\"); }
}
";
        const BROKEN: &str = "package shop;\n\npublic class BrokenTest {\n    @BEFORE public static void start() { Cart.fail(); }\n    @TEST public void never() {}\n}\n";
        let mut modules = String::new();
        for (name, kinds, group, artifact, version, test, before, gradle) in [
            ("j5", J5, "org.junit.jupiter", "junit-jupiter", "5.11.4", "org.junit.jupiter.api.Test", "org.junit.jupiter.api.BeforeAll", "testRuntimeOnly 'org.junit.platform:junit-platform-launcher' }\ntest { useJUnitPlatform() }"),
            ("j4", J4, "junit", "junit", "4.13.2", "org.junit.Test", "org.junit.BeforeClass", "}"),
            ("ng", NG, "org.testng", "testng", "7.10.2", "org.testng.annotations.Test", "org.testng.annotations.BeforeClass", "}\ntest { useTestNG() }"),
        ] {
            for tool in ["m", "g"] {
                let put = |file: &str, text: &str| put(root, &format!("{tool}/{name}/{file}"), text);
                put("src/main/java/shop/Cart.java", CART);
                put("src/test/java/shop/KindsTest.java", kinds);
                put("src/test/java/shop/BaseTests.java", &format!("package shop;\n\npublic abstract class BaseTests {{\n    @{test} public void inherited() {{}}\n}}\n"));
                put("src/test/java/shop/BrokenTest.java", &BROKEN.replace("BEFORE", before).replace("TEST", test));
            }
            put(root, &format!("m/{name}/pom.xml"), &format!("<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion><parent><groupId>shop</groupId><artifactId>kinds</artifactId><version>1</version></parent><artifactId>{name}</artifactId>
<dependencies><dependency><groupId>{group}</groupId><artifactId>{artifact}</artifactId><version>{version}</version><scope>test</scope></dependency></dependencies></project>"));
            put(root, &format!("g/{name}/build.gradle"), &format!("plugins {{ id 'java' }}\nrepositories {{ mavenCentral() }}\ndependencies {{ testImplementation '{group}:{artifact}:{version}'\n{gradle}\n"));
            modules += &format!("<module>{name}</module>");
        }
        put(root, "m/pom.xml", &format!("<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion><groupId>shop</groupId><artifactId>kinds</artifactId><version>1</version><packaging>pom</packaging><modules>{modules}</modules>
<properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding><surefire>3.6.0</surefire></properties>
<build><pluginManagement><plugins><plugin><artifactId>maven-surefire-plugin</artifactId><version>${{surefire}}</version></plugin></plugins></pluginManagement></build></project>"));
        put(root, "g/settings.gradle", "rootProject.name = 'kinds'\ninclude 'j5', 'j4', 'ng'\n");
        put(root, "g/gradle.properties", "org.gradle.configuration-cache=true\norg.gradle.caching=true\n");
    }

    /// What a run of the tests `named` (a file, its test) reports, as [`rows`] has them.
    fn run(root: &Path, tool: &str, named: &[(&str, Option<&str>)]) -> Vec<String> {
        use crate::{run_config::{Env, java::JUNIT}, test_report::{Tap, Tapped}, test_run::{Report, Selector, Target}};
        let tests = JUNIT.tests.unwrap();
        let targets: Vec<Target> = named.iter().map(|(file, test)| Target { selector: test.map(|t| Selector::Method(t.into())), ..Target::whole(root.join(tool).join(file), &JUNIT) }).collect();
        let mut plan = (tests.plan)(&targets, &root.join(tool), &Env::default()).unwrap();
        let file = root.join(format!("report-{tool}.jsonl"));
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(file.with_extension("gradle"));
        (tests.report)(&mut plan, &Report { cache: root.join("cache"), file: file.clone() }).unwrap();
        let mut tapped = Tapped::new(plan.tap.as_ref().unwrap()).unwrap();
        let out = std::process::Command::new(&plan.program).args(&plan.args).current_dir(&plan.cwd).output().unwrap();
        tapped.end().unwrap();
        let Some(Tap::Java(tap)) = plan.tap else { panic!() };
        assert!(!tap.modules.is_empty());
        let mut found: Vec<String> = rows(root, &file).into_iter().filter(|r| !r.contains(" begins ")).collect();
        assert!(!found.is_empty(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        found.sort();
        found
    }

    /// `LENZ_JAVA_TESTS=1` with `java`, `mvn` and `gradle` on `PATH`.
    #[test]
    fn the_installed_tools_report_kotlins_tests() {
        if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        crate::run_config::kotlin::tests::shop(root);
        for tool in ["m", "g"] {
            let kt = "src/test/kotlin/CartTests.kt";
            let at = |line: u32| format!("{tool}/{kt}:{line}");
            // Only Maven gives the reason of a skipped one, which has none here.
            let all: Vec<String> = run(root, tool, &[(kt, None)]).into_iter().map(|r| if r.contains(" Skipped ") { r.split(" | ").next().unwrap().to_owned() } else { r }).collect();
            let wrong = format!("CartTest.wrong, really Failed {} | the text ==> expected: <a\nb> but was: <a\nc> | a\nb | a\nc < CartTest.wrong, really {}", at(12), at(12));
            let breaks = format!("CartTest.Breaks (1) #x Error {} | IllegalStateException: no cart < MainKt.fail {tool}/src/main/kotlin/shop/Main.kt:15 < CartTest.Breaks (1) #x {}", at(14), at(14));
            let passed = |name: &str, line: u32| format!("{name} Passed {}", at(line));
            let mut expected = vec![wrong, breaks, passed("CartTest.hidden", 15), format!("CartTest.later Skipped {}", at(16)), passed("CartTest.positive[1]", 17), passed("CartTest.positive[2]", 17), passed("CartTest.When empty.costs nothing", 19), passed("SecondTest.runs", 23)];
            expected.sort();
            assert_eq!(all, expected, "{tool}");
            for (name, count) in [("CartTest.wrong, really", 1), ("CartTest.Breaks (1) #x", 1), ("CartTest.hidden", 1), ("CartTest.positive", 2), ("CartTest.When empty.costs nothing", 1)] {
                let one = run(root, tool, &[(kt, Some(name))]);
                assert!(one.len() == count && one.iter().all(|r| r.starts_with(name)), "{tool} {name}: {one:#?}");
            }
        }
    }

    /// `LENZ_JAVA_TESTS=1` with `java`, `mvn` and `gradle` on `PATH`.
    #[test]
    fn the_installed_tools_report_every_kind_of_test() {
        if std::env::var_os("LENZ_JAVA_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        kinds(root);
        let file = |module: &str, name: &str| format!("{module}/src/test/java/shop/{name}.java");
        for tool in ["m", "g"] {
            for (module, line, case) in [("j5", 10, "[2]"), ("j4", 10, "[1]"), ("ng", 7, if tool == "m" { "" } else { "[1]" })] {
                let (kinds, broken) = (file(module, "KindsTest"), file(module, "BrokenTest"));
                let found = run(root, tool, &[(&kinds, None), (&broken, None)]);
                let has = |start: &str| assert!(found.iter().any(|r| r.starts_with(start)), "{tool} {module} {start}: {found:#?}");
                let place = |name: &str| format!("{tool}/{module}/src/test/java/shop/{name}.java");
                let at = place("KindsTest");
                let rows = if module == "j4" { "KindsTest.Rows.positive" } else { "KindsTest.positive" };
                has(&format!("KindsTest.inherited Passed {at}:{}", if module == "ng" { 6 } else { 9 }));
                has(&format!("KindsTest.skipped Skipped {at}:{}", line + 2));
                let breaks = format!(" {at}:{} | IllegalStateException: no cart < Cart.fail {tool}/{module}/src/main/java/shop/Cart.java:6 < KindsTest.breaks {at}:{0}", line + 1);
                assert!(found.iter().any(|r| r.starts_with("KindsTest.breaks ") && r.ends_with(&breaks)), "{tool} {module}: {found:#?}");
                assert!(found.iter().any(|r| r.starts_with(&format!("KindsTest.wrong Failed {at}:{line} | ")) && r.ends_with(&format!(" | a\nb | a\nc < KindsTest.wrong {at}:{line}"))), "{tool} {module}: {found:#?}");
                assert_eq!(found.iter().filter(|r| r.starts_with(rows)).count(), 2, "{found:#?}");
                assert!(found.iter().any(|r| r.starts_with(&format!("{rows}{case}")) && r.contains(" Failed ") && r.contains("not positive")), "{tool} {module}: {found:#?}");
                assert!(found.iter().any(|r| r.starts_with("BrokenTest") && r.contains(&format!(" {}:", place("BrokenTest"))) && r.contains("no cart")), "{tool} {module}: {found:#?}");
                if module == "j5" {
                    has(&format!("KindsTest.Empty.costsNothing Passed {at}:15"));
                    has(&format!("KindsTest.made[1] Passed {at}:14"));
                }
            }
            // Again, others: with Gradle's configuration cache on, this run has its own report too.
            assert_eq!(run(root, tool, &[(&file("j5", "KindsTest"), Some("KindsTest.Empty.costsNothing"))]).len(), 1);
            assert_eq!(run(root, tool, &[(&file("j5", "KindsTest"), Some("KindsTest.Empty.costsNothing"))]).len(), 1, "one that is up to date runs");
            // Some of several modules: one's failure keeps no other from running.
            let some = [(file("j5", "KindsTest"), Some("KindsTest.wrong")), (file("ng", "KindsTest"), Some("KindsTest.positive"))];
            let found = run(root, tool, &some.iter().map(|(f, t)| (f.as_str(), *t)).collect::<Vec<_>>());
            assert!(found.iter().any(|r| r.contains("/ng/")) && found.iter().any(|r| r.contains("/j5/")), "{found:#?}");
        }
    }
}
