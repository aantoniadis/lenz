//! The results of test runs, for the gutter marks, Show Difference, Next Failure and the Test Results list.
//!
//! Results are kept per file by test name, so a mark stays on its test while the file is edited, and a later run of
//! one test replaces only that test's result. They last until Lenz exits; closing a file keeps them.

use crate::run_config::{Tests, ruby::RSPEC_TESTS, test_framework};
use crate::test_items::{TabTests, Test};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How one test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Outcome {
    Passed,
    Failed,
    /// It raised before (or instead of) failing an expectation.
    Error,
    /// Pending or skipped.
    Skipped,
    /// Stop ended the run while it ran: no result, and no failure.
    Stopped,
}

impl Outcome {
    pub fn failed(self) -> bool {
        matches!(self, Outcome::Failed | Outcome::Error)
    }

    pub fn label(self) -> &'static str {
        match self {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::Error => "error",
            Outcome::Skipped => "skipped",
            Outcome::Stopped => "stopped",
        }
    }

    /// Which of a test's results its mark shows, when it has several (a loop's, a table's): the lowest.
    fn rank(self) -> u8 {
        match self {
            Outcome::Failed => 0,
            Outcome::Error => 1,
            Outcome::Skipped => 2,
            Outcome::Passed => 3,
            Outcome::Stopped => 4,
        }
    }
}

/// What a test's run control shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    /// Not run (since Lenz started), or its result was replaced by a run that has not reached it.
    NotRun,
    Running,
    Ended(Outcome),
}

impl Mark {
    /// The mark of a test that ended so: one that was stopped is as if it had not run.
    pub fn ended(outcome: Outcome) -> Mark {
        if outcome == Outcome::Stopped { Mark::NotRun } else { Mark::Ended(outcome) }
    }

    /// One character for the mark, the same in both adapters.
    pub fn glyph(self) -> char {
        match self {
            Mark::NotRun => '▶',
            Mark::Running => '●',
            Mark::Ended(Outcome::Passed) => '✓',
            Mark::Ended(Outcome::Failed | Outcome::Error) => '✗',
            Mark::Ended(Outcome::Skipped | Outcome::Stopped) => '○',
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mark::NotRun => "not run",
            Mark::Running => "running",
            Mark::Ended(o) => o.label(),
        }
    }

    /// Its colour in palette `p`, the same in both adapters: the accent to run, the terminal's yellow while running,
    /// the added-file green for passed, the error colour for failed and dim for skipped (the glyph says it too).
    pub fn color(self, p: &lenz_content::theme::Palette) -> u32 {
        match self {
            // Green, as other editors' run buttons: the glyph, not the colour, tells it from a pass.
            Mark::NotRun => lenz_content::branches::FileStatus::Added.color(p),
            Mark::Running => p.accent,
            Mark::Ended(Outcome::Passed) => lenz_content::branches::FileStatus::Added.color(p),
            Mark::Ended(Outcome::Failed | Outcome::Error) => p.error,
            Mark::Ended(Outcome::Skipped | Outcome::Stopped) => p.dim,
        }
    }
}

/// A run control as a view draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    /// 0-based line it sits on (the test's first line).
    pub line: usize,
    pub group: bool,
    pub mark: Mark,
    /// The file changed on disk after this result was recorded.
    pub stale: bool,
}

impl Control {
    /// Its mark's colour on background `bg`, half faded toward it when the file changed after the result.
    pub fn color(&self, p: &lenz_content::theme::Palette, bg: u32) -> u32 {
        let c = self.mark.color(p);
        if self.stale { lenz_content::theme::mix(c, bg, 0.5) } else { c }
    }
}

/// Two values a failed comparison left, ready to diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub json: bool,
    pub expected: String,
    pub actual: String,
    /// Either value was cut at the reporter's bound.
    pub truncated: bool,
    /// The project file the expected value was read from, when exactly one read during the test matched it.
    pub fixture: Option<PathBuf>,
}

/// One place in a failure's backtrace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub file: PathBuf,
    /// 1-based.
    pub line: u32,
    pub label: String,
}

