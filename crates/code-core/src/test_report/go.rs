//! Go's test results, read from the text of the run itself.
//!
//! `go test -v=test2json` puts a mark (0x16) before each line of its own, so what a test prints is never taken for a
//! result, and since Go 1.27 the text of an error stands between two more. The terminal's thread hands the program's bytes
//! here as they come; each result becomes a line of the run's report, as Ruby's reporter writes them ([`super::Reader`]).

use std::{
    collections::HashMap,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};

use super::{Extent, GoTap, Status};
use crate::run_config::go::{for_this_machine, test_functions};

/// Before a line of Go's own, wherever it stands in one.
const MARK: u8 = 0x16;
/// Around the text of an error.
const ERROR: char = '\x0f';
const ERROR_END: char = '\x0e';
/// The most read of a line, and kept of one test's message.
const LINE: usize = 64 << 10;
const MESSAGE: usize = 64 << 10;
/// Tests followed at once, running or waiting for the name of their package.
const WAITING: usize = 10_000;
/// What is kept of all their names and messages.
const KEPT: usize = 8 << 20;
/// The most frames of a failure.
const FRAMES: usize = 50;

/// How the message of a test without a result begins.
pub(crate) const UNFINISHED: &str = "It did not finish";

/// Reads a run of `go test`, or of a test program under a debugger.
pub(crate) struct GoText {
    tap: GoTap,
    /// The module's folder as the system names it: a trace may say that one.
    real: PathBuf,
    out: File,
    /// Results to write once the bytes at hand are read.
    pending: Vec<u8>,
    /// The line being read, and whether Go's mark began it.
    line: Vec<u8>,
    marked: bool,
    /// The test that the text which follows belongs to.
    current: String,
    /// In the text of an error.
    in_error: bool,
    running: HashMap<String, Running>,
    started: usize,
    /// Results a panic's text may still belong to: a test and those it is inside of, the innermost first.
    held: Vec<Done>,
    /// Results whose package is not known yet.
    waiting: Vec<Done>,
    /// The bytes that `running`, `held`, `waiting` and `builds` keep.
    kept: usize,
    crash: Option<Crash>,
    /// What the compiler said, by package; `building`: it still speaks.
    builds: Vec<(String, Said)>,
    building: bool,
    /// The package whose results were written last, with where its tests are.
    package: Option<Package>,
    /// A result was a failure, since the last package.
    failed: bool,
    /// A result was lost, which the report says once.
    lost: bool,
    /// Whether anything was written, and whether a package was said to be over.
    wrote: bool,
    over: bool,
}

/// Lines a test wrote, each `file.go:12: …` without its indentation, and the places they name.
#[derive(Default)]
struct Said {
    text: String,
    places: Vec<(String, u32)>,
}

#[derive(Default)]
struct Running {
    order: usize,
    error: Said,
    /// What it logged: its message where nothing says which text is an error's.
    log: Said,
    /// The last line was one of `log`'s, which the next may go on.
    logging: bool,
    /// It has tests of its own, and one of them failed.
    holds: bool,
    failed_inside: bool,
    kept: usize,
}

struct Done {
    name: String,
    status: Status,
    duration: f64,
    message: Option<String>,
    places: Vec<(String, u32)>,
    frames: Vec<(PathBuf, u32, String)>,
    holds: bool,
    kept: usize,
}

/// A panic, or an error of Go's runtime: its text, then the project's places in its trace.
struct Crash {
    text: String,
    /// A test's own, which Go said was a failure before it.
    recovered: bool,
    tracing: bool,
    function: String,
    frames: Vec<(PathBuf, u32, String)>,
}

/// A package's folder and its tests' places.
struct Package {
    folder: PathBuf,
    tests: HashMap<String, (PathBuf, u32)>,
    /// Its first test file, for what no function names.
    first: Option<PathBuf>,
}

impl Package {
    fn read(folder: &Path) -> Self {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.to_str().is_some_and(|p| p.ends_with("_test.go"))).collect();
        // A test may be written once for each system.
        files.sort_by_cached_key(|f| (!for_this_machine(f), f.clone()));
        let mut tests = HashMap::new();
        for file in &files {
            let text = std::fs::read(file).unwrap_or_default();
            for (name, line) in test_functions(&String::from_utf8_lossy(&text)) { tests.entry(name).or_insert_with(|| (file.clone(), line)); }
        }
        Self { folder: folder.to_path_buf(), tests, first: files.into_iter().next() }
    }

    /// Where the test `name` is: a case is where the function it is in begins.
    fn place(&self, name: &str) -> Option<(PathBuf, u32)> {
        self.tests.get(name.split('/').next()?).cloned().or_else(|| Some((self.first.clone()?, 1)))
    }
}

impl Said {
    fn add(&mut self, line: &str) {
        if !self.text.is_empty() { add(&mut self.text, "\n") }
        add(&mut self.text, line);
    }

    /// A line that begins a message: it names its place.
    fn begin(&mut self, line: &str) {
        if let Some((file, number, _)) = place_in(line).filter(|_| self.places.len() < FRAMES) { self.places.push((file.to_owned(), number)) }
        self.add(line);
    }

    /// The message: without its place when that is the only one, as the result shows it there.
    fn message(self) -> (Option<String>, Vec<(String, u32)>) {
        let only = (self.places.len() == 1).then(|| place_in(&self.text).map(|(_, _, rest)| rest.trim_start().to_owned())).flatten();
        (Some(only.unwrap_or(self.text)).filter(|t| !t.is_empty()), self.places)
    }
}

impl GoText {
    pub(crate) fn new(tap: &GoTap) -> std::io::Result<Self> {
        let out = File::options().create(true).append(true).open(&tap.file)?;
        let real = tap.home.canonicalize().unwrap_or_else(|_| tap.home.clone());
        Ok(Self {
            tap: tap.clone(), real, out, pending: Vec::new(), line: Vec::new(), marked: false, current: String::new(), in_error: false,
            running: HashMap::new(), started: 0, held: Vec::new(), waiting: Vec::new(), kept: 0, crash: None, builds: Vec::new(), building: false,
            package: None, failed: false, lost: false, wrote: false, over: false,
        })
    }

