//! Rust's test results, read from the text of the run itself: `cargo test` has no other that every version gives.
//!
//! Cargo names each test program before it runs, and the program each test with its result. What a failed test printed comes
//! after the last of them. A test that prints straight to the terminal (`--nocapture`) could print another's result, so there
//! a test has passed only when its program says at the end that all but the ones it lists did.

use std::{collections::{HashMap, HashSet}, fs::File, io::Write, path::{Path, PathBuf}};

use super::{CargoTap, go::UNFINISHED};
use crate::run_config::{normal, rust::manifest::{self, Package, Program, ProgramKind}};

/// The most read of a line, kept of one test's message, and of all of them.
const LINE: usize = 1 << 20;
const MESSAGE: usize = 1 << 20;
const KEPT: usize = 8 << 20;
/// The most frames of a failure, and lines of what a program said before it died.
const FRAMES: usize = 50;
const LAST: usize = 10;
/// How rustdoc's name of a test in the documentation differs from the others: `total (line 4)`.
const DOCUMENTED: &str = "(line ";

/// Whether `name`, a result's, is of a test in the documentation.
pub(crate) fn documented(name: &str) -> bool {
    name.contains(DOCUMENTED) && name.ends_with(')')
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status { Passed, Failed, Ignored }

/// How a test program is over.
#[derive(Clone, Copy)]
enum Over<'a> {
    /// By its own last word.
    Ended,
    /// Cargo says how it died.
    Died(&'a str),
    /// Nothing more is said of it.
    Cut,
}

/// What a test said when it failed.
#[derive(Default)]
struct Said {
    /// The panics, each with the thread it was in.
    panics: Vec<(String, Panic)>,
    /// What stands outside them.
    rest: Panic,
}

#[derive(Default)]
struct Panic {
    text: String,
    places: Vec<(String, u32)>,
}

/// Which part of a failure's text a line goes on with.
#[derive(Clone, Copy, PartialEq)]
enum Part { Printed, Message, Trace }

/// A test program that runs, by its places in the workspace.
struct Running {
    /// Those that Cargo's words fit. Its first result says which one it is.
    may: Vec<(usize, usize)>,
    /// Rustdoc: its tests are named by their files.
    documented: bool,
    /// Its results have begun and its last line has not come.
    begun: bool,
    /// Cargo said that it failed, though it did not end.
    died: bool,
    results: HashMap<String, Status>,
    /// In the order they came, for those that wait for its end.
    waiting: Vec<(String, Option<String>)>,
    /// The names it lists at its end.
    listed: HashSet<String>,
    /// The test whose result comes at the end of a later line, and the last line's.
    open: Option<(String, Option<Status>)>,
    said: HashMap<String, Said>,
    /// Whose text the lines are, and how they go on.
    current: Option<(String, Part)>,
    /// After `failures:`, where the names are.
    listing: bool,
    last: std::collections::VecDeque<String>,
}

/// Reads a run of `cargo test`.
pub(crate) struct CargoText {
    tap: CargoTap,
    /// The workspace's folder as the system names it: a trace may say that one.
    real: PathBuf,
    out: File,
    /// Results to write once the bytes at hand are read.
    pending: Vec<u8>,
    line: Vec<u8>,
    program: Option<Running>,
    /// The first error of the compiler or of Cargo, and whether its text goes on.
    error: Option<(String, bool)>,
    /// The package that was not built.
    broken: Option<String>,
    ran: bool,
    kept: usize,
    lost: bool,
    /// Where each module of a program is, and where its files' functions and modules begin.
    modules: HashMap<(usize, usize, String), (PathBuf, usize)>,
    lines: HashMap<PathBuf, Vec<(String, u32)>>,
}

impl CargoText {
    pub(crate) fn new(tap: &CargoTap) -> std::io::Result<Self> {
        let out = File::options().create(true).append(true).open(&tap.file)?;
        let real = tap.workspace.dir.canonicalize().unwrap_or_else(|_| tap.workspace.dir.clone());
        Ok(Self { tap: tap.clone(), real, out, pending: Vec::new(), line: Vec::new(), program: None, error: None, broken: None, ran: false, kept: 0, lost: false, modules: HashMap::new(), lines: HashMap::new() })
    }

    /// Reads `bytes`, the next of the run's output. An error is the report's: nothing more can be written there.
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

    /// The run ended.
    pub(crate) fn end(&mut self) -> std::io::Result<()> {
        if !self.line.is_empty() { self.line_over() }
        self.program_over(Over::Cut);
        if !self.ran && let Some((text, _)) = self.error.take() { self.not_built(&text) }
        self.write()
    }

    fn write(&mut self) -> std::io::Result<()> {
        if self.pending.is_empty() { return Ok(()) }
        let written = self.out.write_all(&self.pending);
        self.pending.clear();
        written
    }

    fn keep(&mut self, bytes: &[u8]) {
        let room = LINE.saturating_sub(self.line.len()).min(bytes.len());
        self.line.extend_from_slice(bytes.get(..room).unwrap_or_default());
    }

    fn line_over(&mut self) {
        let line = std::mem::take(&mut self.line);
        let text = String::from_utf8_lossy(&line);
        let text = plain(&text);
        // Cargo draws its progress over itself.
        let text = text.trim_end_matches('\r');
        self.text(text.rsplit('\r').next().unwrap_or(text));
        // Its room is used again.
        self.line = line;
        self.line.clear();
    }

    fn text(&mut self, line: &str) {
        let testing = self.program.as_ref().is_some_and(|p| p.begun);
        if testing && self.program.as_ref().is_some_and(|p| !p.died) {
            if line.strip_prefix("test result: ").is_some_and(|r| r.starts_with("ok. ") || r.starts_with("FAILED. ")) { return self.program_over(Over::Ended) }
            // The compiler's and Cargo's own errors stand outside of a program's text.
            if (line.starts_with("error: test failed, to rerun pass") || line.starts_with("error: doctest failed, to rerun pass")) && let Some(p) = &mut self.program { p.died = true; return }
            return self.tested(line);
        }
        if testing && let Some((_, how)) = line.split_once("process didn't exit successfully: ") {
            let how = how.rsplit_once("` (").map_or(how, |(_, how)| how.trim_end_matches(')'));
            return self.program_over(Over::Died(how));
        }
        if let Some(header) = line.trim_start().strip_prefix("Running ").and_then(|h| h.strip_suffix(')')) && let Some((file, program)) = header.rsplit_once(" (") {
            self.program_over(Over::Cut);
            self.begin(self.running(file.strip_prefix("unittests ").unwrap_or(file), program), false);
        } else if let Some(name) = line.trim_start().strip_prefix("Doc-tests ") {
            self.program_over(Over::Cut);
            let may = self.all().filter(|(_, p)| p.kind == ProgramKind::Lib && p.name == name).map(|(at, _)| at).collect();
            self.begin(may, true);
        } else if line.strip_prefix("running ").and_then(|l| l.strip_suffix(" tests").or_else(|| l.strip_suffix(" test"))).is_some_and(|n| n.parse::<usize>().is_ok()) {
            // Without Cargo's word on it, it is the only one that runs.
            if self.program.is_none() { let may = self.tap.only.into_iter().collect(); self.begin(may, false) }
            if let Some(p) = &mut self.program { p.begun = true }
            self.ran = true;
        } else {
            self.compiler(line);
        }
    }

    /// A line of the compiler or of Cargo.
    fn compiler(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix("error: could not compile `") { self.broken = self.broken.take().or_else(|| Some(rest.split('`').next()?.to_owned())); }
        match &mut self.error {
            None if line.starts_with("error: ") || line.starts_with("error[") => self.error = Some((line.to_owned(), true)),
            Some((text, open)) if *open => if line.is_empty() { *open = false } else { add(text, line) },
            _ => {}
        }
    }

    /// Every program of the workspace, with its places in it.
    fn all(&self) -> impl Iterator<Item = ((usize, usize), &Program)> {
        self.tap.workspace.packages.iter().enumerate().flat_map(|(i, package)| package.programs.iter().enumerate().map(move |(j, p)| ((i, j), p)))
    }

    fn package(&self, at: (usize, usize)) -> Option<(&Package, &Program)> {
        let package = self.tap.workspace.packages.get(at.0)?;
        Some((package, package.programs.get(at.1)?))
    }

    /// The programs that `Running unittests src/lib.rs (target/debug/build/shop/4c8e/out/shop-4c8e)` may name.
    fn running(&self, file: &str, program: &str) -> Vec<(usize, usize)> {
        let built = Path::new(program);
        let name = built.file_stem().unwrap_or_default().to_string_lossy();
        let name = name.rsplit_once('-').map_or(&*name, |(name, _)| name);
        let fits: Vec<(usize, usize)> = self.all().filter(|(at, p)| p.name.replace('-', "_") == name.replace('-', "_") && self.package(*at).is_some_and(|(package, _)| package.dir.join(file) == p.root)).map(|(at, _)| at).collect();
        // Newer versions of Cargo build each package in a folder of its name.
        let own: Vec<(usize, usize)> = fits.iter().copied().filter(|at| self.package(*at).is_some_and(|(package, _)| built.components().any(|c| c.as_os_str() == package.name.as_str()))).collect();
        if own.len() == 1 { own } else { fits }
    }

    fn begin(&mut self, may: Vec<(usize, usize)>, documented: bool) {
        self.program = Some(Running { may, documented, begun: false, died: false, results: HashMap::new(), waiting: Vec::new(), listed: HashSet::new(), open: None, said: HashMap::new(), current: None, listing: false, last: Default::default() });
    }

    /// A line of a test program, from its first test to its last word.
    fn tested(&mut self, line: &str) {
        let captured = self.tap.captured;
        let Some(p) = &mut self.program else { return };
        if line == "failures:" || line == "successes:" {
            p.close();
            (p.current, p.listing) = (None, line == "failures:");
            return;
        }
        if p.listing && p.current.is_none() && let Some(name) = line.strip_prefix("    ") { p.listed.insert(own_name(name).to_owned()); return }
        // `---- cart::tests::adds stdout ----`.
        if let Some(name) = line.strip_prefix("---- ").and_then(|l| l.strip_suffix(" ----")).and_then(|l| l.strip_suffix(" stdout").or_else(|| l.strip_suffix(" stderr"))) {
            p.current = Some((own_name(name).to_owned(), Part::Printed));
            return;
        }
        if p.listing || p.current.as_ref().is_some_and(|(name, _)| captured && p.results.contains_key(name)) { return p.say(line, &mut self.kept) }
        let whole = line.strip_prefix("test ").and_then(|l| l.split_once(" ... "));
        if let Some((name, rest)) = whole {
            p.close();
            p.current = None;
            let name = own_name(name).to_owned();
            match result(rest) { Some((status, why)) => self.result(name, status, why), None => (p.open, p.last) = (Some((name, ending(rest))), Some(rest.to_owned()).filter(|r| !r.is_empty()).into_iter().collect()) }
            return;
        }
        if captured || line.is_empty() { return p.say(line, &mut self.kept) }
        // What another test printed may stand before it.
        let after = line.rfind("test ").and_then(|at| line.get(at + 5..)?.split_once(" ... ")).and_then(|(name, rest)| Some((own_name(name).to_owned(), result(rest)?)));
        if let Some((name, (status, why))) = after.filter(|_| p.open.is_none()) { return self.result(name, status, why) }
        if let Some((_, last)) = &mut p.open { *last = ending(line) }
        p.say(line, &mut self.kept);
    }

    fn result(&mut self, name: String, status: Status, why: Option<String>) {
        let captured = self.tap.captured;
        let Some(p) = &mut self.program else { return };
        if !p.note(&name, status) { return }
        // A failure waits for its text; where a test may print anything, all wait for the end.
        if captured && status != Status::Failed { self.example(&name, status, why.as_deref(), None) } else { p.waiting.push((name, why)) }
    }

    /// The program that ran is over: what waited for it is written.
    fn program_over(&mut self, over: Over) {
        let Some(p) = &mut self.program else { return };
        // The test that ran when it died has no result, whatever its last line ended with.
        match &mut p.open { Some((_, status)) if p.died => *status = None, open => if !matches!(over, Over::Ended) { *open = None } }
        p.close();
        let (waiting, open, dead) = (std::mem::take(&mut p.waiting), p.open.take(), p.died);
        let (results, mut listed) = (std::mem::take(&mut p.results), std::mem::take(&mut p.listed));
        let (mut said, last) = (std::mem::take(&mut p.said), std::mem::take(&mut p.last));
        for (name, why) in waiting {
            // Those it lists failed, whatever else was printed.
            let failed = listed.remove(&name) || results.get(&name) == Some(&Status::Failed);
            if failed { self.example(&name, Status::Failed, None, said.remove(&name)); continue }
            // One that died did not live to say that the others passed.
            if let (Over::Ended, Some(status)) = (over, results.get(&name)) { self.example(&name, *status, why.as_deref(), None) }
        }
        // Those a printed line passed for good, or whose own line another test's words spoiled.
        for name in listed { self.example(&name, Status::Failed, None, said.remove(&name)) }
        if dead {
            let how = if let Over::Died(how) = over { format!(": {how}") } else { String::new() };
            let mut message = format!("The test program ended before its tests did{how}");
            for line in last { add(&mut message, &line) }
            if let Some((name, _)) = open { self.failure(&name, &format!("{UNFINISHED}{how}")) }
            self.whole("the run failed", &message);
        }
        self.program = None;
        self.kept = 0;
        self.modules.clear();
    }

    /// Where the test `name` of the program that runs is: its file, its line, and its name in that file.
    fn place(&mut self, name: &str) -> Option<(PathBuf, u32, String)> {
        let p = self.program.as_ref()?;
        if p.documented {
            let (file, name) = name.split_once(" - ")?;
            let line = name.rsplit_once(DOCUMENTED).and_then(|(_, line)| line.trim_end_matches(')').parse().ok()).unwrap_or(1);
            return Some((self.file(file)?, line, name.to_owned()));
        }
        let may = p.may.clone();
        // Of several that Cargo's words fit, the one that has the test.
        let mut found = Vec::new();
        for at in &may {
            let Some((file, own)) = self.module(*at, name) else { continue };
            let line = self.line_of(&file, &own);
            if line.is_some() || may.len() == 1 { found.push((*at, (file, line.unwrap_or(1), own))) }
        }
        if found.len() != 1 { return None }
        let (at, place) = found.pop()?;
        if let Some(p) = &mut self.program { p.may = vec![at] }
        Some(place)
    }

    /// The file of program `at` that holds the test `name`, and its name there: the rest after its module's.
    fn module(&mut self, at: (usize, usize), name: &str) -> Option<(PathBuf, String)> {
        let within = name.rsplit_once("::").map_or("", |(module, _)| module);
        let key = (at.0, at.1, within.to_owned());
        if !self.modules.contains_key(&key) {
            let (package, program) = self.package(at)?;
            let parts: Vec<&str> = within.split("::").filter(|p| !p.is_empty()).map(|p| p.strip_prefix("r#").unwrap_or(p)).collect();
            let beside = program.root.parent()?;
            // One written in the first file is not in the file of that name, which may be another program's.
            let here = parts.first().is_some_and(|first| std::fs::read_to_string(&program.root).is_ok_and(|text| text.lines().filter_map(manifest::module).any(|(name, here)| here && name == *first)));
            let found = (1..=parts.len()).rev().filter(|_| !here).find_map(|n| {
                let dir = beside.join(parts.get(..n)?.iter().collect::<PathBuf>());
                [dir.with_extension("rs"), dir.join("mod.rs")].into_iter().find(|f| f.is_file() && !package.programs.iter().any(|p| p.root == *f)).map(|f| (f, n))
            }).unwrap_or_else(|| (program.root.clone(), 0));
            let (mut file, mut n) = found;
            while let Some(part) = parts.get(n) && let Some(next) = manifest::path_of(&file, part) { (file, n) = (next, n + 1) }
            self.modules.insert(key.clone(), (file, n));
        }
        let (file, n) = self.modules.get(&key)?;
        Some((file.clone(), name.splitn(n + 1, "::").last()?.to_owned()))
    }

    /// The line on which the test `name` begins in `file`; for one of its cases, the function's.
    fn line_of(&mut self, file: &Path, name: &str) -> Option<u32> {
        let lines = self.lines.entry(file.to_path_buf()).or_insert_with(|| names(&std::fs::read_to_string(file).unwrap_or_default()));
        let (mut from, mut found) = (0, None);
        for part in name.split("::") {
            let Some(at) = lines.get(from..)?.iter().position(|(own, _)| own == part) else { break };
            from += at + 1;
            found = lines.get(from - 1).map(|(_, line)| *line);
        }
        found
    }

    /// The project's file that `path` names, as the compiler has it: from the workspace's folder.
    fn file(&self, path: &str) -> Option<PathBuf> {
        let ws = &self.tap.workspace.dir;
        let own = Path::new(path).strip_prefix(&self.real).unwrap_or(Path::new(path));
        let file = normal(&ws.join(own));
        if file.starts_with(ws) && file.is_file() { return Some(file) }
        // Where a package is its own workspace's, but built from its folder.
        self.program.as_ref().and_then(|p| self.package(*p.may.first()?)).map(|(package, _)| normal(&package.dir.join(own))).filter(|f| f.starts_with(ws) && f.is_file())
    }

    fn example(&mut self, name: &str, status: Status, why: Option<&str>, said: Option<Said>) {
        let Some((file, line, own)) = self.place(name) else { return self.lose() };
        let (text, places) = said.map(|s| s.message(name)).unwrap_or_default();
        let message = if text.is_empty() { why.map(str::to_owned) } else { Some(text) };
        let (actual, expected) = message.as_deref().filter(|_| status == Status::Failed).and_then(values).unzip();
        let mut frames: Vec<serde_json::Value> = Vec::new();
        for (path, line) in places {
            let Some(file) = self.file(&path) else { continue };
            let frame = serde_json::json!({"file": file, "line": line, "label": own});
            if frames.len() < FRAMES && frames.last() != Some(&frame) { frames.push(frame) }
        }
        let status = match status { Status::Passed => "passed", Status::Failed => "failed", Status::Ignored => "skipped" };
        let kind = expected.is_some().then_some("text");
        self.event(serde_json::json!({"event": "example", "file": file, "line": line, "name": own, "status": status, "message": message, "kind": kind, "expected": expected, "actual": actual, "backtrace": frames}));
    }

    /// A test that has no result, for the reason `message`.
    fn failure(&mut self, name: &str, message: &str) {
        let Some((file, line, own)) = self.place(name) else { return self.lose() };
        self.event(serde_json::json!({"event": "example", "file": file, "line": line, "name": own, "status": "error", "message": message}));
    }

    /// An error of the program that ran as a whole.
    fn whole(&mut self, what: &str, message: &str) {
        let Some((name, root)) = self.program.as_ref().and_then(|p| self.package(*p.may.first()?)).map(|(_, p)| (p.name.clone(), p.root.clone())) else { return self.lose() };
        self.event(serde_json::json!({"event": "example", "file": root, "line": 1, "name": format!("{name}: {what}"), "status": "error", "message": message, "extent": "package", "package": root}));
    }

    /// No program was built, or Cargo did not begin: `error` says why.
    fn not_built(&mut self, error: &str) {
        let place = error.lines().find_map(|l| place(l.trim_start().strip_prefix("--> ")?)).and_then(|(file, line)| Some((self.file(file)?, line)));
        let packages = &self.tap.workspace.packages;
        let own = place.as_ref().and_then(|(file, _)| packages.iter().find(|p| file.starts_with(&p.dir)));
        let package = own.or_else(|| packages.iter().find(|p| Some(&p.name) == self.broken.as_ref())).or_else(|| packages.get(self.tap.only.map_or(0, |(i, _)| i)));
        let Some(package) = package else { return self.lose() };
        let only = self.tap.only.and_then(|at| self.package(at)).filter(|(p, _)| p.name == package.name).map(|(_, p)| p);
        let Some(root) = only.or_else(|| package.programs.first()).map(|p| p.root.clone()) else { return self.lose() };
        let (file, line) = place.clone().unwrap_or_else(|| (root.clone(), 1));
        let name = format!("{}: {}", package.name, if self.broken.is_some() { "does not compile" } else { "the run failed" });
        let frames: Vec<_> = place.iter().map(|(file, line)| serde_json::json!({"file": file, "line": line, "label": package.name})).collect();
        self.event(serde_json::json!({"event": "example", "file": file, "line": line, "name": name, "status": "error", "message": error, "backtrace": frames, "extent": "package", "package": root}));
    }

    fn event(&mut self, event: serde_json::Value) {
        self.pending.extend(event.to_string().into_bytes());
        self.pending.push(b'\n');
    }

    /// A result cannot be shown. The reader counts a line it does not know, and the run says that some are missing.
    fn lose(&mut self) {
        if !std::mem::replace(&mut self.lost, true) { self.pending.extend(b"{\"event\":\"lost\"}\n") }
    }
}

impl Running {
    /// Whether this is the result of a test that has none, or one that failed after all.
    fn note(&mut self, name: &str, status: Status) -> bool {
        match self.results.get_mut(name) {
            Some(old) => { if status == Status::Failed { *old = status } false }
            None => { self.results.insert(name.to_owned(), status); true }
        }
    }

    /// The test whose result was to come at the end of a line has it: the last line before now.
    fn close(&mut self) {
        let Some((name, Some(status))) = self.open.take_if(|(_, status)| status.is_some()) else { return };
        if self.note(&name, status) { self.waiting.push((name, None)) }
    }

    /// A line that no result is in: of a failure's text, or printed.
    fn say(&mut self, line: &str, kept: &mut usize) {
        let header = line.strip_prefix("thread '").and_then(|l| l.split_once(" panicked at "));
        if self.current.is_none() && header.is_none() && !line.is_empty() {
            if self.last.len() == LAST { self.last.pop_front(); }
            self.last.push_back(line.chars().take(500).collect());
        }
        if *kept + line.len() > KEPT { return }
        let mut named = None;
        if let Some((thread, at)) = header {
            let thread = thread.rsplit_once('\'').map_or(thread, |(name, _)| name);
            // Where nothing said whose text this is, the thread is called as the test, or is the only one.
            let test = self.current.as_ref().map(|(name, _)| name.clone()).filter(|name| self.results.contains_key(name)).or_else(|| self.open.as_ref().map(|(name, _)| name.clone())).unwrap_or_else(|| thread.to_owned());
            let panic = Panic { text: String::new(), places: place(at.trim_end_matches(':')).map(|(f, l)| (f.to_owned(), l)).into_iter().collect() };
            self.said.entry(test.clone()).or_default().panics.push((thread.to_owned(), panic));
            named = Some((test, Part::Message));
        }
        if named.is_some() { self.current = named; return }
        let Some((test, part)) = &mut self.current else { return };
        let said = self.said.entry(test.clone()).or_default();
        if line.starts_with("note: run with `RUST_BACKTRACE") || line.starts_with("note: Some details are omitted") { *part = Part::Printed; return }
        if line == "stack backtrace:" { *part = Part::Trace; return }
        if *part == Part::Trace {
            let at = line.trim_start().strip_prefix("at ").and_then(place);
            if let (Some((_, panic)), Some((file, line))) = (said.panics.last_mut(), at) && panic.places.len() < FRAMES { panic.places.push((file.to_owned(), line)) }
            if line.is_empty() || line.starts_with(' ') { return }
            *part = Part::Printed;
        }
        let own = line.starts_with("Error: ") || line.starts_with("note: ");
        if own && *part == Part::Printed { (*part, said.rest.text) = (Part::Message, String::new()); }
        *kept += line.len();
        match said.panics.last_mut() {
            Some((_, panic)) if *part == Part::Message => add(&mut panic.text, line),
            // Without a panic or an error of its own, all of it is why.
            None => add(&mut said.rest.text, line),
            _ => {}
        }
        if line.starts_with("note: test did not panic") && let Some(at) = line.rsplit(' ').next().and_then(place) { said.rest.places.push((at.0.to_owned(), at.1)) }
    }
}

impl Said {
    /// The message of the test `name`: its own panic first, then those of the threads it started.
    fn message(mut self, name: &str) -> (String, Vec<(String, u32)>) {
        self.panics.sort_by_key(|(thread, _)| thread != name);
        let (mut text, mut places) = (String::new(), Vec::new());
        for (i, (thread, panic)) in self.panics.into_iter().enumerate() {
            let own = panic.text.trim();
            if i == 0 { text = own.to_owned() } else { add(&mut text, &format!("\nthread '{thread}' panicked: {own}")) }
            places.extend(panic.places);
        }
        if text.is_empty() { text = self.rest.text.trim().to_owned() }
        places.extend(self.rest.places);
        (text, places)
    }
}

/// `line` without the terminal's codes for colours, links and progress.
pub(super) fn plain(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains('\x1b') { return line.into() }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('\x1b') {
        out.push_str(before);
        rest = match after.as_bytes().first() {
            Some(b'[') => after.get(1..).and_then(|a| a.split_once(|c: char| ('@'..='~').contains(&c))).map_or("", |(_, rest)| rest),
            Some(b']') => match (after.find('\x07'), after.find("\x1b\\")) {
                (Some(bell), end) if end.is_none_or(|end| bell < end) => after.get(bell + 1..).unwrap_or_default(),
                (_, Some(end)) => after.get(end + 2..).unwrap_or_default(),
                _ => "",
            },
            // `ESC ( B` chooses letters.
            Some(b'(' | b')') => after.get(2..).unwrap_or_default(),
            _ => after.chars().next().and_then(|c| after.get(c.len_utf8()..)).unwrap_or_default(),
        };
        // "Back to the first letters", at the end of a colour.
        rest = rest.strip_prefix('\x0f').unwrap_or(rest);
    }
    out.push_str(rest);
    out.into()
}

/// A test's name without what its attributes add to it.
fn own_name(name: &str) -> &str {
    ["should panic", "compile fail", "compile"].iter().find_map(|note| name.strip_suffix(note)?.strip_suffix(" - ")).unwrap_or(name)
}

/// The result that `text` is, and why a test was left out: `ok`, `FAILED`, `ignored, slow`, each perhaps with its time.
fn result(text: &str) -> Option<(Status, Option<String>)> {
    let text = text.trim_end();
    let text = text.rsplit_once(" <").filter(|(_, time)| time.ends_with("s>")).map_or(text, |(text, _)| text);
    match text {
        "ok" => Some((Status::Passed, None)),
        "FAILED" => Some((Status::Failed, None)),
        "ignored" => Some((Status::Ignored, None)),
        _ => text.strip_prefix("ignored, ").map(|why| (Status::Ignored, Some(why.to_owned()))),
    }
}

/// The result at the end of a line whose beginning a test printed.
fn ending(line: &str) -> Option<Status> {
    if line.ends_with("ok") { Some(Status::Passed) } else if line.ends_with("FAILED") { Some(Status::Failed) } else if line.ends_with("ignored") { Some(Status::Ignored) } else { None }
}

/// The file and line of `src/cart.rs:12:5`.
fn place(text: &str) -> Option<(&str, u32)> {
    let (rest, column) = text.rsplit_once(':')?;
    let (file, line) = rest.rsplit_once(':')?;
    column.parse::<u32>().ok()?;
    Some((file, line.parse().ok()?))
}

/// Adds `line` to a message, as much of it as is kept.
fn add(text: &mut String, line: &str) {
    if !text.is_empty() { text.push('\n') }
    text.push_str(line.get(..line.floor_char_boundary(MESSAGE.saturating_sub(text.len()))).unwrap_or_default());
}

/// Both values of a failed `assert_eq!`: what is on its left, then on its right.
fn values(message: &str) -> Option<(String, String)> {
    let (_, both) = message.split_once("\n  left: ")?;
    let (left, right) = both.split_once("\n right: ")?;
    // A text is compared by its lines, not by how they are written.
    let written = |v: &str| if v.starts_with('"') { serde_json::from_str::<String>(v).unwrap_or_else(|_| v.to_owned()) } else { v.to_owned() };
    let right = right.split("\n\nthread '").next().unwrap_or(right);
    Some((written(left), written(right)))
}

/// The functions and modules that begin on the lines of `text`, each with its line (from 1).
fn names(text: &str) -> Vec<(String, u32)> {
    text.lines().zip(1..).filter_map(|(line, number)| {
        if let Some((name, _)) = manifest::module(line) { return Some((name.to_owned(), number)) }
        let (before, rest) = line.split_once("fn ")?;
        if before.trim_start().starts_with("//") || before.ends_with(|c: char| c.is_alphanumeric() || c == '_') { return None }
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '#')).collect();
        Some((name, number)).filter(|(name, _)| !name.is_empty())
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Event, Example, Extent, Reader};
    use crate::run_config::{javascript::fixture::put, rust::manifest::workspace};

    const LIB: &str = "//! ```\n//! ```\nmod cart;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n    #[test]\n    fn wrong() {}\n    fn cases() {}\n    mod deep {\n        #[test]\n        fn wrong() {}\n    }\n}\n";
    const CART: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n";

    /// The results `text` gives, read `size` bytes at a time: `file:line name status`, then what kept it from running (`!`),
    /// the message, both values and `@` with each frame.
    fn read(root: &Path, more: impl Fn(&mut CargoTap), text: &str, size: usize) -> Vec<String> {
        let mut tap = CargoTap { file: root.join("report.jsonl"), workspace: workspace(root, root).unwrap(), only: None, captured: true };
        more(&mut tap);
        let _ = std::fs::remove_file(&tap.file);
        let mut reader = CargoText::new(&tap).unwrap();
        for chunk in text.as_bytes().chunks(size) { reader.read(chunk).unwrap() }
        reader.end().unwrap();
        assert_eq!(reader.kept, 0, "nothing of a run that ended is kept");
        let mut report = Reader::new(tap.file.clone());
        let events = report.poll().unwrap();
        let mut rows: Vec<String> = events.into_iter().map(|e| match e { Event::Example(e) => row(root, &e), e => panic!("{e:?}") }).collect();
        rows.extend((0..report.malformed()).map(|_| "lost".to_owned()));
        rows
    }

    fn row(root: &Path, e: &Example) -> String {
        let relative = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned();
        let whole = if e.extent == Extent::Package { assert!(e.package.is_some()); "!" } else { "" };
        let message = e.message.as_ref().map(|m| format!(" {m:?}")).unwrap_or_default();
        let values = e.expected.as_ref().map(|x| format!(" [{:?} not {x:?}]", e.actual.as_ref().unwrap())).unwrap_or_default();
        let frames: String = e.backtrace.iter().map(|f| format!(" @{}:{}", relative(&f.file), f.line)).collect();
        format!("{}:{} {} {:?}{whole}{message}{values}{frames}", relative(&e.file), e.line, e.name, e.status)
    }

    /// A package `shop` with a library, a binary, and a file of tests.
    fn shop() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        put(&root, "Cargo.toml", "[package]\nname = \"shop\"\n");
        for (file, text) in [("src/lib.rs", LIB), ("src/cart.rs", CART), ("src/main.rs", "mod serve;\nmod cart {\n    mod tests {\n        #[test]\n        fn adds() {}\n    }\n}\n"), ("src/serve/mod.rs", CART), ("tests/api.rs", CART), ("tests/tests.rs", CART)] { put(&root, file, text) }
        (d, root)
    }

    const LIB_RUNS: &str = "     Running unittests src/lib.rs (target/debug/build/shop/4c8e/out/shop-4c8e)\n\n";

    #[test]
    fn cargo_results_are_read() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        put(&root, "shop/Cargo.toml", "[workspace]\nmembers = [\"app\", \"core\"]\n");
        for (package, name) in [("app", "shop-app"), ("core", "shop-core")] { put(&root, &format!("shop/{package}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\n")) }
        for file in ["app/src/main.rs", "app/src/bin/report.rs"] { put(&root, &format!("shop/{file}"), "") }
        put(&root, "shop/core/src/lib.rs", "mod tests {\n    fn empty_is_free() {}\n    fn wrong() {}\n    fn panics() {}\n    fn slow() {}\n    mod deep {\n        fn result() {}\n        fn wrong() {}\n    }\n}\n");
        put(&root, "shop/core/tests/api.rs", "#[test]\nfn api() {}\n");
        put(&root, "kinds/Cargo.toml", "[package]\nname = \"kinds\"\n");
        put(&root, "kinds/src/lib.rs", "pub mod cart;\nmod tests {\n    fn cases() {}\n    fn table() {}\n    fn waits() {}\n    fn boom() {}\n    fn multi() {}\n    fn helper() {}\n}\n");
        put(&root, "kinds/src/cart.rs", "mod tests {\n    fn total() {}\n    fn loud() {}\n}\n");
        put(&root, "kinds/tests/dies.rs", "#[test]\nfn dies() {}\n");
        let shop: &[&str] = &[
            r#"core/src/lib.rs:5 tests::slow Skipped "slow""#, "core/src/lib.rs:8 tests::deep::wrong Passed", "core/src/lib.rs:2 tests::empty_is_free Passed", "core/src/lib.rs:4 tests::panics Passed",
            r#"core/src/lib.rs:7 tests::deep::result Failed "Error: \"not today\"""#,
            r#"core/src/lib.rs:3 tests::wrong Failed "assertion `left == right` failed: lists of numbers\n  left: [1, 2]\n right: [1, 3]" ["[1, 2]" not "[1, 3]"] @core/src/lib.rs:32"#,
            "core/tests/api.rs:2 api Passed", "core/src/lib.rs:1 (line 1) Passed",
        ];
        let kinds: &[&str] = &[
            "src/cart.rs:3 tests::loud Passed", "src/cart.rs:2 tests::total Passed", "src/lib.rs:3 tests::cases::case_2_same Passed", "src/lib.rs:4 tests::table::test_case_1_one_is_one Passed", "src/lib.rs:5 tests::waits Passed",
            "src/lib.rs:2 tests::any Passed",
            r#"src/lib.rs:3 tests::cases::case_1 Failed "assertion `left == right` failed\n  left: 1\n right: 2" ["1" not "2"] @src/lib.rs:8"#,
            r#"src/lib.rs:6 tests::boom Failed "index out of bounds: the len is 0 but the index is 1" @src/lib.rs:15"#,
            r#"src/lib.rs:8 tests::helper Failed "assertion `left == right` failed\n  left: 3\n right: 4" ["3" not "4"] @src/lib.rs:17"#,
            r#"src/lib.rs:7 tests::multi Failed "assertion `left == right` failed\n  left: \"a\\nb\"\n right: \"a\\nc\"" ["a\nb" not "a\nc"] @src/lib.rs:16"#,
            r#"src/lib.rs:4 tests::table::test_case_2_1_2_expects Failed "assertion `left == right` failed\n  left: 1\n right: 2" ["1" not "2"] @src/lib.rs:11"#,
            r#"tests/dies.rs:1 dies: the run failed Error! "The test program ended before its tests did: signal: 6, SIGABRT: process abort signal""#,
        ];
        for (folder, text, expected) in [("shop", include_str!("cargo_shop.txt"), shop), ("kinds", include_str!("cargo_kinds.txt"), kinds)] {
            // A terminal's line ends.
            let text = &text.replace('\n', "\r\n");
            for size in [usize::MAX, 1, 100] { assert_eq!(read(&root.join(folder), |_| {}, text, size), expected, "{folder} {size}") }
        }
    }

    #[test]
    fn results_land_in_their_file() {
        let (_d, root) = shop();
        let run = |header: &str, name: &str| read(&root, |_| {}, &format!("{header}\nrunning 1 test\ntest {name} ... ok\n\ntest result: ok. 1 passed\n"), usize::MAX);
        let (lib, main, api) = (LIB_RUNS, "     Running unittests src/main.rs (target/debug/deps/shop-1)\n", "     Running tests/api.rs (target/debug/deps/api-2)\n");
        assert_eq!(run(lib, "cart::tests::adds"), ["src/cart.rs:4 tests::adds Passed"]);
        assert_eq!(run(lib, "tests::deep::wrong"), ["src/lib.rs:13 tests::deep::wrong Passed"]);
        // The binary has a module of that name in its own file.
        assert_eq!(run(main, "cart::tests::adds"), ["src/main.rs:5 cart::tests::adds Passed"]);
        assert_eq!(run(main, "serve::tests::adds"), ["src/serve/mod.rs:4 tests::adds Passed"]);
        // `tests/tests.rs` is another program, not this one's module.
        assert_eq!(run(api, "tests::adds"), ["tests/api.rs:4 tests::adds Passed"]);
        assert_eq!(run("     Running tests/gone.rs (target/debug/deps/gone-2)\n", "x"), ["lost"]);

        // Two packages with a program of one name.
        put(&root, "Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n");
        for (package, test) in [("a", "pays"), ("b", "ships")] {
            put(&root, &format!("{package}/Cargo.toml"), &format!("[package]\nname = \"{package}\"\n"));
            put(&root, &format!("{package}/tests/api.rs"), &format!("#[test]\nfn both() {{}}\n#[test]\nfn {test}() {{}}\n"));
        }
        assert_eq!(run("     Running tests/api.rs (target/debug/build/b/77/out/api-77)\n", "both"), ["b/tests/api.rs:2 both Passed"]);
        assert_eq!(run(api, "ships"), ["b/tests/api.rs:4 ships Passed"]);
        assert_eq!(run(api, "both"), ["lost"], "nothing says which");
        // Only one runs: a debugger's run has no word of Cargo's.
        assert_eq!(read(&root, |t| t.only = Some((0, 0)), "running 1 test\ntest both ... ok\n\ntest result: ok. 1\n", 7), ["a/tests/api.rs:2 both Passed"]);
    }

    #[test]
    fn an_aborted_program_passes_nothing() {
        let (_d, root) = shop();
        let loud = |t: &mut CargoTap| t.captured = false;
        let end = "error: test failed, to rerun pass `--lib`\n\nCaused by:\n  process didn't exit successfully: `/x/shop-4c8e adds` (exit status: 3)\n";
        // One after the other, each result stands after what its test printed.
        let text = format!("{LIB_RUNS}running 3 tests\ntest tests::adds ... looks ok\nhalfok\ntest tests::wrong ... test cart::tests::adds ... ok\n");
        assert_eq!(read(&root, loud, &format!("{text}{end}"), 9), [r#"src/lib.rs:9 tests::wrong Error "It did not finish: exit status: 3""#, r#"src/lib.rs:1 shop: the run failed Error! "The test program ended before its tests did: exit status: 3\ntest cart::tests::adds ... ok""#]);
        // At its end a program lists those that failed: the others passed.
        let result = "xFAILED\ntest cart::tests::adds ... FAILED\n\nfailures:\n\nfailures:\n    cart::tests::adds\n    tests::wrong\n\ntest result: FAILED. 1 passed; 2 failed\n";
        assert_eq!(read(&root, loud, &format!("{text}{result}"), 9), ["src/lib.rs:7 tests::adds Passed", "src/lib.rs:9 tests::wrong Failed", "src/cart.rs:4 tests::adds Failed"]);
        // All at once: another's result, printed by a test, before its own and in the same line.
        let panicked = "thread 'cart::tests::adds' (7) panicked at src/cart.rs:4:5:\nassertion `left == right` failed: why\n  left: \"a\\u{e9}\"\n right: 2\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
        let text = format!("{LIB_RUNS}running 2 tests\nhalftest cart::tests::adds ... ok\n\n{panicked}xtest tests::adds ... ok\ntest cart::tests::adds ... FAILED\n\nfailures:\n\nfailures:\n    cart::tests::adds\n\ntest result: FAILED. 1 passed; 1 failed\n");
        assert_eq!(read(&root, loud, &text, 11), [r#"src/cart.rs:4 tests::adds Failed "assertion `left == right` failed: why\n  left: \"a\\u{e9}\"\n right: 2" ["\"a\\u{e9}\"" not "2"] @src/cart.rs:4"#, "src/lib.rs:7 tests::adds Passed"]);
        // What it said before it died, and the next program after it.
        let text = format!("{LIB_RUNS}running 2 tests\ntest tests::adds ... ok\n\nthread 'tests::wrong' (7) has overflowed its stack\nfatal runtime error: stack overflow, aborting\nerror: test failed, to rerun pass `--lib`\n\nCaused by:\n  process didn't exit successfully: `/x/shop-4c8e` (signal: 6, SIGABRT: process abort signal)\n     Running tests/api.rs (target/debug/deps/api-2)\n\nrunning 1 test\ntest tests::adds ... ok\n\ntest result: ok. 1 passed\n");
        assert_eq!(read(&root, |_| {}, &text, 13), ["src/lib.rs:7 tests::adds Passed", r#"src/lib.rs:1 shop: the run failed Error! "The test program ended before its tests did: signal: 6, SIGABRT: process abort signal\nthread 'tests::wrong' (7) has overflowed its stack\nfatal runtime error: stack overflow, aborting""#, "tests/api.rs:4 tests::adds Passed"]);
        // Stopped by its user it has no error.
        assert_eq!(read(&root, |_| {}, &format!("{LIB_RUNS}running 2 tests\ntest tests::adds ... ok\n"), 13), ["src/lib.rs:7 tests::adds Passed"]);
        assert_eq!(read(&root, loud, &format!("{LIB_RUNS}running 2 tests\ntest tests::adds ... ok\n"), 13), Vec::<String>::new());
    }

    #[test]
    fn a_failures_text_says_why() {
        let (_d, root) = shop();
        let of = |said: &str| read(&root, |_| {}, &format!("{LIB_RUNS}running 1 test\ntest tests::wrong - should panic ... FAILED\n\nfailures:\n\n---- tests::wrong stdout ----\n{said}\n\nfailures:\n    tests::wrong\n\ntest result: FAILED. 0 passed\n"), usize::MAX).remove(0);
        assert_eq!(of("test tests::adds ... ok\nnote: test did not panic as expected at src/lib.rs:11:28"), r#"src/lib.rs:9 tests::wrong Failed "note: test did not panic as expected at src/lib.rs:11:28" @src/lib.rs:11"#);
        assert_eq!(of("\nthread 'tests::wrong' (4) panicked at src/lib.rs:12:59:\nthat\nnote: panic did not contain expected string\n      panic message: \"that\"\n expected substring: \"this\""),
            r#"src/lib.rs:9 tests::wrong Failed "that\nnote: panic did not contain expected string\n      panic message: \"that\"\n expected substring: \"this\"" @src/lib.rs:12"#);
        assert_eq!(of("Error: ParseIntError { kind: InvalidDigit }"), r#"src/lib.rs:9 tests::wrong Failed "Error: ParseIntError { kind: InvalidDigit }""#);
        // Its own panic first; a trace leads through the project alone.
        assert_eq!(of("printed\n\nthread '<unnamed>' (5) panicked at src/cart.rs:10:45:\ninner\nstack backtrace:\n   0: core::panicking::panic\n             at /rustc/9/library/core/src/panicking.rs:1:2\n   1: shop::cart::go\n             at ./src/cart.rs:12:3\nnote: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.\n\nthread 'tests::wrong' (4) panicked at src/lib.rs:10:69:\ncalled `Result::unwrap()` on an `Err` value: Any { .. }\n"),
            r#"src/lib.rs:9 tests::wrong Failed "called `Result::unwrap()` on an `Err` value: Any { .. }\n\nthread '<unnamed>' panicked: inner" @src/lib.rs:10 @src/cart.rs:10 @src/cart.rs:12"#);
        let doc = "   Doc-tests shop\n\nrunning 1 test\ntest src/cart.rs - cart::total (line 4) ... FAILED\n\nfailures:\n\n---- src/cart.rs - cart::total (line 4) stdout ----\nTest executable failed (exit status: 101).\n\nstderr:\n\nthread 'main' (4) panicked at /tmp/rustdoctestB/doctest_bundle_2024.rs:14:1:\nno\n\n\n\nfailures:\n    src/cart.rs - cart::total (line 4)\n\ntest result: FAILED. 0 passed\n";
        assert_eq!(read(&root, |_| {}, doc, 5), [r#"src/cart.rs:4 cart::total (line 4) Failed "no""#]);
    }

    #[test]
    fn a_build_error_is_one_failure() {
        let (_d, root) = shop();
        let text = "\x1b[1m\x1b[92m   Compiling\x1b[0m shop v0.0.0 (/work/shop)\r\nwarning: unused\r\n --> src/lib.rs:1:1\r\n\r\n\x1b[1m\x1b[91merror[E0308]\x1b[0m\x1b[1m: mismatched types\x1b[0m\r\n \x1b[1m\x1b[94m--> \x1b[0msrc/cart.rs:2:16\r\n  |\r\n2 | fn x() -> u8 { \"a\" }\r\n\r\nerror: could not compile `shop` (lib) due to 1 previous error\r\nwarning: build failed, waiting for other jobs to finish...\r\nerror[E0425]: cannot find function\r\n --> src/lib.rs:2:29\r\n";
        for size in [1, 4096] { assert_eq!(read(&root, |_| {}, text, size), [r#"src/cart.rs:2 shop: does not compile Error! "error[E0308]: mismatched types\n --> src/cart.rs:2:16\n  |\n2 | fn x() -> u8 { \"a\" }" @src/cart.rs:2"#]) }
        assert_eq!(read(&root, |t| t.only = Some((0, 2)), "error: no test target named `nope` in default-run packages\n", 3), [r#"tests/api.rs:1 shop: the run failed Error! "error: no test target named `nope` in default-run packages""#]);
        // Progress is drawn over itself, and a link is no text.
        assert_eq!(plain("\x1b]9;4;1;50\x1b\\    Building [=> ] 1/2\r\x1b[K\x1b]8;;file:///x\x07src\x1b]8;;\x07 \x1b[32mok\x1b(B\x1b[m\x1b"), "    Building [=> ] 1/2\rsrc ok");
        // screen's and tmux's terminals end a colour so, and so does the one of a debugged program.
        assert_eq!(plain("test a ... \x1b[32mok\x1b[m\x0f"), "test a ... ok");
    }

    /// What a test writes to the terminal itself, or a program it starts, no harness keeps back.
    #[test]
    fn a_failure_is_one_whatever_was_printed() {
        let (_d, root) = shop();
        let failed = "\nfailures:\n\n---- cart::tests::adds stdout ----\n\nthread 'cart::tests::adds' (7) panicked at src/cart.rs:4:5:\nboom\n\n\nfailures:\n    cart::tests::adds\n\ntest result: FAILED. 1 passed; 1 failed\n";
        let text = format!("{LIB_RUNS}running 2 tests\ntest cart::tests::adds ... ok\ntest tests::adds ... ok\ntest cart::tests::adds ... FAILED\n{failed}");
        assert_eq!(read(&root, |_| {}, &text, 11), ["src/cart.rs:4 tests::adds Passed", "src/lib.rs:7 tests::adds Passed", r#"src/cart.rs:4 tests::adds Failed "boom" @src/cart.rs:4"#], "the last one counts");
        // Printed before it in its line.
        let text = format!("{LIB_RUNS}running 2 tests\ntest tests::adds ... ok\nprogress...test cart::tests::adds ... FAILED\n{failed}");
        assert_eq!(read(&root, |_| {}, &text, 11), ["src/lib.rs:7 tests::adds Passed", r#"src/cart.rs:4 tests::adds Failed "boom" @src/cart.rs:4"#]);
    }

    /// A module may be in a file of another name.
    #[test]
    fn results_land_in_the_file_that_a_path_names() {
        let (_d, root) = shop();
        put(&root, "src/cart.rs", "pub fn one() {}\n#[cfg(test)]\n#[path = \"cart_tests.rs\"]\nmod tests;\n");
        put(&root, "src/cart_tests.rs", "use super::*;\nmod deep {\n    #[test]\n    fn is_one() {}\n}\n");
        let text = format!("{LIB_RUNS}running 1 test\ntest cart::tests::deep::is_one ... ok\n\ntest result: ok. 1 passed\n");
        assert_eq!(read(&root, |_| {}, &text, 11), ["src/cart_tests.rs:4 deep::is_one Passed"]);
    }

    #[test]
    fn ten_thousand_results_are_read_in_time() {
        let (_d, root) = shop();
        put(&root, "src/cart.rs", &format!("mod tests {{\n{}}}\n", (0..10_000).map(|i| format!("    #[test]\n    fn t{i}() {{}}\n")).collect::<String>()));
        let failed = |i: &usize| i.is_multiple_of(10);
        let name = |i: usize| format!("cart::tests::t{i}");
        let results: String = (0..10_000).map(|i| format!("test {} ... {}\n", name(i), if failed(&i) { "FAILED" } else { "ok" })).collect();
        let texts: String = (0..10_000).filter(failed).map(|i| format!("---- {0} stdout ----\n\nthread '{0}' (1) panicked at src/cart.rs:{1}:9:\n{2}\n\n", name(i), i + 2, "x".repeat(2000))).collect();
        let listed: String = (0..10_000).filter(failed).map(|i| format!("    {}\n", name(i))).collect();
        let text = format!("{LIB_RUNS}running 10000 tests\n{results}\nfailures:\n\n{texts}\nfailures:\n{listed}\ntest result: FAILED. 9000 passed; 1000 failed\n");
        for captured in [true, false] {
            let start = std::time::Instant::now();
            let rows = read(&root, |t| t.captured = captured, &text, 4096);
            let took = start.elapsed();
            assert_eq!((rows.len(), rows.iter().filter(|r| r.contains(" Failed \"xxx")).count()), (10_000, 1000));
            assert!(took < std::time::Duration::from_secs(10), "{took:?}");
            println!("10,000 results in {took:?}");
        }
    }
}