/// One test's last result.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Its name as the reporter called it.
    pub name: String,
    /// The test it is a result of, as the open file calls it (see [`crate::test_items`]), where the reporter named it otherwise:
    /// a title that a loop filled in.
    pub of: Option<String>,
    /// 1-based line it was defined on when it ran.
    pub line: u32,
    pub outcome: Outcome,
    pub message: Option<String>,
    pub difference: Option<Arc<Difference>>,
    pub frames: Vec<Frame>,
    pub duration: f64,
    pub run: u64,
    pub extent: Extent,
    /// For what kept a package from running: a file of its, which runs it again.
    pub package: Option<PathBuf>,
}

/// What a result is of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Extent {
    /// One test.
    #[default]
    Test,
    /// A test with tests of its own, which have their results: it adds none to the counts, and is no failure beside theirs.
    Outer,
    /// No test: what kept a whole package from running its tests. The next run forgets it.
    Package,
}

impl Entry {
    /// Where the failure happened in its own file: the innermost backtrace frame there, else the test's line.
    pub fn failure_line(&self, file: &Path) -> u32 {
        self.frames.iter().find(|f| f.file == file).map_or(self.line, |f| f.line)
    }
}

#[derive(Debug, Clone, Default)]
struct FileResults {
    entries: Vec<Entry>,
    /// When the run started, the file's modification time; a later one makes its results stale.
    modified: Option<std::time::SystemTime>,
    stale: bool,
}

/// A run that has not finished: what it targets, for the Running marks.
#[derive(Debug, Clone)]
struct Running {
    run: u64,
    /// By file, the names of the tests (a group covers its tests); `None` for the whole file.
    targets: HashMap<PathBuf, Vec<Option<String>>>,
    /// Files that the command that runs now reported without being asked for them.
    unasked: HashSet<PathBuf>,
}

/// A finished run's counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
}

impl Summary {
    /// Counts one test's outcome.
    pub fn add(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Passed => self.passed += 1,
            Outcome::Failed | Outcome::Error => self.failed += 1,
            Outcome::Skipped => self.skipped += 1,
            Outcome::Stopped => {}
        }
    }

    /// Counts what `other` counted.
    pub(crate) fn join(&mut self, other: Summary) {
        self.passed += other.passed;
        self.failed += other.failed;
        self.skipped += other.skipped;
    }

    pub fn total(&self) -> usize {
        self.passed + self.failed + self.skipped
    }
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} passed, {} failed", self.passed, self.failed)?;
        if self.skipped > 0 { write!(f, ", {} skipped", self.skipped)?; }
        Ok(())
    }
}

/// All the results Lenz holds.
#[derive(Debug, Clone, Default)]
pub struct TestResults {
    files: HashMap<PathBuf, FileResults>,
    running: Option<Running>,
    /// The last run's id, and the failures it reported in order (file, name, line).
    last: u64,
    failures: Vec<(PathBuf, String, u32)>,
    /// The files it was asked for or reported.
    last_files: BTreeSet<PathBuf>,
    /// Its tests that began and have not ended: where each is, and its name.
    begun: Vec<(PathBuf, u32, String)>,
    revision: u64,
}

/// Whether `name` is `prefix` or one of its tests, which one of `apart` stands between (`Post` holds `Post saves`, `PostTest`
/// holds `PostTest#test_a`).
pub(crate) fn within(name: &str, prefix: &str, apart: &[char]) -> bool {
    name.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with(apart))
}

/// How the framework of `file`'s tests names them: Ruby's way where its name does not say (an example written elsewhere).
pub(crate) fn naming(file: &Path) -> &'static Tests {
    file.to_str().and_then(test_framework).and_then(|k| k.tests).unwrap_or(&RSPEC_TESTS)
}