    /// Reads `bytes`, the next of the program's output. An error is the report's: nothing more can be written there.
    pub(crate) fn read(&mut self, mut bytes: &[u8]) -> std::io::Result<()> {
        while let Some(end) = bytes.iter().position(|&b| b == b'\n' || b == MARK) {
            let (line, rest) = bytes.split_at(end);
            self.keep_line(line);
            let mark = rest.first() == Some(&MARK);
            // Text before a mark is a line that did not end.
            if !(mark && self.line.is_empty()) { self.line_over() }
            self.marked = mark;
            bytes = rest.get(1..).unwrap_or_default();
        }
        self.keep_line(bytes);
        self.write()
    }

    /// The program ended: what still ran did not finish.
    pub(crate) fn end(&mut self) -> std::io::Result<()> {
        if !self.line.is_empty() { self.line_over() }
        match self.tap.package.clone() {
            Some(folder) if !self.running.is_empty() || !self.held.is_empty() => self.package_over(&folder, false),
            // Under a debugger only the compiler says that the tests did not start.
            Some(folder) if !self.wrote && !self.over && self.builds.iter().any(|(_, said)| !said.places.is_empty()) => self.not_built(&folder, ""),
            Some(_) => {}
            None => {
                self.release_held();
                if !self.running.is_empty() || !self.waiting.is_empty() { self.lose() }
            }
        }
        (self.running, self.waiting, self.builds, self.kept) = Default::default();
        self.write()
    }

    fn write(&mut self) -> std::io::Result<()> {
        if self.pending.is_empty() { return Ok(()) }
        let written = self.out.write_all(&self.pending);
        self.pending.clear();
        written
    }

    fn keep_line(&mut self, bytes: &[u8]) {
        let room = LINE.saturating_sub(self.line.len()).min(bytes.len());
        self.line.extend_from_slice(bytes.get(..room).unwrap_or_default());
    }

    fn line_over(&mut self) {
        let line = std::mem::take(&mut self.line);
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches('\r');
        if self.marked { self.marked_line(text) } else { self.printed(text) }
        // Its room is used again.
        self.line = line;
        self.line.clear();
    }

    /// A line of Go's own.
    fn marked_line(&mut self, line: &str) {
        (self.in_error, self.building) = (false, false);
        if let Some((verb, name)) = line.strip_prefix("=== ").and_then(|l| l.split_once(' ')) {
            if !["RUN", "PAUSE", "CONT", "NAME"].contains(&verb) { return }
            self.crash = None;
            self.release_held();
            let name = name.trim();
            if verb == "RUN" { self.start(name) }
            name.clone_into(&mut self.current);
        } else if let Some(result) = line.trim_start().strip_prefix("--- ") {
            self.result(result);
        } else {
            self.package_line(line);
        }
    }

    fn start(&mut self, name: &str) {
        for outer in outer(name) { if let Some(t) = self.running.get_mut(outer) { t.holds = true } }
        // A benchmark ends without a word.
        if name.starts_with("Benchmark") { return }
        // One more than are followed still has its result, without a message.
        if self.running.len() >= WAITING || !self.room(name.len()) { return }
        self.started += 1;
        let test = Running { order: self.started, kept: name.len(), ..Running::default() };
        if let Some(old) = self.running.insert(name.to_owned(), test) { self.kept = self.kept.saturating_sub(old.kept) }
    }

    /// Takes `bytes` of what may be kept, if they are left.
    fn room(&mut self, bytes: usize) -> bool {
        let fits = self.kept + bytes <= KEPT;
        if fits { self.kept += bytes }
        fits
    }

    /// `PASS: TestTotal/empty (0.00s)`.
    fn result(&mut self, line: &str) {
        let Some((word, rest)) = line.split_once(": ") else { return };
        let status = match word { "PASS" => Status::Passed, "FAIL" => Status::Failed, "SKIP" => Status::Skipped, _ => return };
        let (name, took) = rest.rsplit_once(" (").unwrap_or((rest, ""));
        self.crash = None;
        // Those before stay only while each is inside the next.
        if self.held.last().is_some_and(|d| !outer(&d.name).any(|o| o == name)) { self.release_held() }
        let test = self.running.remove(name).unwrap_or_default();
        let failed = status == Status::Failed;
        if failed { for outer in outer(name) { if let Some(t) = self.running.get_mut(outer) { t.failed_inside = true } } }
        let (message, places) = match status {
            Status::Passed => (None, Vec::new()),
            _ if test.error.text.is_empty() => test.log.message(),
            _ => test.error.message(),
        };
        // The rest of what it said is gone.
        let kept = test.kept.min(name.len() + message.as_ref().map_or(0, String::len));
        self.kept = self.kept.saturating_sub(test.kept - kept);
        name.clone_into(&mut self.current);
        self.held.push(Done {
            name: name.to_owned(), status, duration: took.trim_end_matches(')').trim_end_matches('s').parse().unwrap_or(0.0), message, places,
            frames: Vec::new(), kept,
            // One that failed though none of its own did counts itself, or nothing would.
            holds: test.holds && (!failed || test.failed_inside),
        });
    }

    /// The results nothing more is said of: written, or kept until their package is named.
    fn release_held(&mut self) {
        let held = std::mem::take(&mut self.held);
        if let Some(folder) = self.tap.package.clone() { return self.write_all(&folder, held) }
        for mut done in held {
            // One that was not followed takes its room now.
            let fits = done.kept > 0 || self.room(done.name.len());
            if done.kept == 0 { done.kept = done.name.len() }
            if fits && self.waiting.len() < WAITING { self.waiting.push(done); continue }
            if fits { self.kept = self.kept.saturating_sub(done.kept) }
            self.lose();
        }
    }