impl TestResults {
    /// Changes whenever a mark may have.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    /// A run starts: the results it will replace are dropped and its targets show as running.
    pub(crate) fn start(&mut self, run: u64, targets: Vec<(PathBuf, Option<String>)>) {
        for results in self.files.values_mut() { results.entries.retain(|e| e.extent != Extent::Package) }
        let mut running: HashMap<PathBuf, Vec<Option<String>>> = HashMap::new();
        for (file, name) in targets {
            let within = naming(&file).within;
            let results = self.files.entry(file.clone()).or_default();
            match &name {
                None => results.entries.clear(),
                Some(name) => results.entries.retain(|e| !within(&e.name, name) && !e.of.as_ref().is_some_and(|of| within(of, name))),
            }
            results.modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            results.stale = false;
            running.entry(file).or_default().push(name);
        }
        self.last_files = running.keys().cloned().collect();
        self.running = Some(Running { run, targets: running, unasked: HashSet::new() });
        self.last = run;
        self.failures.clear();
        self.begun.clear();
        self.revision += 1;
    }

    pub(crate) fn record(&mut self, file: PathBuf, entry: Entry) {
        self.seen(&file);
        let exact = naming(&file).exact;
        let failure = (entry.outcome.failed() && entry.extent != Extent::Outer && entry.run == self.last).then(|| (file.clone(), entry.name.clone(), entry.line));
        let entries = &mut self.files.entry(file).or_default().entries;
        // Where names are not exact, two tests may have one name, and a test that is reported twice keeps its worse result.
        let old = entries.iter_mut().find(|e| e.name == entry.name && (exact || e.line == entry.line));
        let known = old.as_ref().is_some_and(|e| e.run == entry.run && e.outcome.failed());
        match old {
            Some(old) if !exact && old.run == entry.run && old.outcome.rank() < entry.outcome.rank() => {}
            Some(old) => *old = entry,
            None => entries.push(entry),
        }
        if !known { self.failures.extend(failure) }
        self.revision += 1;
    }

    /// The last run reported something of `file`.
    fn seen(&mut self, file: &Path) {
        if self.last_files.contains(file) { return }
        self.last_files.insert(file.to_path_buf());
        if let Some(running) = &mut self.running { running.unasked.insert(file.to_path_buf()); }
    }

    /// The test `name` on 1-based `line` of `file` begins.
    pub(crate) fn begin(&mut self, file: PathBuf, line: u32, name: String) {
        self.seen(&file);
        self.begun.push((file, line, name));
        self.revision += 1;
    }

    /// What began as `name` in `file` is over.
    pub(crate) fn end(&mut self, file: &Path, name: &str) {
        let before = self.begun.len();
        self.begun.retain(|(f, _, n)| f != file || n != name);
        if self.begun.len() != before { self.revision += 1 }
    }

    /// The tests that never ended, once the command that ran them did.
    pub(crate) fn take_begun(&mut self) -> Vec<(PathBuf, u32, String)> {
        std::mem::take(&mut self.begun)
    }

    /// The tests that run now, as far as the runner says so: where each is, and its name.
    pub fn begun(&self) -> &[(PathBuf, u32, String)] {
        &self.begun
    }

    /// The files that the last run was asked for or reported, by path. They stay when it ends.
    pub fn last_files(&self) -> &BTreeSet<PathBuf> {
        &self.last_files
    }

    /// The last run's results of `file`, in the order they came.
    pub fn last_entries(&self, file: &Path) -> impl Iterator<Item = &Entry> {
        self.entries(file).iter().filter(|e| e.run == self.last)
    }

    /// What the last run's results add up to.
    pub fn last_summary(&self) -> Summary {
        let mut all = Summary::default();
        for e in self.last_files.iter().flat_map(|f| self.last_entries(f)).filter(|e| e.extent != Extent::Outer) { all.add(e.outcome) }
        all
    }

    /// The files of the last run's failures, in the order they were reported, a file with several more than once.
    pub(crate) fn failed_files(&self) -> impl Iterator<Item = &Path> {
        self.failures.iter().map(|(file, ..)| file.as_path())
    }

    /// Whether the command that runs `file` has not ended.
    pub fn still_runs(&self, file: &Path) -> bool {
        self.running.as_ref().is_some_and(|r| r.targets.contains_key(file) || r.unasked.contains(file))
    }

    /// Of run `run` only the tests of `files` still run.
    pub(crate) fn run_only(&mut self, run: u64, files: &HashSet<&Path>) {
        if let Some(running) = self.running.as_mut().filter(|r| r.run == run) {
            running.targets.retain(|file, _| files.contains(file.as_path()));
            running.unasked.clear();
            self.revision += 1;
        }
    }

    pub(crate) fn finish(&mut self, run: u64) {
        if self.running.as_ref().is_some_and(|r| r.run == run) {
            self.running = None;
            self.revision += 1;
        }
    }

    /// The file changed on disk: results recorded before are stale (a no-op when its time is unchanged).
    pub(crate) fn changed(&mut self, file: &Path) {
        let Some(results) = self.files.get_mut(file) else { return };
        if results.stale { return; }
        let now = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        if now != results.modified && !results.entries.is_empty() {
            results.stale = true;
            self.revision += 1;
        }
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }

    pub fn entries(&self, file: &Path) -> &[Entry] {
        self.files.get(file).map_or(&[], |r| r.entries.as_slice())
    }

    pub fn stale(&self, file: &Path) -> bool {
        self.files.get(file).is_some_and(|r| r.stale)
    }

    /// What the last run left out.
    pub(crate) fn left_out(&self) -> impl Iterator<Item = (&Path, &Entry)> {
        self.files.iter().flat_map(|(file, r)| r.entries.iter().filter(|e| e.run == self.last && e.outcome == Outcome::Skipped).map(|e| (file.as_path(), e)))
    }

    /// The last run's failures, in the order they were reported.
    pub fn failures(&self) -> impl Iterator<Item = (&Path, &Entry)> {
        self.failures.iter().filter_map(|(file, name, line)| {
            let exact = naming(file).exact;
            let entry = self.entries(file).iter().find(|e| &e.name == name && (exact || e.line == *line) && e.run == self.last && e.outcome.failed())?;
            Some((file.as_path(), entry))
        })
    }

    /// The results of `test` in `file`, which are several for one that a loop writes; none of a group's tests.
    pub(crate) fn entries_of<'e>(&'e self, file: &Path, test: &Test<'_>) -> Vec<&'e Entry> {
        entries_in(self.entries(file), test, naming(file).exact)
    }

    /// The mark of `test` in `file`.
    pub fn mark(&self, file: &Path, test: &Test<'_>) -> Mark {
        self.mark_in(file, naming(file), self.entries(file), test)
    }

    /// [`TestResults::mark`] of `test` with `file`'s `naming` and `entries`, looked up once for all a view's controls.
    fn mark_in(&self, file: &Path, naming: &Tests, entries: &[Entry], test: &Test<'_>) -> Mark {
        let within = naming.within;
        let name = test.item.name.as_str();
        let entry = entries_in(entries, test, naming.exact).into_iter().min_by_key(|e| e.outcome.rank());
        // A test's cases have results of their own, where a name says whose they are.
        let holds = test.is_group() || naming.exact;
        if let Some(running) = &self.running {
            let targeted = running.targets.get(file).is_some_and(|names| names.iter().any(|target| target.as_deref().is_none_or(|t| within(name, t) || (holds && within(t, name)))));
            let done = entry.is_some_and(|e| e.run == running.run);
            if targeted && (!done || test.is_group()) {
                return Mark::Running;
            }
        }
        if let Some(e) = entry {
            // Its own tests may have run without the others, whose failures stay.
            let failed = e.extent == Extent::Outer && entries.iter().any(|e| e.outcome.failed() && e.name != name && within(&e.name, name));
            return Mark::ended(if failed { Outcome::Failed } else { e.outcome });
        }
        if !holds { return Mark::NotRun; }
        let mut any = false;
        let mut outcome = Outcome::Passed;
        // A title that is filled in when it runs may fit a neighbour's too: then the line says which are its own.
        let here = |e: &Entry| !test.is_group() && e.line as usize == test.first_line + 1;
        let some = entries.iter().any(|e| here(e) && within(&e.name, name));
        let held = |e: &Entry| within(&e.name, name) || e.of.as_ref().is_some_and(|of| within(of, name));
        for e in entries.iter().filter(|e| e.outcome != Outcome::Stopped && held(e) && (!some || here(e))) {
            any = true;
            match e.outcome {
                Outcome::Failed | Outcome::Error => return Mark::Ended(Outcome::Failed),
                Outcome::Skipped if outcome == Outcome::Passed => outcome = Outcome::Skipped,
                _ => {}
            }
        }
        if any { Mark::Ended(outcome) } else { Mark::NotRun }
    }