    /// Text a test, the compiler or anything else printed.
    fn printed(&mut self, line: &str) {
        let quiet = self.running.is_empty();
        let logged = logged(line);
        // A test that still speaks did not panic: it printed the trace.
        if line.contains(ERROR) || logged.is_some() { self.crash.take_if(|c| c.tracing); }
        // Before the first test and after the last, a line may be the `go` command's own.
        if quiet && self.crash.is_none() {
            if let Some(package) = line.strip_prefix("# ") { return self.build(package) }
            if self.package_line(line) { return }
            if self.building {
                let room = self.room(line.len());
                if let Some((_, said)) = self.builds.last_mut().filter(|_| room) { said.begin(line) }
                return;
            }
        }
        if let Some(crash) = &mut self.crash {
            crash.read(line, &self.tap.home, &self.real);
            // Until its trace begins, it may be only what the test printed.
            if quiet || crash.tracing { return }
        } else if line.starts_with("panic: ") || line.starts_with("fatal error: ") {
            let mut crash = Crash { text: String::new(), recovered: false, tracing: false, function: String::new(), frames: Vec::new() };
            crash.say(line);
            self.crash = Some(crash);
            return;
        }
        let room = self.kept + line.len() <= KEPT;
        let Some(test) = self.running.get_mut(&self.current).filter(|_| room) else { return };
        let before = test.error.text.len() + test.log.text.len();
        let opened = line.contains(ERROR);
        if opened { self.in_error = true }
        if self.in_error {
            // What stands before it was printed without a newline.
            let line = line.split_once(ERROR).map_or(line, |(_, line)| line);
            let (line, closed) = line.split_once(ERROR_END).map_or((line, false), |(line, _)| (line, true));
            if opened { test.error.begin(indented(line, 4)) } else { test.error.add(indented(line, 8)) }
            if closed { self.in_error = false }
        } else if let Some(line) = logged {
            test.log.begin(line);
            test.logging = true;
        } else if test.logging && line.starts_with("        ") {
            test.log.add(indented(line, 8));
        } else { test.logging = false }
        let added = test.error.text.len() + test.log.text.len() - before;
        test.kept += added;
        self.kept += added;
    }

    /// `# example.com/shop/store [example.com/shop/store.test]`: what follows is the compiler's, or vet's after a second one
    /// in brackets.
    fn build(&mut self, line: &str) {
        self.building = true;
        let package = line.split(' ').next().unwrap_or_default().trim_matches(['[', ']']);
        if self.builds.last().is_some_and(|(last, _)| last == package) || !self.room(package.len()) { return }
        self.builds.push((package.to_owned(), Said::default()));
    }

    /// Whether `line` tells that a package's tests are over: `ok`, `FAIL` or `?`, a tab and its name.
    fn package_line(&mut self, line: &str) -> bool {
        let Some((word, rest)) = line.split_once('\t').filter(|(word, _)| ["ok", "FAIL", "?"].contains(&word.trim_end())) else { return false };
        let name = rest.split(['\t', ' ']).next().unwrap_or_default();
        let Some(folder) = self.folder(name) else { return false };
        (self.building, self.over) = (false, true);
        if rest.ends_with("[build failed]") || rest.ends_with("[setup failed]") { self.not_built(&folder, name) } else { self.package_over(&folder, word == "FAIL") }
        true
    }

    /// The folder of the package with import path `name`, when it is one of the run's: of its module, and the only one that runs.
    fn folder(&self, name: &str) -> Option<PathBuf> {
        let inside = name.strip_prefix(self.tap.module.as_str()).filter(|_| !self.tap.module.is_empty())?;
        let folder = if inside.is_empty() { self.tap.home.clone() } else { self.tap.home.join(inside.strip_prefix('/')?) };
        Some(folder).filter(|f| self.tap.package.as_ref().is_none_or(|p| p == f))
    }

    /// The tests of the package in `folder` are over; `failed` as Go says it.
    fn package_over(&mut self, folder: &Path, failed: bool) {
        let mut crash = self.crash.take();
        let mut done = std::mem::take(&mut self.waiting);
        done.append(&mut self.held);
        // A panic's text comes after the result of the test it ended, and of those that one is inside of.
        let inner = done.iter().rposition(|d| !done.iter().any(|o| outer(&o.name).any(|n| n == d.name)));
        if let Some(crash) = crash.as_mut()
            && let Some(d) = inner.and_then(|i| done.get_mut(i)).filter(|d| d.status == Status::Failed && (d.message.is_none() || crash.recovered))
        {
            d.message = Some(d.message.take().map_or_else(|| crash.text.clone(), |own| format!("{}\n{own}", crash.text)));
            d.frames = std::mem::take(&mut crash.frames);
        }
        // The innermost first: those they are inside of learn of it.
        let mut left: Vec<(String, Running)> = self.running.drain().collect();
        left.sort_by_key(|(_, t)| std::cmp::Reverse(t.order));
        let why = crash.as_ref().map(|c| format!(": {}", c.text.split("\n\trunning tests:").next().unwrap_or_default().trim_start_matches("panic: "))).unwrap_or_default();
        for (name, test) in left {
            let frames = crash.as_ref().map(|c| c.frames.clone()).unwrap_or_default();
            done.push(Done { name, status: Status::Error, duration: 0.0, message: Some(format!("{UNFINISHED}{why}")), places: Vec::new(), frames, holds: test.holds, kept: test.kept });
        }
        let silent = failed && !self.failed && !done.iter().any(|d| matches!(d.status, Status::Failed | Status::Error));
        self.write_all(folder, done);
        // It failed outside its tests: `TestMain` said so, or it ended before the first.
        if silent {
            let message = crash.map_or_else(|| "No test of it failed: the tab says why".to_owned(), |c| c.text);
            self.write_package(folder, "the run failed", None, &message);
        }
        self.failed = false;
        self.current.clear();
    }

    /// The tests of the package `name` in `folder` were not built.
    fn not_built(&mut self, folder: &Path, name: &str) {
        self.release_held();
        // What it needs may be what did not compile. Among several packages nothing says which that is.
        let only = self.tap.package.is_some() || self.builds.len() == 1;
        let own = self.builds.iter().find(|(p, _)| p.strip_suffix("_test").unwrap_or(p) == name).or_else(|| self.builds.first().filter(|_| only));
        let text = own.map_or("", |(_, said)| said.text.as_str());
        // As `go test ./...` leaves it out.
        if self.tap.package.is_none() && text.contains("build constraints exclude all Go files") { return }
        let place = text.lines().find_map(|l| {
            let (file, line, _) = place_in(l.strip_prefix("vet: ").unwrap_or(l))?;
            Some((crate::run_config::normal(&self.tap.cwd.join(file)), line))
        });
        let message = if text.is_empty() { "go test could not build it: the tab says why".to_owned() } else { text.to_owned() };
        self.write_package(folder, "does not compile", place, &message);
    }