    /// The run controls on lines `rows` of a tab showing `file` with `tests`.
    pub fn controls(&self, file: &Path, tests: &TabTests, rows: std::ops::Range<usize>) -> Vec<Control> {
        let (stale, naming, entries) = (self.stale(file), naming(file), self.entries(file));
        let mut out: Vec<Control> = Vec::new();
        for test in tests.starting_in(rows) {
            // One control per line: the outermost test's.
            if out.last().is_some_and(|c| c.line == test.first_line) { continue; }
            out.push(Control { line: test.first_line, group: test.is_group(), mark: self.mark_in(file, naming, entries, &test), stale });
        }
        out
    }

    /// What a pointer over the control on `line` (or the status bar) says: `Run “Post saves” (failed)`. Built only
    /// when asked, not for every control drawn.
    pub fn tooltip(&self, file: &Path, tests: &TabTests, line: usize) -> Option<String> {
        let test = tests.starting(line)?;
        let mark = self.mark(file, &test);
        let what = if test.is_group() { "Run tests in" } else { "Run" };
        let state = match (mark, self.stale(file)) {
            (Mark::NotRun, _) => String::new(),
            (mark, true) => format!(" ({}, file changed since)", mark.label()),
            (mark, false) => format!(" ({})", mark.label()),
        };
        Some(format!("{what} “{}”{state}", crate::test_items::short_name(&test)))
    }
}