    fn write_all(&mut self, folder: &Path, done: Vec<Done>) {
        if done.is_empty() { return }
        if self.package.as_ref().is_none_or(|p| p.folder != folder) { self.package = Some(Package::read(folder)) }
        for d in done {
            self.kept = self.kept.saturating_sub(d.kept);
            self.failed |= matches!(d.status, Status::Failed | Status::Error);
            let Some((file, line)) = self.package.as_ref().and_then(|p| p.place(&d.name)) else { self.lose(); continue };
            let said = d.places.iter().map(|(file, line)| (folder.join(file), *line, d.name.clone())).filter(|(file, ..)| file.is_file());
            let frames: Vec<_> = d.frames.iter().cloned().chain(said).collect();
            self.example(&file, line, &d.name, d.status, d.duration, d.message.as_deref(), &frames, if d.holds { Extent::Outer } else { Extent::Test }, None);
        }
    }

    /// An error of the package in `folder` as a whole, at `place`.
    fn write_package(&mut self, folder: &Path, what: &str, place: Option<(PathBuf, u32)>, message: &str) {
        let inside = folder.strip_prefix(&self.tap.home).unwrap_or(folder).to_string_lossy().into_owned();
        let name = if inside.is_empty() { self.tap.module.rsplit('/').next().unwrap_or_default().to_owned() } else { inside };
        let frames: Vec<_> = place.iter().map(|(file, line)| (file.clone(), *line, name.clone())).collect();
        let first = Package::read(folder).first;
        let Some((file, line)) = place.or_else(|| Some((first.clone()?, 1))) else { return self.lose() };
        self.example(&file, line, &format!("{name}: {what}"), Status::Error, 0.0, Some(message), &frames, Extent::Package, first.as_deref());
    }

    #[allow(clippy::too_many_arguments)]
    fn example(&mut self, file: &Path, line: u32, name: &str, status: Status, duration: f64, message: Option<&str>, frames: &[(PathBuf, u32, String)], extent: Extent, package: Option<&Path>) {
        let status = match status { Status::Passed => "passed", Status::Failed => "failed", Status::Error => "error", Status::Skipped | Status::Pending => "skipped" };
        let extent = match extent { Extent::Test => "test", Extent::Outer => "outer", Extent::Package => "package" };
        let backtrace: Vec<_> = frames.iter().map(|(file, line, label)| serde_json::json!({"file": file, "line": line, "label": label})).collect();
        let event = serde_json::json!({"event": "example", "file": file, "line": line, "name": name, "status": status, "duration": duration, "message": message, "backtrace": backtrace, "extent": extent, "package": package});
        self.pending.extend(event.to_string().into_bytes());
        self.pending.push(b'\n');
        self.wrote = true;
    }

    /// A result cannot be shown. The reader counts a line it does not know, and the run says that some are missing.
    fn lose(&mut self) {
        if !std::mem::replace(&mut self.lost, true) { self.pending.extend(b"{\"event\":\"lost\"}\n") }
    }
}

impl Crash {
    /// A line of its text. After a test's own, Go says that it saw it.
    fn say(&mut self, line: &str) {
        let text = line.trim_end_matches(" [recovered, repanicked]").trim_end_matches(" [recovered]");
        self.recovered |= text.len() < line.len();
        if !self.text.is_empty() { add(&mut self.text, "\n") }
        add(&mut self.text, text);
    }

    /// A line of its text or, from its first goroutine on, of its trace: a function, then its place on an indented line.
    fn read(&mut self, line: &str, home: &Path, real: &Path) {
        self.tracing |= line.starts_with("goroutine ");
        if !self.tracing {
            if !line.is_empty() { self.say(line) }
            return;
        }
        let Some(place) = line.strip_prefix('\t') else {
            let function = line.rsplit_once('(').map_or(line, |(f, _)| f);
            function.rsplit('/').next().unwrap_or_default().clone_into(&mut self.function);
            return;
        };
        let Some((file, number, _)) = place_in(place).filter(|_| self.frames.len() < FRAMES) else { return };
        let Some(inside) = [home, real].into_iter().find_map(|d| Path::new(file).strip_prefix(d).ok()) else { return };
        self.frames.push((home.join(inside), number, self.function.clone()));
    }
}

/// Adds `line` to a message, as much of it as is kept.
fn add(text: &mut String, line: &str) {
    text.push_str(line.get(..line.floor_char_boundary(MESSAGE.saturating_sub(text.len()))).unwrap_or_default());
}

/// The tests that `name` is inside of, by its name: `TestA/one/b` is in `TestA` and `TestA/one`.
fn outer(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('/').filter_map(|(i, _)| name.get(..i))
}

/// `line` without up to `most` spaces before it.
fn indented(line: &str, most: usize) -> &str {
    let spaces = line.bytes().take(most).take_while(|&b| b == b' ').count();
    line.get(spaces..).unwrap_or_default()
}

/// What `t.Log` writes in `line`, from its place on: it stands after four spaces, and after what was printed without a newline.
fn logged(line: &str) -> Option<&str> {
    let (before, _) = line.split_once(".go:")?;
    let (printed, _) = before.rsplit_once("    ")?;
    // More spaces before it go on with the text of the line above.
    if !printed.is_empty() && printed.trim_start_matches(' ').is_empty() { return None }
    line.get(printed.len() + 4..).filter(|l| place_in(l).is_some())
}