/// A test's own entries among its file's `entries`: by name, else, where that is not `exact`, by the line it ran on (a group
/// has no line of its own). Of tests with one name each has those on its line, while the lines are where they were.
fn entries_in<'e>(entries: &'e [Entry], test: &Test<'_>, exact: bool) -> Vec<&'e Entry> {
    let name = &test.item.name;
    if exact { return entries.iter().find(|e| e.name == *name).into_iter().collect() }
    let here = |e: &Entry| !test.is_group() && e.line as usize == test.first_line + 1;
    let mut own: Vec<&Entry> = entries.iter().filter(|e| e.name == *name || e.of.as_ref() == Some(name)).collect();
    if own.iter().any(|e| here(e)) { own.retain(|e| here(e)) }
    if own.is_empty() { own = entries.iter().filter(|e| here(e)).collect() }
    own
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_content::highlight::{Language, Want, parse_with};

    fn tests(src: &str) -> TabTests {
        let items = parse_with(Language::Ruby, src.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        TabTests::new(Arc::new(items), 1)
    }
    fn entry(name: &str, line: u32, outcome: Outcome, run: u64) -> Entry {
        Entry { name: name.into(), of: None, line, outcome, message: None, difference: None, frames: vec![], duration: 0.0, run, extent: Extent::Test, package: None }
    }
    fn marks(r: &TestResults, file: &Path, t: &TabTests) -> Vec<(usize, char)> {
        r.controls(file, t, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
    }

    const SPEC: &str = "describe 'Post' do\n  it 'saves' do\n  end\n\n  it 'loads' do\n  end\nend\n";

    #[test]
    fn marks_have_their_own_colours_and_stale_results_fade() {
        use lenz_content::theme::{mix, DARCULA, LIGHT};
        for p in [DARCULA, LIGHT] {
            // The run button is green like a pass (▶ and ✓ tell them apart); the others have their own colours.
            let green = lenz_content::branches::FileStatus::Added.color(&p);
            assert_eq!((Mark::NotRun.color(&p), Mark::Ended(Outcome::Passed).color(&p)), (green, green));
            let marks = [Mark::NotRun, Mark::Running, Mark::Ended(Outcome::Failed), Mark::Ended(Outcome::Skipped)];
            let colours: std::collections::HashSet<u32> = marks.iter().map(|m| m.color(&p)).collect();
            assert_eq!(colours.len(), marks.len());
            assert_eq!(Mark::Ended(Outcome::Error).color(&p), p.error);
            let mut c = Control { line: 0, group: false, mark: Mark::Ended(Outcome::Failed), stale: false };
            assert_eq!(c.color(&p, p.gutter_bg), p.error);
            c.stale = true;
            assert_eq!(c.color(&p, p.gutter_bg), mix(p.error, p.gutter_bg, 0.5));
        }
    }

    #[test]
    fn marks_follow_the_run_and_groups_add_up() {
        let file = Path::new("/p/spec/post_spec.rb");
        let t = tests(SPEC);
        let mut r = TestResults::default();
        assert_eq!(marks(&r, file, &t), [(0, '▶'), (1, '▶'), (4, '▶')]);
        r.start(1, vec![(file.into(), None)]);
        assert_eq!(marks(&r, file, &t), [(0, '●'), (1, '●'), (4, '●')]);
        r.record(file.into(), entry("Post saves", 2, Outcome::Passed, 1));
        assert_eq!(marks(&r, file, &t), [(0, '●'), (1, '✓'), (4, '●')]);
        r.record(file.into(), entry("Post loads", 5, Outcome::Failed, 1));
        r.finish(1);
        assert_eq!(marks(&r, file, &t), [(0, '✗'), (1, '✓'), (4, '✗')]);
        assert_eq!(r.failures().map(|(_, e)| e.name.as_str()).collect::<Vec<_>>(), ["Post loads"]);
        // Running one test keeps the other's result.
        r.start(2, vec![(file.into(), Some("Post loads".into()))]);
        assert_eq!(marks(&r, file, &t), [(0, '●'), (1, '✓'), (4, '●')]);
        r.record(file.into(), entry("Post loads", 5, Outcome::Passed, 2));
        r.finish(2);
        assert_eq!(marks(&r, file, &t), [(0, '✓'), (1, '✓'), (4, '✓')]);
        assert_eq!(r.failures().count(), 0);
        // What a run left out is of that run alone.
        r.start(3, vec![(file.into(), None)]);
        r.record(file.into(), entry("Post saves", 2, Outcome::Skipped, 3));
        r.finish(3);
        assert_eq!(r.left_out().map(|(_, e)| e.name.as_str()).collect::<Vec<_>>(), ["Post saves"]);
        r.start(4, vec![(file.into(), Some("Post loads".into()))]);
        r.finish(4);
        assert_eq!(r.left_out().count(), 0);
    }

    #[test]
    fn a_result_named_otherwise_is_found_by_its_line() {
        let file = Path::new("/gem/test/calc_test.rb");
        let t = tests("describe 'Calc' do\n  it 'adds' do\n  end\nend\n");
        let mut r = TestResults::default();
        r.record(file.into(), entry("Calc#test_0001_adds", 2, Outcome::Failed, 0));
        assert_eq!(marks(&r, file, &t), [(0, '✗'), (1, '✗')]);
    }

    #[test]
    fn names_hold_their_tests_only_at_a_boundary() {
        let ruby = naming(Path::new("/p/spec/post_spec.rb")).within;
        assert!(ruby("Post saves", "Post") && ruby("PostTest#test_a", "PostTest") && ruby("Post", "Post"));
        assert!(!ruby("Postal saves", "Post") && !ruby("GET /users/1", "GET /users"));
        let go = naming(Path::new("/p/store/cart_test.go")).within;
        assert!(go("TestTotal/two_prices", "TestTotal") && !go("TestTotals", "TestTotal") && !go("TestTotal/a.b", "TestTotal/a"));
        let js = naming(Path::new("/p/src/cart.test.ts")).within;
        assert!(js("Cart › adds", "Cart") && js("Cart › price 2", "Cart › price %i") && js("Cart › price 2", "Cart") && js("1 is 2 › a", "$a.b is ${two()} › a"));
        assert!(!js("Cart items › adds", "Cart") && !js("Cart", "Cart › adds") && !js("Cart › prices 2 a", "Cart › price %i of") && !js("Cart › price 2 › x", "Cart › price %i › y"));
    }

    #[test]
    fn ruby_groups_with_a_slash_keep_their_own_marks() {
        let file = Path::new("/p/spec/api_spec.rb");
        let t = tests("describe 'GET /users' do\n  it 'lists' do\n  end\nend\n\ndescribe 'GET /users/1' do\n  it 'shows' do\n  end\nend\n");
        let mut r = TestResults::default();
        r.start(1, vec![(file.into(), None)]);
        r.record(file.into(), entry("GET /users lists", 2, Outcome::Passed, 1));
        r.record(file.into(), entry("GET /users/1 shows", 7, Outcome::Failed, 1));
        r.finish(1);
        assert_eq!(marks(&r, file, &t), [(0, '✓'), (1, '✓'), (5, '✗'), (6, '✗')]);
        r.start(2, vec![(file.into(), Some("GET /users".into()))]);
        assert_eq!(marks(&r, file, &t), [(0, '●'), (1, '●'), (5, '✗'), (6, '✗')]);
    }

    #[test]
    fn a_table_shows_its_failed_row() {
        let text = "describe('Cart', () => {\n  test.each([1, 2, 3])('price %i', (n) => {});\n  test('price of all', () => {});\n});\n";
        let items = parse_with(Language::JavaScript, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        let (t, file) = (TabTests::new(Arc::new(items), 1), Path::new("/p/src/cart.test.js"));
        let mut r = TestResults::default();
        r.start(1, vec![(file.into(), None)]);
        for (name, outcome) in [("Cart › price 1", Outcome::Passed), ("Cart › price 2", Outcome::Failed), ("Cart › price 3", Outcome::Passed)] { r.record(file.into(), entry(name, 2, outcome, 1)) }
        // Its title fits the table's too: its own line says that it is not of it.
        r.record(file.into(), entry("Cart › price of all", 3, Outcome::Passed, 1));
        r.finish(1);
        assert_eq!(marks(&r, file, &t), [(0, '✗'), (1, '✗'), (2, '✓')]);
        assert_eq!(r.entries(file).len(), 4);
        r.record(file.into(), entry("Cart › price 2", 2, Outcome::Passed, 2));
        r.record(file.into(), entry("Cart › price of all", 3, Outcome::Failed, 2));
        assert_eq!(marks(&r, file, &t), [(0, '✗'), (1, '✓'), (2, '✗')]);
    }

    const CART_TEST: &str = "package store\n\nfunc TestTotal(t *testing.T) {\n\tt.Run(\"empty\", func(t *testing.T) {})\n\tfor _, c := range cases {\n\t\tt.Run(c.name, func(t *testing.T) {})\n\t}\n}\n\nfunc TestTax(t *testing.T) {}\n";

    fn go_tests() -> TabTests {
        let items = parse_with(Language::Go, CART_TEST.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        TabTests::new(Arc::new(items), 1)
    }

    #[test]
    fn a_test_with_its_own_tests_is_no_failure_beside_theirs() {
        let (file, t) = (Path::new("/p/store/cart_test.go"), go_tests());
        let mut r = TestResults::default();
        r.start(1, vec![(file.into(), None)]);
        r.record(file.into(), entry("TestTotal/empty", 3, Outcome::Passed, 1));
        r.record(file.into(), entry("TestTotal/wrong", 3, Outcome::Failed, 1));
        assert_eq!(marks(&r, file, &t), [(2, '●'), (3, '✓'), (9, '●')], "one in a loop is not the test it is in");
        r.record(file.into(), Entry { extent: Extent::Outer, ..entry("TestTotal", 3, Outcome::Failed, 1) });
        r.finish(1);
        assert_eq!(marks(&r, file, &t), [(2, '✗'), (3, '✓'), (9, '▶')]);
        assert_eq!(r.failures().map(|(_, e)| e.name.as_str()).collect::<Vec<_>>(), ["TestTotal/wrong"]);
    }

    #[test]
    fn a_case_that_failed_still_marks_its_test_after_another_case_passed() {
        let (file, t) = (Path::new("/p/store/cart_test.go"), go_tests());
        let mut r = TestResults::default();
        let outer = |outcome, run| Entry { extent: Extent::Outer, ..entry("TestTotal", 3, outcome, run) };
        r.start(1, vec![(file.into(), None)]);
        r.record(file.into(), entry("TestTotal/wrong", 3, Outcome::Failed, 1));
        r.record(file.into(), outer(Outcome::Failed, 1));
        // Go says that the outer test passed, since only this case of it ran.
        r.start(2, vec![(file.into(), Some("TestTotal/empty".into()))]);
        r.record(file.into(), entry("TestTotal/empty", 3, Outcome::Passed, 2));
        r.record(file.into(), outer(Outcome::Passed, 2));
        r.finish(2);
        assert_eq!(marks(&r, file, &t), [(2, '✗'), (3, '✓'), (9, '▶')]);
        r.start(3, vec![(file.into(), Some("TestTotal/wrong".into()))]);
        r.record(file.into(), entry("TestTotal/wrong", 3, Outcome::Passed, 3));
        r.record(file.into(), outer(Outcome::Passed, 3));
        assert_eq!(marks(&r, file, &t), [(2, '✓'), (3, '✓'), (9, '▶')]);
    }

    const PRICES_TEST: &str = "def test_prices(n):\n    pass\n\ndef test_total():\n    pass\n\ndef test_total_tax():\n    pass\n\nclass TestCart:\n    def test_method(self):\n        pass\n\n    def test_other(self):\n        pass\n";

    #[test]
    fn a_case_marks_its_test() {
        let items = parse_with(Language::Python, PRICES_TEST.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        let (file, t) = (Path::new("/p/tests/test_cart.py"), TabTests::new(Arc::new(items), 1));
        let mut r = TestResults::default();
        r.start(1, vec![(file.into(), None)]);
        for (name, outcome) in [("test_prices[two]", Outcome::Failed), ("test_prices[one: a[b]]", Outcome::Passed), ("test_total_tax", Outcome::Passed), ("TestCart::test_method", Outcome::Passed), ("TestCart::test_other", Outcome::Skipped)] {
            r.record(file.into(), entry(name, 1, outcome, 1));
        }
        assert_eq!(marks(&r, file, &t), [(0, '●'), (3, '●'), (6, '✓'), (9, '●'), (10, '✓'), (13, '○')]);
        r.finish(1);
        assert_eq!(marks(&r, file, &t), [(0, '✗'), (3, '▶'), (6, '✓'), (9, '○'), (10, '✓'), (13, '○')]);
        // Only the case that failed runs again.
        r.start(2, vec![(file.into(), Some("test_prices[two]".into()))]);
        assert_eq!(marks(&r, file, &t)[..2], [(0, '●'), (3, '▶')]);
        r.record(file.into(), entry("test_prices[two]", 1, Outcome::Passed, 2));
        r.finish(2);
        assert_eq!(marks(&r, file, &t)[0], (0, '✓'));
        r.start(3, vec![(file.into(), Some("test_prices".into()))]);
        assert!(!r.entries(file).iter().any(|e| e.name.starts_with("test_prices")), "all its cases run again");
    }

    #[test]
    fn a_packages_own_error_goes_with_the_next_run() {
        let (test, source) = (Path::new("/p/store/cart_test.go"), Path::new("/p/store/cart.go"));
        let mut r = TestResults::default();
        r.start(1, vec![(test.into(), None)]);
        r.record(source.into(), Entry { extent: Extent::Package, ..entry("store: does not compile", 3, Outcome::Error, 1) });
        assert_eq!(r.failures().count(), 1);
        r.start(2, vec![(test.into(), None)]);
        assert!(r.entries(source).is_empty());
    }

    #[test]
    fn a_file_changed_after_the_run_is_stale() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a_spec.rb");
        std::fs::write(&file, SPEC).unwrap();
        let mut r = TestResults::default();
        r.start(1, vec![(file.clone(), None)]);
        r.record(file.clone(), entry("Post saves", 2, Outcome::Passed, 1));
        r.changed(&file);
        assert!(!r.stale(&file), "unchanged");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        r.changed(&file);
        assert!(r.stale(&file));
        assert!(r.controls(&file, &tests(SPEC), 0..9).iter().all(|c| c.stale));
        assert_eq!(r.tooltip(&file, &tests(SPEC), 1).as_deref(), Some("Run “Post saves” (passed, file changed since)"));
        assert_eq!(r.tooltip(&file, &tests(SPEC), 0).as_deref(), Some("Run tests in “Post” (running, file changed since)"));
        assert_eq!(r.tooltip(&file, &tests(SPEC), 2), None);
    }
}