/// The Go file and line that `text` begins with (`store_test.go:16: got 1`), and what follows them.
fn place_in(text: &str) -> Option<(&str, u32, &str)> {
    let (stem, rest) = text.split_once(".go:")?;
    if stem.is_empty() || stem.contains([' ', ':']) { return None }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let line = rest.get(..digits)?.parse().ok()?;
    let rest = rest.get(digits..)?;
    Some((text.get(..stem.len() + 3)?, line, rest.strip_prefix(':').unwrap_or(rest)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Event, Example, Extent, Reader};

    /// A test file holding `functions`, each at its line.
    fn put(root: &Path, file: &str, functions: &[(usize, &str)]) {
        let mut lines = vec![String::new(); 60];
        for (line, name) in functions { lines[line - 1] = format!("func {name}(t *testing.T) {{") }
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), lines.join("\n")).unwrap();
    }

    /// The module `example.com/m`, its `store` folder with `TestA` at line 5, `TestB` at 9 and `TestAdd` at 20.
    fn module() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "store/a_test.go", &[(5, "TestA"), (9, "TestB"), (20, "TestAdd")]);
        put(d.path(), "store/cart.go", &[]);
        d
    }

    fn tap(root: &Path, module: &str, package: Option<&str>) -> GoTap {
        GoTap { file: root.join("report.jsonl"), cwd: root.to_path_buf(), home: root.to_path_buf(), module: module.into(), package: package.map(|p| root.join(p)) }
    }

    fn examples(tap: &GoTap, malformed: u64) -> Vec<Example> {
        let mut reader = Reader::new(tap.file.clone());
        let events = reader.poll().unwrap();
        assert_eq!(reader.malformed(), malformed);
        events.into_iter().map(|e| match e { Event::Example(e) => e, e => panic!("{e:?}") }).collect()
    }

    /// `file:line name status`, then `(holds)`, the message, and `@` with each frame.
    fn rows(root: &Path, examples: &[Example]) -> Vec<String> {
        let relative = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned();
        examples.iter().map(|e| {
            let holds = match e.extent { Extent::Test => "", Extent::Outer => " (holds)", Extent::Package => " (package)" };
            let message = e.message.as_ref().map(|m| format!(" {m:?}")).unwrap_or_default();
            let frames: String = e.backtrace.iter().map(|f| format!(" @{}:{} {}", relative(&f.file), f.line, f.label)).collect();
            format!("{}:{} {} {:?}{holds}{message}{frames}", relative(&e.file), e.line, e.name, e.status)
        }).collect()
    }

    /// The results `text` gives, read whole.
    fn results(root: &Path, package: Option<&str>, text: &str) -> Vec<String> {
        let tap = tap(root, "example.com/m", package);
        let _ = std::fs::remove_file(&tap.file);
        let mut reader = GoText::new(&tap).unwrap();
        reader.read(text.as_bytes()).unwrap();
        reader.end().unwrap();
        rows(root, &examples(&tap, 0))
    }

    /// The results of the two modules in `go_modules.txt`.
    const SPIKE: &[&str] = &[
        r#"internal/tax/tax_test.go:5 TestPanics Failed "panic: assignment to entry in nil map" @internal/tax/tax_test.go:7 tax.TestPanics"#,
        "store/store_test.go:8 TestTotal/empty Passed",
        "store/store_test.go:8 TestTotal/two_prices Passed",
        r#"store/store_test.go:8 TestTotal/wrong Failed "got 1, want 9" @store/store_test.go:16 TestTotal/wrong"#,
        "store/store_test.go:8 TestTotal/literal/name Passed",
        "store/store_test.go:8 TestTotal Failed (holds)",
        r#"store/store_test.go:26 TestSkipped Skipped "not today" @store/store_test.go:26 TestSkipped"#,
        "store/store_test.go:28 TestParallel/a Passed",
        r#"store/store_test.go:28 TestParallel/b Failed "b failed\nsecond line" @store/store_test.go:30 TestParallel/b"#,
        "store/store_test.go:28 TestParallel Failed (holds)",
        "store/store_test.go:38 FuzzTotal/seed#0 Passed",
        "store/store_test.go:38 FuzzTotal Passed (holds)",
        "store/store_test.go:33 ExampleTotal Passed",
    ];
    const PROBE: &[&str] = &[
        "a/a_test.go:5 TestOk Passed",
        r#"a/a_test.go:6 TestTable/one Failed "bad one\nmore" @a/a_test.go:10 TestTable/one"#,
        "a/a_test.go:6 TestTable/two_words Passed",
        "a/a_test.go:6 TestTable Failed (holds)",
        r#"b/b_test.go:5 b: does not compile Error (package) "b/b_test.go:5:28: undefined: x" @b/b_test.go:5 b"#,
        r#"c/c_test.go:8 TestExit Error "It did not finish""#,
        r#"d/d_test.go:8 TestSlow Error "It did not finish: test timed out after 1s" @d/d_test.go:8 d.TestSlow"#,
    ];

    #[test]
    fn go_tests_own_text_becomes_results() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        put(&root, "store/store_test.go", &[(8, "TestTotal"), (26, "TestSkipped"), (28, "TestParallel"), (33, "ExampleTotal"), (38, "FuzzTotal")]);
        put(&root, "internal/tax/tax_test.go", &[(5, "TestPanics"), (10, "TestNever")]);
        put(&root, "a/a_test.go", &[(5, "TestOk"), (6, "TestTable")]);
        put(&root, "b/b_test.go", &[(5, "TestB")]);
        put(&root, "c/c_test.go", &[(8, "TestExit")]);
        put(&root, "d/d_test.go", &[(8, "TestSlow")]);
        for (name, text, expected) in [("example.com/spike", include_str!("go_spike.txt"), SPIKE), ("example.com/probe", include_str!("go_probe.txt"), PROBE)] {
            let text = text.replace("/work/", &format!("{}/", root.display()));
            for (how, size, text) in [("whole", usize::MAX, text.clone()), ("byte by byte", 1, text.clone()), ("as a terminal has it", 100, text.replace('\n', "\r\n"))] {
                let tap = tap(&root, name, None);
                let _ = std::fs::remove_file(&tap.file);
                let mut reader = GoText::new(&tap).unwrap();
                for chunk in text.as_bytes().chunks(size) { reader.read(chunk).unwrap() }
                reader.end().unwrap();
                assert_eq!(rows(&root, &examples(&tap, 0)), expected, "{name} {how}");
                assert_eq!(reader.kept, 0, "nothing of a run that ended is kept");
            }
        }
    }

    #[test]
    fn results_of_one_package_come_as_they_end() {
        let d = module();
        let tap = tap(d.path(), "example.com/m", Some("store"));
        let mut reader = GoText::new(&tap).unwrap();
        reader.read(b"\x16=== RUN   TestA\n\x16--- PASS: TestA (0.25s)\n").unwrap();
        assert_eq!(examples(&tap, 0), [], "a panic's text may follow");
        reader.read(b"\x16=== NAME  \n\x16=== RUN   TestB\n").unwrap();
        let first = examples(&tap, 0);
        assert_eq!((rows(d.path(), &first), first[0].duration), (vec!["store/a_test.go:5 TestA Passed".to_owned()], 0.25));
    }

    #[test]
    fn printed_text_is_never_a_result() {
        let d = module();
        let text = "\x16=== RUN   TestA\n--- FAIL: TestOther (0.00s)\nok  \tx\t1s\nFAIL\texample.com/m/store\t1s\npanic: only a word\n# example.com/m/store\n    a_test.go:6: a log line\nno newline\x16--- PASS: TestA (0.00s)\n\x16=== NAME  \n\x16PASS\n\x16ok  \texample.com/m/store\t0.01s\n";
        for package in [Some("store"), None] { assert_eq!(results(d.path(), package, text), ["store/a_test.go:5 TestA Passed"]) }
    }

    #[test]
    fn a_test_that_never_reports_is_an_error() {
        let d = module();
        // Stopped in the middle, a test with a case that ended and one that did not.
        let text = "\x16=== RUN   TestA\n\x16=== RUN   TestA/one\n\x16--- PASS: TestA/one (0.00s)\n\x16=== NAME  TestA\n\x16=== RUN   TestA/two\n";
        assert_eq!(results(d.path(), Some("store"), text), ["store/a_test.go:5 TestA/one Passed", r#"store/a_test.go:5 TestA/two Error "It did not finish""#, r#"store/a_test.go:5 TestA Error (holds) "It did not finish""#]);
        // Another goroutine's panic ends the program without a result.
        let trace = format!("panic: boom\n\tas two lines\n\ngoroutine 8 [running]:\nexample.com/m/store.work(...)\n\t{0}/store/cart.go:9 +0x1\nruntime.goexit()\n\t/usr/local/go/src/runtime/asm.s:1 +0x1\nexit status 2\n\x16FAIL\texample.com/m/store\t0.1s\n", d.path().display());
        assert_eq!(results(d.path(), Some("store"), &format!("\x16=== RUN   TestB\n{trace}")), [r#"store/a_test.go:9 TestB Error "It did not finish: boom\n\tas two lines" @store/cart.go:9 store.work"#]);
        // The case that panicked, not the test it is in, says why.
        let text = format!("\x16=== RUN   TestA\n\x16=== RUN   TestA/one\n\x16--- FAIL: TestA/one (0.00s)\n\x16--- FAIL: TestA (0.00s)\n{trace}");
        assert_eq!(results(d.path(), Some("store"), &text), [r#"store/a_test.go:5 TestA/one Failed "panic: boom\n\tas two lines" @store/cart.go:9 store.work"#, "store/a_test.go:5 TestA Failed (holds)"]);
    }

    /// A panic's text from its trace on, in `store/cart.go`.
    fn trace(root: &Path) -> String {
        format!("\ngoroutine 7 [running]:\nexample.com/m/store.work(...)\n\t{}/store/cart.go:9 +0x1\n\x16FAIL\texample.com/m/store\t0.1s\nFAIL\n", root.display())
    }

    #[test]
    fn a_tests_own_panic_is_said_before_what_it_said_itself() {
        let d = module();
        let trace = trace(d.path());
        // It logged, it failed, or its panic has two lines: the panic is why it ended.
        for (said, panic, message) in [("    a_test.go:6: opening the cart", "boom", "opening the cart"), ("\x0f    a_test.go:6: total is wrong\x0e", "boom", "total is wrong"),
            ("    a_test.go:6: opening the cart", "boom\n\tand more", "opening the cart")] {
            let text = format!("\x16=== RUN   TestA\n{said}\n\x16--- FAIL: TestA (0.00s)\npanic: {panic} [recovered, repanicked]\n{trace}");
            for package in [Some("store"), None] {
                assert_eq!(results(d.path(), package, &text), [format!("store/a_test.go:5 TestA Failed {:?} @store/cart.go:9 store.work @store/a_test.go:6 TestA", format!("panic: {panic}\n{message}"))]);
            }
        }
        // That of a goroutine is not the last failed test's.
        let text = format!("\x16=== RUN   TestB\n\x16=== PAUSE TestB\n\x16=== RUN   TestA\n\x0f    a_test.go:6: total is wrong\x0e\n\x16--- FAIL: TestA (0.00s)\npanic: boom\n{trace}");
        assert_eq!(results(d.path(), None, &text), [r#"store/a_test.go:5 TestA Failed "total is wrong" @store/a_test.go:6 TestA"#,
            r#"store/a_test.go:9 TestB Error "It did not finish: boom" @store/cart.go:9 store.work"#]);
    }

    #[test]
    fn a_printed_panic_does_not_hide_what_the_test_says() {
        let d = module();
        let stack = "goroutine 7 [running]:\nruntime/debug.Stack()\n\t/usr/local/go/src/runtime/debug/stack.go:26 +0x5e\n";
        for printed in ["panic: boom\n".to_owned(), format!("panic: boom\n{stack}")] {
            let text = format!("\x16=== RUN   TestA\n{printed}\x0f    a_test.go:9: got 1, want 2\x0e\n\x16--- FAIL: TestA (0.00s)\n\x16=== NAME  \n\x16=== RUN   TestB\n{printed}    a_test.go:9: not today\n\x16--- SKIP: TestB (0.00s)\n\x16=== NAME  \n");
            assert_eq!(results(d.path(), Some("store"), &text), [r#"store/a_test.go:5 TestA Failed "got 1, want 2" @store/a_test.go:9 TestA"#, r#"store/a_test.go:9 TestB Skipped "not today" @store/a_test.go:9 TestB"#]);
        }
    }

    #[test]
    fn text_printed_without_a_newline_is_not_the_tests_message() {
        let d = module();
        let text = "\x16=== RUN   TestA\n...\x0f    a_test.go:7: got 1, want 2\x0e\n\x16--- FAIL: TestA (0.00s)\n\x16=== NAME  \n\x16=== RUN   TestB\n..    a_test.go:11: not today\n        nor tomorrow\n\x16--- SKIP: TestB (0.00s)\n\x16=== NAME  \n";
        assert_eq!(results(d.path(), Some("store"), text), [r#"store/a_test.go:5 TestA Failed "got 1, want 2" @store/a_test.go:7 TestA"#, r#"store/a_test.go:9 TestB Skipped "not today\nnor tomorrow" @store/a_test.go:11 TestB"#]);
    }

    #[test]
    fn what_passing_tests_log_costs_no_result() {
        let d = module();
        // More than is kept, none of it a message.
        let log = format!("    a_test.go:6: {}\n", "x".repeat(100)).repeat(500);
        let mut text: String = (0..200).map(|i| format!("\x16=== RUN   TestA/{i}\n{log}\x16--- PASS: TestA/{i} (0.00s)\n")).collect();
        text.push_str("\x16=== RUN   TestB\n\x0f    a_test.go:9: got 1, want 2\x0e\n\x16--- FAIL: TestB (0.00s)\n\x16FAIL\n\x16FAIL\texample.com/m/store\t0.1s\n");
        assert!(text.len() > KEPT);
        let found = results(d.path(), None, &text);
        assert_eq!((found.len(), found.last().map(String::as_str)), (201, Some(r#"store/a_test.go:9 TestB Failed "got 1, want 2" @store/a_test.go:9 TestB"#)));
    }

    #[test]
    fn a_run_that_chose_no_tests_is_no_error() {
        let d = module();
        // `TestMain` printed it and ended well. Delve does not say that the package is over.
        for text in ["# setting up\nno database, skipped\nok  \texample.com/m/store\t0.001s\n", "# setting up\nno database, skipped\n", "# example.com/m/store\n./cart.go:3:1: warning: old\nok  \texample.com/m/store\t0.001s\n"] {
            for package in [Some("store"), None] { assert_eq!(results(d.path(), package, text), [""; 0], "{text}") }
        }
    }

    #[test]
    fn a_package_that_is_not_built_blames_no_other() {
        let d = module();
        put(d.path(), "bad/a_test.go", &[(5, "TestBad")]);
        put(d.path(), "worse/a_test.go", &[(5, "TestWorse")]);
        let text = "# example.com/m/worse\nworse/a_test.go:5:29: expected '}'\nFAIL\texample.com/m/worse [setup failed]\n# example.com/m/bad\nbad/bad.go:3:23: cannot use x\nFAIL\texample.com/m/bad [build failed]\nFAIL\texample.com/m/store [build failed]\nFAIL\n";
        assert_eq!(results(d.path(), None, text), [
            r#"worse/a_test.go:5 worse: does not compile Error (package) "worse/a_test.go:5:29: expected '}'" @worse/a_test.go:5 worse"#,
            r#"bad/bad.go:3 bad: does not compile Error (package) "bad/bad.go:3:23: cannot use x" @bad/bad.go:3 bad"#,
            r#"store/a_test.go:1 store: does not compile Error (package) "go test could not build it: the tab says why""#]);
    }

    #[test]
    fn a_package_left_out_of_the_build_is_an_error_only_alone() {
        let d = module();
        let text = "# example.com/m/store\npackage example.com/m/store: build constraints exclude all Go files in /work/store\nFAIL\texample.com/m/store [setup failed]\nFAIL\n";
        assert_eq!(results(d.path(), None, text), [""; 0]);
        assert_eq!(results(d.path(), Some("store"), text), [r#"store/a_test.go:1 store: does not compile Error (package) "package example.com/m/store: build constraints exclude all Go files in /work/store""#]);
    }

    #[test]
    fn a_test_written_for_each_system_is_in_this_ones_file() {
        let d = tempfile::tempdir().unwrap();
        let (here, other) = if cfg!(target_os = "macos") { ("darwin", "windows") } else if cfg!(windows) { ("windows", "linux") } else { ("linux", "windows") };
        for (file, line) in [(format!("store/a_{here}_test.go"), 5), (format!("store/b_{other}_test.go"), 6)] { put(d.path(), &file, &[(line, "TestPath")]) }
        for (file, line) in [(format!("store/c_{here}_test.go"), 7), (format!("store/b_{other}_arm64_test.go"), 8), (format!("store/d_{other}_test.go"), 9)] { put(d.path(), &file, &[(line, "TestOpen")]) }
        let text = "\x16=== RUN   TestPath\n\x16--- PASS: TestPath (0.00s)\n\x16=== RUN   TestOpen\n\x16--- PASS: TestOpen (0.00s)\n\x16=== NAME  \n";
        assert_eq!(results(d.path(), Some("store"), text), [format!("store/a_{here}_test.go:5 TestPath Passed"), format!("store/c_{here}_test.go:7 TestOpen Passed")]);
    }

    #[test]
    fn a_package_that_fails_beside_its_tests_says_so() {
        let d = module();
        let text = "\x16=== RUN   TestA\n\x16--- PASS: TestA (0.00s)\n\x16=== NAME  \n\x16PASS\nleaked a goroutine\n\x16FAIL\texample.com/m/store\t0.1s\n";
        assert_eq!(results(d.path(), None, text), ["store/a_test.go:5 TestA Passed", r#"store/a_test.go:1 store: the run failed Error (package) "No test of it failed: the tab says why""#]);
        // `init` panics before any test runs.
        let text = "panic: no database\n\ngoroutine 1 [running]:\n\x16FAIL\texample.com/m/store\t0.1s\n";
        assert_eq!(results(d.path(), None, text), [r#"store/a_test.go:1 store: the run failed Error (package) "panic: no database""#]);
    }

    #[test]
    fn code_that_does_not_compile_is_an_error_at_its_line() {
        let d = module();
        // Its dependency is what does not compile.
        let text = "# example.com/m/lib\nstore/cart.go:3:1: syntax error\nstore/cart.go:4:1: too many errors\nFAIL\texample.com/m/store [build failed]\nFAIL\n";
        let error = r#"store/cart.go:3 store: does not compile Error (package) "store/cart.go:3:1: syntax error\nstore/cart.go:4:1: too many errors" @store/cart.go:3 store"#;
        assert_eq!(results(d.path(), None, text), [error]);
        // `dlv test` says no more than the compiler.
        assert_eq!(results(d.path(), Some("store"), "# example.com/m/store [example.com/m/store.test]\nstore/cart.go:3:1: syntax error\nstore/cart.go:4:1: too many errors\n"), [error]);
        let vet = "# example.com/m/store\n# [example.com/m/store]\nvet: store/a_test.go:7:2: Printf format %d\nFAIL\texample.com/m/store [build failed]\n";
        assert_eq!(results(d.path(), None, vet), [r#"store/a_test.go:7 store: does not compile Error (package) "vet: store/a_test.go:7:2: Printf format %d" @store/a_test.go:7 store"#]);
    }

    #[test]
    fn parallel_tests_keep_their_own_messages() {
        let d = module();
        // As a Go without the marks around an error's text writes it.
        let text = "\x16=== RUN   TestA\n\x16=== PAUSE TestA\n\x16=== NAME  \n\x16=== RUN   TestB\n\x16=== PAUSE TestB\n\x16=== NAME  \n\x16=== CONT  TestA\n    a_test.go:6: from a\n\x16=== CONT  TestB\n    a_test.go:10: from b\n        and on\nprinted\n\x16=== ATTR  TestA key value\n\x16=== NAME  TestA\n    a_test.go:7: more\n\x16--- FAIL: TestA (0.00s)\n\x16--- FAIL: TestB (0.00s)\n";
        assert_eq!(results(d.path(), Some("store"), text), [
            r#"store/a_test.go:5 TestA Failed "a_test.go:6: from a\na_test.go:7: more" @store/a_test.go:6 TestA @store/a_test.go:7 TestA"#,
            r#"store/a_test.go:9 TestB Failed "from b\nand on" @store/a_test.go:10 TestB"#]);
    }

    #[test]
    fn a_test_that_fails_by_itself_counts_beside_its_cases() {
        let d = module();
        let text = "\x16=== RUN   TestA\n\x16=== RUN   TestA/one\n\x16--- PASS: TestA/one (0.00s)\n\x16=== NAME  TestA\n\x0f    a_test.go:7: after them\x0e\n\x16--- FAIL: TestA (0.00s)\n\x16=== NAME  \n";
        assert_eq!(results(d.path(), Some("store"), text), ["store/a_test.go:5 TestA/one Passed", r#"store/a_test.go:5 TestA Failed "after them" @store/a_test.go:7 TestA"#]);
    }

    #[test]
    fn a_benchmark_ends_without_a_result() {
        let d = module();
        let text = "goos: linux\n\x16=== RUN   BenchmarkTotal\nBenchmarkTotal\nBenchmarkTotal-32    \t      10\t        36.10 ns/op\n\x16=== NAME  \n\x16PASS\ncoverage: 100.0% of statements\nok  \texample.com/m/store\t0.003s\n";
        for package in [Some("store"), None] { assert_eq!(results(d.path(), package, text), [""; 0]) }
    }

    #[test]
    fn a_run_from_a_folder_of_the_module_finds_its_places() {
        let d = module();
        // The compiler names files from the run's folder, a trace by their whole paths.
        let tap = GoTap { cwd: d.path().join("store"), ..tap(d.path(), "example.com/m", None) };
        let mut reader = GoText::new(&tap).unwrap();
        let trace = format!("\x16=== RUN   TestB\npanic: boom\n\ngoroutine 8 [running]:\nexample.com/m/lib.work(...)\n\t{0}/lib/lib.go:9 +0x1\n\x16FAIL\texample.com/m/store\t0.1s\n# example.com/m/store\n./cart.go:3:1: syntax error\nFAIL\texample.com/m/store [build failed]\n", d.path().display());
        reader.read(trace.as_bytes()).unwrap();
        assert_eq!(rows(d.path(), &examples(&tap, 0)), [
            r#"store/a_test.go:9 TestB Error "It did not finish: boom" @lib/lib.go:9 lib.work"#,
            r#"store/cart.go:3 store: does not compile Error (package) "./cart.go:3:1: syntax error" @store/cart.go:3 store"#]);
    }

    /// `LENZ_GO_TESTS=1` with `go` on `PATH`: the Go installed says what the texts kept here do.
    #[test]
    fn the_go_installed_gives_the_same_results() {
        if std::env::var_os("LENZ_GO_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let mut out: Option<PathBuf> = None;
        for line in include_str!("go_modules.txt").split_inclusive('\n') {
            if let Some(name) = line.strip_prefix("-- ").and_then(|l| l.strip_suffix(" --\n")) {
                let path = root.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, "").unwrap();
                out = Some(path);
                continue;
            }
            File::options().append(true).open(out.as_ref().unwrap()).unwrap().write_all(line.as_bytes()).unwrap();
        }
        for (name, expected) in [("spike", SPIKE), ("probe", PROBE)] {
            let home = root.join(name);
            let run = std::process::Command::new("sh").args(["-c", "exec go test -v=test2json -count=1 -timeout=1s ./... 2>&1"]).current_dir(&home).output().unwrap();
            let text = run.stdout;
            let tap = tap(&home, &format!("example.com/{name}"), None);
            let mut reader = GoText::new(&tap).unwrap();
            reader.read(&text).unwrap();
            reader.end().unwrap();
            assert_eq!(rows(&home, &examples(&tap, 0)), expected, "{name}\n{}", String::from_utf8_lossy(&text));
        }
    }

    #[test]
    fn long_output_stays_bounded() {
        let d = module();
        let tap = tap(d.path(), "example.com/m", Some("store"));
        let mut reader = GoText::new(&tap).unwrap();
        reader.read(b"\x16=== RUN   TestB\n").unwrap();
        for _ in 0..320 { reader.read(&[b'x'; 64 << 10]).unwrap() }
        assert!(reader.line.capacity() <= 2 * LINE, "{}", reader.line.capacity());
        reader.read(b"\n\x0f    a_test.go:10: long\n").unwrap();
        for _ in 0..100 { reader.read(format!("        {}\n", "y".repeat(10 << 10)).as_bytes()).unwrap() }
        for i in 0..100_000 { reader.read(format!("\x16=== RUN   TestA/{i}\n\x16=== PAUSE TestA/{i}\n").as_bytes()).unwrap() }
        assert!(reader.running.len() <= WAITING && reader.kept <= KEPT, "{} {}", reader.running.len(), reader.kept);
        reader.read(b"\x16--- PASS: TestA/99999 (0.00s)\n\x16--- FAIL: TestB (0.00s)\n\x16=== NAME  \n").unwrap();
        let found = examples(&tap, 0);
        assert_eq!(found.iter().map(|e| (e.name.as_str(), e.status)).collect::<Vec<_>>(), [("TestA/99999", Status::Passed), ("TestB", Status::Failed)]);
        assert!(found[1].message.as_ref().is_some_and(|m| m.starts_with("long\ny") && m.len() <= MESSAGE));

        // Several packages: what more tests than wait for their package's name did is said to be missing.
        let tap = GoTap { package: None, file: d.path().join("several.jsonl"), ..tap };
        let mut reader = GoText::new(&tap).unwrap();
        for i in 0..WAITING + 5 { reader.read(format!("\x16--- PASS: TestA/{i} (0.00s)\n").as_bytes()).unwrap() }
        reader.read(b"\x16ok  \texample.com/m/store\t1s\n\x16=== RUN   TestB\n\x16--- PASS: TestB (0.00s)\n\x16ok  \texample.com/m/store\t1s\n").unwrap();
        // One more is held back for a panic's text, and `TestB` came after them.
        assert_eq!(examples(&tap, 1).len(), WAITING + 2);
    }
}
