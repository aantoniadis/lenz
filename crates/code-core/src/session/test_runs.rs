//! Running tests: the run commands, the run in its own terminal tab, the results its reporter writes, Show
//! Difference and failure navigation. The command line comes from [`crate::test_run`]; results live in
//! [`crate::test_results`] on the state the adapters draw.

use super::*;
use crate::run_config::{self, Configuration, Kind, runs_tests, swept_framework, test_framework};
use crate::test_items::{TabTests, Test, framework};
use crate::test_report::{self as report, Event};
use crate::test_results::{Difference, Entry, Extent, Frame, Outcome};
use crate::test_run::{Selector, Target};
use run_debug::Site;
use std::collections::{HashMap, VecDeque};

/// The terminal tab test runs reuse; a run's second group and those after it have one each (`lenz-tests:2`).
const REUSE: &str = "lenz-tests";

/// The most bytes of file arguments a folder's run passes: one command line holds them on every system (macOS allows
/// 1 MiB with the environment). About 5,000 test files; a larger folder is run a subfolder at a time.
const DIRECTORY_ARGS: usize = 256 << 10;

/// Why a file of a language without a test framework in the table runs no tests.
pub(super) const NO_RUNNER: &str = "Lenz has no test runner for this kind of file yet";

#[derive(Default)]
pub(super) struct TestRuns {
    next: u64,
    run: Option<Run>,
    last: Option<Last>,
    /// The last tests that ran without a configuration: an entry of the run lists, as IntelliJ's temporary configuration.
    pub(super) listed: Option<Listed>,
    dir: Option<PrivateDir>,
    /// Lenz Diff opens for this failure (file, name, line) when the adapter next asks.
    pub(super) difference: Option<(PathBuf, String, u32)>,
    /// The failure Next / Previous Failure last showed (an index into the last run's failures).
    failure: Option<usize>,
    /// The Run Tests for Changes request whose files are awaited.
    changed_request: Option<u64>,
    /// The next run starts under the debugger (Debug Test at Caret).
    pub(super) debug_next: bool,
}

/// The last run, for Rerun.
#[derive(Clone)]
pub(super) enum Last {
    /// Tests run from the editor, by the command that runs them.
    Targets(Vec<TestGroup>),
    /// A Run Configuration of a test framework.
    Configuration(Box<Configuration>),
}

/// Tests that ran, as the run lists offer them again.
pub(super) struct Listed {
    pub(super) name: String,
    groups: Vec<TestGroup>,
}

impl Listed {
    fn kind(&self) -> Option<Kind> {
        Some(self.groups.first()?.targets.first()?.framework)
    }

    pub(super) fn icon(&self) -> Option<run_config::Icon> {
        self.kind().map(|k| k.icon)
    }

    /// Why they cannot be debugged.
    pub(super) fn undebugged(&self, found: &run_config::Found) -> Option<&'static str> {
        if self.groups.len() > 1 { return Some("They run in several programs: debug the tests of one") }
        run_config::undebugged_tests(self.kind()?, found)
    }
}

/// Tests one command runs: one framework in one project.
#[derive(Clone)]
pub(super) struct TestGroup {
    targets: Vec<Target>,
    /// The tests' names for their marks (`None`: from the targets' items).
    names: Option<Vec<Option<String>>>,
    /// What the run is called when its targets alone would not say it (`spec/models (12 files)`).
    what: Option<String>,
}

impl TestGroup {
    /// A test alone, or a file.
    pub(super) fn of(target: Target, name: Option<Option<String>>) -> Self {
        TestGroup { targets: vec![target], names: name.map(|name| vec![name]), what: None }
    }
}

/// A group ready to run. All are planned before the first starts, so what the user does meanwhile (opening another
/// folder) changes none.
struct Planned {
    /// Its place among those that run, from 1: each has a tab of its own.
    part: usize,
    plan: crate::test_run::Plan,
    kind: Kind,
    home: PathBuf,
    /// The folder whose choices count: see [`chosen_for`].
    of: PathBuf,
    /// What shows as running: its files, and the test in each.
    marks: Vec<(PathBuf, Option<String>)>,
}

/// The folder whose choices a run of `files` goes by, as the dialog shows them for a file: the innermost that holds them all. A
/// run of none, or of files elsewhere, goes by its own folder `home`.
fn chosen_for<'a>(mut files: impl Iterator<Item = &'a Path>, home: &Path) -> PathBuf {
    let first = files.next().and_then(Path::parent);
    let all = files.fold(first, |of, file| of?.ancestors().find(|d| file.starts_with(d)));
    all.filter(|d| d.starts_with(home)).unwrap_or(home).to_path_buf()
}

/// A run: its groups in turn, each a program in a tab of its own.
struct Run {
    id: u64,
    /// The group that runs, or ran last.
    now: Started,
    /// How many groups it has, those still to run, and how many ended without a result.
    groups: usize,
    rest: VecDeque<Planned>,
    silent: usize,
    /// The tabs of the groups before this one, each with which of its programs it was.
    earlier: Vec<(crate::terminal::Id, u64)>,
    /// What this group reported, and what those before it did.
    counted: crate::test_results::Summary,
    before: crate::test_results::Summary,
    finished: bool,
    auto_opened: bool,
    /// Stop was asked: no other group starts.
    stopped: bool,
    /// Rerun waits for its end.
    restart: bool,
}

/// A group's program: its tab and which of the tab's programs it is, once it has one (a debugger's adapter asks for it),
/// and what its results are read with.
struct Started {
    tab: Option<(crate::terminal::Id, u64)>,
    cwd: PathBuf,
    reader: Option<report::Reader>,
    label: String,
}

impl Run {
    fn new(id: u64, now: Started, groups: usize, rest: VecDeque<Planned>) -> Self {
        let silent = groups - 1 - rest.len();
        Run { id, now, groups, rest, silent, earlier: Vec::new(), counted: Default::default(), before: Default::default(), finished: false, auto_opened: false, stopped: false, restart: false }
    }

    /// What the whole run is called.
    fn label(&self) -> String {
        if self.groups > 1 { format!("Tests ({} groups)", self.groups) } else { self.now.label.clone() }
    }
}

impl TestRuns {
    /// A new id: for a run, a Show Difference folder or a Run Tests for Changes request.
    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Another folder opened: the last run's configuration is not of it (its tests, by their whole paths, still run), and
    /// its lists do not have the tests of this one.
    pub(super) fn forget_configuration(&mut self) {
        self.last.take_if(|l| matches!(l, Last::Configuration(_)));
        self.listed = None;
    }

    /// What the run lists call the last run.
    pub(super) fn name(&self) -> Option<&str> {
        match self.last.as_ref()? {
            Last::Configuration(c) => Some(&c.name),
            Last::Targets(_) => self.listed.as_ref().map(|l| &*l.name),
        }
    }

    /// The tests that the run lists call `name`.
    pub(super) fn listed(&self, name: &str) -> Option<&Listed> {
        self.listed.as_ref().filter(|l| l.name == name)
    }

    pub(super) fn configuration_mut(&mut self) -> Option<&mut Configuration> {
        match &mut self.last { Some(Last::Configuration(c)) => Some(c), _ => None }
    }

    /// Whether there is a run to repeat.
    pub(super) fn ran(&self) -> bool {
        self.last.is_some()
    }

    /// The last run's terminal tab, and which of its programs it was.
    pub(super) fn tab(&self) -> Option<(crate::terminal::Id, u64)> {
        self.run.as_ref()?.now.tab
    }

    pub(super) fn run_id(&self) -> Option<u64> {
        self.run.as_ref().map(|r| r.id)
    }

    /// The debugged tests run in `tab` from now on.
    pub(super) fn set_tab(&mut self, tab: (crate::terminal::Id, u64)) {
        if let Some(run) = self.run.as_mut().filter(|r| !r.finished) { run.now.tab = Some(tab) }
    }

    /// Whether `tab` (and which of its programs) is one of the last run's.
    pub(super) fn has_tab(&self, tab: (crate::terminal::Id, u64)) -> bool {
        self.tab() == Some(tab) || self.run.as_ref().is_some_and(|r| r.earlier.contains(&tab))
    }

    /// The last run's tabs so far, each with which of its programs it was.
    pub(super) fn tabs(&self) -> impl Iterator<Item = (crate::terminal::Id, u64)> {
        self.run.iter().flat_map(|r| r.earlier.iter().copied().chain(r.now.tab))
    }

    /// The user stopped what runs in terminal tab `tab`: when that is the run, no other group starts, and what it interrupts did
    /// not fail.
    pub(super) fn stopped(&mut self, tab: (crate::terminal::Id, u64)) {
        if let Some(run) = self.run.as_mut().filter(|r| !r.finished && r.now.tab == Some(tab)) { run.stopped = true }
    }

    /// As [`Self::stopped`], of the debugged run, whose tab may not be there yet.
    pub(super) fn stopped_debugged(&mut self) {
        if let Some(run) = self.run.as_mut().filter(|r| !r.finished) { run.stopped = true }
    }

    /// The run in progress starts again once it ended; returns what it is called.
    pub(super) fn restart(&mut self) -> Option<String> {
        let run = self.run.as_mut()?;
        run.restart = true;
        Some(run.label())
    }

    /// The Run Configuration that ran last, when that was one.
    pub(super) fn last_configuration(&self) -> Option<&Configuration> {
        match &self.last { Some(Last::Configuration(c)) => Some(c), _ => None }
    }

    /// Whether the file at `path` is one of this session's own, which go with it.
    pub(super) fn holds(&self, path: &Path) -> bool { self.dir.as_ref().is_some_and(|dir| path.starts_with(&dir.0)) }

    /// The private folder, made when first needed.
    pub(super) fn private_dir(&mut self) -> std::io::Result<PathBuf> {
        if let Some(dir) = &self.dir { return Ok(dir.0.clone()); }
        Ok(self.dir.insert(PrivateDir::new()?).0.clone())
    }
}

/// `entry` as it counts once Stop was asked: what a runner says it did not finish was stopped, and what it says of the package
/// it was in is no result.
pub(super) fn interrupted(mut entry: Entry) -> Option<Entry> {
    if entry.outcome == Outcome::Error && entry.extent == Extent::Package { return None }
    if entry.outcome == Outcome::Error && entry.message.as_ref().is_some_and(|m| m.starts_with(report::go::UNFINISHED)) { (entry.outcome, entry.message) = (Outcome::Stopped, None) }
    Some(entry)
}

/// A folder only this user can read, removed when Lenz exits: report files and Show Difference's values.
pub(super) struct PrivateDir(pub(super) PathBuf);

impl PrivateDir {
    pub(super) fn new() -> std::io::Result<Self> {
        let base = std::env::temp_dir();
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let mut last = None;
        for attempt in 0..8u32 {
            let dir = base.join(format!("lenz-tests-{}-{nanos:x}-{attempt}", std::process::id()));
            match lenz_content::write::private_dir_builder().create(&dir) {
                Ok(()) => return Ok(PrivateDir(dir)),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no private folder")))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the run controls of a test start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunScope {
    /// The innermost test around the caret.
    Caret,
    /// The test whose control is on this 0-based line.
    Line(usize),
    /// The whole active file (or, for a source file, its test).
    File,
    /// The explorer's highlighted file, as [`RunScope::File`] would run it; a highlighted folder, every test in
    /// it and in the folders inside it.
    Explorer,
    /// Every test in the active file's folder and in the folders inside it.
    Directory,
}

impl State {
    pub fn test_results(&self) -> &crate::test_results::TestResults {
        &self.test_results
    }

    /// The run controls a tab shows on lines `rows`: one per line with a test, with the test's last result.
    pub fn test_controls(&self, tab: TabId, rows: std::ops::Range<usize>) -> Vec<crate::test_results::Control> {
        if let Some(runs) = self.host_runs(tab) {
            return runs.iter().filter(|r| rows.contains(&r.line)).map(|r| crate::test_results::Control { line: r.line, group: false, mark: r.mark, stale: false }).collect();
        }
        let Some(tests) = self.language_tests(tab) else { return Vec::new() };
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return Vec::new() };
        self.test_results.controls(&t.source, tests, rows)
    }

    /// The run control on 0-based `line` of a tab, if a test starts there.
    pub fn test_control(&self, tab: TabId, line: usize) -> Option<crate::test_results::Control> {
        self.test_controls(tab, line..line + 1).into_iter().next()
    }

    /// What the run control on `line` of a tab says when pointed at (or the caret is on its line).
    pub fn test_control_tooltip(&self, tab: TabId, line: usize) -> Option<String> {
        if let Some(runs) = self.host_runs(tab) { return runs.iter().find(|r| r.line == line).map(|r| r.tip.clone()); }
        let tests = self.language_tests(tab)?;
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        let mut tip = self.test_results.tooltip(&t.source, tests, line)?;
        if self.debug_test_disabled(tab).is_none() { tip.push_str(" · right-click to debug") }
        Some(tip)
    }

    /// Why the tests of `tab` cannot be debugged, whatever is installed.
    pub fn debug_test_disabled(&self, tab: TabId) -> Option<&'static str> {
        if !super::run_debug::SUPPORTED { return Some(super::run_debug::UNSUPPORTED) }
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        run_config::undebugged_tests(framework_of(t.runnable_tests()?, &self.project_relative(&t.source))?, &self.found)
    }

    /// `file`'s path in the opened folder, or its whole path outside it.
    pub(super) fn project_relative(&self, file: &Path) -> String {
        self.project.as_ref().and_then(|p| p.relative(file)).map_or_else(|| file.to_string_lossy().into_owned(), |r| r.to_string())
    }

    /// Tab `id`'s tests, unless the host app hides running them.
    fn language_tests(&self, tab: TabId) -> Option<&TabTests> {
        if self.hidden(CommandId::RunTestAtCaret) { return None; }
        self.tabs.iter().find(|t| t.id == tab).and_then(Tab::runnable_tests)
    }

    /// Whether a tab shows run controls on any line: a view reserves their gutter column only then, so other files'
    /// text never moves. Cheap enough to ask on every layout.
    pub fn has_test_controls(&self, tab: TabId) -> bool {
        self.host_runs(tab).is_some() || self.language_tests(tab).is_some()
    }

    /// Whether to open Lenz Diff by itself for a run's first value mismatch.
    pub fn open_diff_on_mismatch(&self) -> bool {
        self.settings.open_test_difference
    }
}

impl Tab {
    /// The tab's tests, when it has any.
    pub(super) fn runnable_tests(&self) -> Option<&TabTests> {
        self.tests.as_ref().filter(|t| !t.is_empty())
    }
}

impl Session {

    /// What the run control on the active tab's caret line runs and its last result (`None`: no control there).
    pub fn caret_test_tooltip(&self) -> Option<String> {
        let tab = self.state.active()?;
        self.state.test_control_tooltip(tab.id, self.caret_line(tab)?)
    }

    /// The menu of a run mark, for the test at the caret, which the click put on the mark's line. None for a host app's marks.
    pub fn test_mark_menu(&self) -> Vec<MenuEntry> {
        let marked = self.state.active().is_some_and(|t| self.state.host_runs(t.id).is_none() && self.state.language_tests(t.id).is_some());
        if self.state.active().is_some_and(|t| self.state.dbt_runs(t)) { return vec![MenuEntry::Command(CommandId::DbtActions)]; }
        if marked { [CommandId::RunTestAtCaret, CommandId::DebugTestAtCaret].map(MenuEntry::Command).to_vec() } else { Vec::new() }
    }

    /// The 0-based line of `tab`'s caret.
    pub(super) fn caret_line(&self, tab: &Tab) -> Option<usize> {
        let doc = self.state.source(tab.id)?;
        let at = tab.selection().map_or_else(|| doc.reader_line_range(tab.top_line.min(doc.line_count().saturating_sub(1))).start, |s| s.head);
        Some(doc.line_of(at))
    }

    /// Why no test run can start now, whatever it runs.
    fn run_blocked(&self) -> Option<&'static str> {
        self.terminal_disabled(CommandId::NewTerminal).or_else(|| self.state.test_results.running().then_some("A test run is in progress"))
    }

    /// Why a file's tests cannot run now; `dirty`: it has unsaved changes in an open tab.
    pub(super) fn run_file_blocked(&self, dirty: bool) -> Option<&'static str> {
        self.terminal_disabled(CommandId::NewTerminal)
            .or_else(|| dirty.then_some("Save the file first"))
            .or_else(|| self.state.test_results.running().then_some("A test run is in progress"))
    }

    /// Why the active file's tests cannot run now.
    fn test_file_disabled(&self) -> Option<&'static str> {
        let Some(tab) = self.state.active() else { return self.terminal_disabled(CommandId::NewTerminal).or(Some("No file is open")) };
        self.run_file_blocked(tab.untitled() || self.state.view(tab.id).is_some_and(|v| v.dirty()))
    }

    /// Whether `path` is a file of the open project.
    fn project_file(&self, path: &Path) -> bool {
        self.state.project.as_ref().is_some_and(|p| p.relative(path).is_some_and(|rel| p.has_file(&rel)))
    }

    /// Run Tests' refusal, said as a notice.
    pub(super) fn run_refused(&mut self, why: &str) -> Effect {
        self.command(Command::Notice(format!("Run Tests: {why}")))
    }

    /// `file`'s path in the open project, else the whole path: what decides its runner.
    pub(super) fn project_relative(&self, file: &Path) -> String {
        self.state.project_relative(file)
    }

    /// Whether a tab's menus offer running tests: a file Lenz runs tests of, with some, or one in the open project (a source file
    /// runs its test, where a language keeps those in files of their own). A scratch file outside the project gets none.
    pub(super) fn offers_test_runs(&self, tab: &Tab) -> bool {
        let elsewhere = || run_config::new_tests(&self.project_relative(&tab.source)).is_some();
        runs_tests(&tab.source)
            && (tab.runnable_tests().is_some() || self.project_file(&tab.source) && elsewhere())
    }

    /// A tab's run entries in its menus: its file, then (for a file of the open project) its folder's tests.
    pub(super) fn run_file_entries(&self) -> Vec<MenuEntry> {
        let folder = self.state.active().is_some_and(|t| !t.untitled() && self.project_file(&t.source));
        let mut entries = vec![MenuEntry::Command(CommandId::RunTestsInFile)];
        if folder { entries.push(MenuEntry::Command(CommandId::RunTestsInDirectory)); }
        entries.push(MenuEntry::Separator);
        entries
    }

    pub(super) fn test_disabled(&self, id: CommandId) -> Option<&'static str> {
        let has_tests = || self.state.active().and_then(Tab::runnable_tests).is_some();
        match id {
            // Its choices, which each say why they cannot run.
            CommandId::RunTestAtCaret | CommandId::RunTestsInFile if self.state.active().is_some_and(|t| self.state.dbt_runs(t)) => self.dbt_disabled(CommandId::DbtActions),
            CommandId::RunTestAtCaret => self.test_file_disabled().or_else(|| {
                let tab = self.state.active()?;
                let Some(tests) = tab.runnable_tests() else { return Some(if runs_tests(&tab.source) { "No tests in this file" } else { NO_RUNNER }) };
                let line = self.caret_line(tab)?;
                tests.at(line).is_none().then_some("No test at the caret")
            }),
            CommandId::RunTestsInFile => self.test_file_disabled().or_else(|| {
                if has_tests() { return None; }
                let tab = self.state.active()?;
                if !runs_tests(&tab.source) { return Some(NO_RUNNER); }
                // A source file runs its test, found when the command runs.
                let Some(rel) = self.state.project.as_ref().and_then(|p| p.relative(&tab.source)) else { return Some("Open the file's project folder first") };
                run_config::test_path(&rel).then_some("No tests in this file")
            }),
            CommandId::RunTestsInDirectory => self.run_blocked().or_else(|| {
                let Some(tab) = self.state.active() else { return Some("No file is open") };
                (tab.untitled() || !self.project_file(&tab.source)).then_some("Open the file's project folder first")
            }),
            CommandId::RunExplorerTests => {
                // A folder runs every test in it; which those are is found when it runs.
                if self.explorer_folder().is_some() { return self.run_blocked(); }
                let Some(path) = self.explorer_path().filter(|p| self.project_file(p)) else { return Some("Highlight a file or a folder in the explorer") };
                if !runs_tests(&path) { return Some(NO_RUNNER); }
                self.run_file_blocked(self.state.tabs.iter().any(|t| t.source == path && self.state.view(t.id).is_some_and(|v| v.dirty())))
            }
            CommandId::RerunTests => self.test_runs.last.is_none().then_some("No test run yet").or_else(|| self.run_blocked()),
            CommandId::RerunFailedTests => self.run_blocked()
                .or_else(|| self.state.test_results.failures().next().is_none().then_some("No failed tests in the last run")),
            CommandId::StopTestRun => (!self.state.test_results.running()).then_some("No test run is in progress"),
            CommandId::ShowTestDifference => self.difference_target().is_none().then_some("No failed comparison to show"),
            CommandId::ShowTestResults => self.tests_gone(),
            CommandId::NextTestFailure | CommandId::PreviousTestFailure => self.state.test_results.failures().next().is_none().then_some("No test failures"),
            CommandId::RunLocalChangesTests | CommandId::RunBranchChangesTests => {
                self.run_blocked().or_else(|| self.state.project.is_none().then_some("No folder is open"))
            }
            _ => None,
        }
    }

    /// The folder the explorer highlights (the open folder itself when nothing is), when it is one of the project's.
    fn explorer_folder(&self) -> Option<PathBuf> {
        let project = self.state.project.as_ref()?;
        let path = self.explorer_path()?;
        let rel = project.relative(&path)?;
        (rel.is_empty() || project.has_dir(&rel)).then_some(path)
    }

    pub(super) fn run_tests(&mut self, scope: RunScope) -> Effect {
        // A click on a host's run control (both adapters send the line clicked) is the host's to act on.
        if let RunScope::Line(line) = scope
            && let Some(tab) = self.state.active().filter(|t| self.state.host_runs(t.id).is_some_and(|runs| runs.iter().any(|r| r.line == line)))
        {
            let n = self.state.host_run_click.as_ref().map_or(0, |c| c.0) + 1;
            self.state.host_run_click = Some((n, tab.source.clone(), line));
            return Effect { repaint: true, ..Effect::default() };
        }
        let id = match scope {
            RunScope::Caret | RunScope::Line(_) => CommandId::RunTestAtCaret,
            RunScope::File => CommandId::RunTestsInFile,
            RunScope::Explorer => CommandId::RunExplorerTests,
            RunScope::Directory => CommandId::RunTestsInDirectory,
        };
        let refusal = match scope {
            RunScope::Line(_) => self.state.hidden(id).then_some(HOST_HIDDEN).or_else(|| self.test_file_disabled()),
            _ => self.disabled(id),
        };
        if let Some(why) = refusal { return self.run_refused(why); }
        let folder = match scope {
            RunScope::Explorer => self.explorer_folder(),
            RunScope::Directory => self.state.active().and_then(|tab| tab.source.parent().map(Path::to_path_buf)),
            _ => None,
        };
        if let Some(folder) = folder { return self.run_directory(&folder); }
        let target = match scope {
            RunScope::Directory => return Effect::default(),
            RunScope::Explorer => match self.explorer_path() {
                Some(file) => self.file_target(file),
                None => return Effect::default(),
            },
            RunScope::File => match self.state.active() {
                Some(tab) => self.file_target(tab.source.clone()),
                None => return Effect::default(),
            },
            RunScope::Caret | RunScope::Line(_) => {
                let Some(tab) = self.state.active() else { return Effect::default() };
                let found = match (scope, tab.runnable_tests()) {
                    (RunScope::Line(line), Some(tests)) => tests.starting(line).map(|t| (tests, t)).ok_or("No test on that line"),
                    (_, Some(tests)) => self.caret_line(tab).and_then(|line| tests.at(line)).map(|t| (tests, t)).ok_or("No test at the caret"),
                    (_, None) => Err("No tests in this file"),
                };
                found.and_then(|(tests, test)| self.target_at(&tab.source, tests, &test)).map_err(str::to_owned)
            }
        };
        match target {
            Ok(target) => self.start_test_groups(vec![TestGroup { targets: vec![target], names: None, what: None }]),
            Err(why) => self.run_refused(&why),
        }
    }

    /// What runs `test`, one of `file`'s `tests`.
    pub(super) fn target_at(&self, file: &Path, tests: &TabTests, test: &Test<'_>) -> Result<Target, &'static str> {
        let target = target_of(file, &self.project_relative(file), tests, test).ok_or(NO_RUNNER)?;
        let framework = self.runner(target.framework, &target.file, target.line.map(|_| &*test.item.name))?;
        Ok(Target { framework, ..target })
    }

    /// Run every test in project folder `dir` and the folders inside it: the test files the project's inventory lists
    /// there (so nothing its ignore rules leave out), by their names. One command runs one framework in one project; when
    /// the folder holds more (RSpec and Minitest, or several projects), they run in turn, the most numerous first.
    fn run_directory(&mut self, dir: &Path) -> Effect {
        let Some(project) = self.state.project.as_ref() else { return self.run_refused("Open the folder's project first") };
        let Some(rel) = project.relative(dir) else { return self.run_refused("Open the folder's project first") };
        let shown = if rel.is_empty() { ".".to_owned() } else { rel.to_string() };
        let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
        let root = project.root().to_path_buf();
        let paths = project.paths();
        let mut tests: Vec<(String, Kind)> = paths.iter().filter(|p| p.starts_with(&prefix)).filter_map(|p| swept_framework(p).map(|f| (p.to_string(), f))).collect();
        tests.sort_unstable_by(|a, b| files_first(&a.0).cmp(files_first(&b.0)));
        let (tests, unknown) = run_config::runners(&root, tests, self.state.semantics.settings(), None);
        if tests.is_empty() { return self.run_refused(&unknown.map_or_else(|| format!("No tests in {shown}"), str::to_owned)); }
        if let Some(why) = unknown { self.run_refused(why); }
        let groups = by_home(&root, tests).into_iter().map(|((home, framework), files)| {
            // A project inside the folder goes by its own.
            let place = if home != dir && home.starts_with(dir) { within_project(&root, &home) } else { shown.clone() };
            let targets = files.iter().map(|rel| Target::whole(root.join(rel), framework)).collect();
            TestGroup { targets, names: None, what: Some(format!("{place} ({})", counted_files(files.len()))) }
        }).collect();
        self.start_test_groups(groups)
    }

    /// The whole of `file`: an open test file's parse names its runner, else its name and place do; a
    /// source file runs its test, as Go to Test finds it.
    fn file_target(&self, file: PathBuf) -> Result<Target, String> {
        let rel = self.project_relative(&file);
        let open = self.state.tabs.iter().find(|t| t.source == file).and_then(Tab::runnable_tests);
        if let Some(framework) = open.map_or_else(|| test_framework(&rel), |tests| framework_of(tests, &rel)) {
            let framework = self.runner(framework, &file, None)?;
            return Ok(Target::whole(file, framework));
        }
        if run_config::test_path(&rel) { return Err("No tests in this file".into()); }
        let project = self.state.project.as_ref().ok_or("Open the file's project folder first")?;
        let paths = project.paths();
        let found = crate::relevant::counterparts(&rel, paths.iter().map(|p| &**p))?;
        let test = found.candidates.first().ok_or("No test found")?;
        let file = project.root().join(test);
        let framework = self.runner(test_framework(test).ok_or(NO_RUNNER)?, &file, None)?;
        Ok(Target::whole(file, framework))
    }

    /// The framework that runs `file`'s tests, or the one called `test` in it, `kind` being one of its language.
    fn runner(&self, kind: Kind, file: &Path, test: Option<&str>) -> Result<Kind, &'static str> {
        run_config::runner(kind, file, self.state.project.as_ref().map(|p| p.root()), test, self.state.semantics.settings())
    }

    /// Runs `groups` in turn, as one run with one list of results: the next starts when the one before it is over.
    pub(super) fn start_test_groups(&mut self, groups: Vec<TestGroup>) -> Effect {
        if let Some(why) = self.run_blocked() { return self.run_refused(why); }
        if groups.is_empty() { return self.run_refused("No tests to run") }
        // Before the first starts, all are looked at. Tests run from the saved files: an unsaved one would run as it was.
        let dirty = self.state.tabs.iter().find(|t| self.state.view(t.id).is_some_and(|v| v.dirty()) && groups.iter().flat_map(|g| &g.targets).any(|x| x.file == t.source));
        if let Some(tab) = dirty { return self.run_refused(&format!("Save {} first", tab.title())); }
        let mut rest = VecDeque::new();
        for group in &groups {
            match self.planned(group, rest.len() + 1) {
                Ok(planned) if planned.plan.args.iter().map(|a| a.len() + 1).sum::<usize>() > DIRECTORY_ARGS => {
                    return self.run_refused(&format!("{} test files are more than one command line takes; run a folder of them", group.targets.len()));
                }
                Ok(planned) => rest.push_back(planned),
                Err(why) => { self.run_refused(&why); }
            }
        }
        let (id, count, last) = (self.test_runs.next_id(), groups.len(), Last::Targets(groups));
        let debug = self.test_runs.debug_next.then_some(&last);
        let Some((started, mut marks, effect)) = self.start_next_group(&mut rest, id, debug, true) else { return Effect { repaint: true, ..Effect::default() } };
        marks.extend(rest.iter().flat_map(|g| g.marks.iter().cloned()));
        self.run_started(Run::new(id, started, count, rest), marks, last);
        effect
    }

    /// Starts the first group of `rest`, run `id`'s, that can start, and takes it out with those before it, which say why
    /// they cannot. Returns what of it shows as running too.
    #[allow(clippy::type_complexity)]
    fn start_next_group(&mut self, rest: &mut VecDeque<Planned>, id: u64, debug: Option<&Last>, front: bool) -> Option<(Started, Vec<(PathBuf, Option<String>)>, Effect)> {
        while let Some(group) = rest.pop_front() {
            let at = group.marks.first().map_or_else(|| group.home.clone(), |(file, _)| file.clone());
            match self.start_test_plan(group.plan, group.kind, (&group.home, &group.of), (id, group.part), debug.map(|last| (last, &*at)), front) {
                Ok((started, effect)) => return Some((started, group.marks, effect)),
                Err(why) => { self.run_refused(&why); }
            }
        }
        None
    }

    /// The command that runs `group`, the `part`th.
    fn planned(&self, group: &TestGroup, part: usize) -> Result<Planned, String> {
        let first = group.targets.first().ok_or("No tests to run")?;
        let stop = self.state.project.as_ref().map(|p| p.root().to_path_buf());
        let kind = first.framework;
        let tests = kind.tests.ok_or(NO_RUNNER)?;
        let home = (tests.home)(&first.file, stop.as_deref());
        // What its language server runs in (Ruby's `providers.ruby-lsp`): a Dock launch has no other.
        let of = chosen_for(group.targets.iter().map(|t| &*t.file), &home);
        let env = run_config::env_for(kind, &self.state.found, self.state.semantics.settings(), stop.as_deref().unwrap_or(&home), (&home, &of), &[])?;
        let mut plan = (tests.plan)(&group.targets, &home, &env)?;
        if env.said.is_some() { plan.from = env.said }
        if let Some(what) = &group.what { plan.label = format!("{}: {what}", kind.label); }
        let names = group.names.clone().unwrap_or_else(|| group.targets.iter().map(|t| self.target_name(t)).collect());
        let marks = group.targets.iter().map(|t| t.file.clone()).zip(names).collect();
        Ok(Planned { part, plan, kind, home, of, marks })
    }

    /// Runs (or debugs) configuration `c` of a test framework as the buttons run tests: with its results, their marks and
    /// Show Difference.
    pub(super) fn run_test_configuration(&mut self, c: Configuration, debug: bool) -> Effect {
        if let Some(why) = self.run_blocked() { return self.run_refused(why); }
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return self.run_refused("Open a project folder first") };
        let marks = self.covered(&c, &root);
        let folder = c.folder(&root);
        if run_config::dbt::is(c.kind) && let Err(why) = self.dbt_unsaved(&folder).and_then(|()| self.dbt_ready(&folder)) { return self.run_refused(&why) }
        let of = chosen_for(marks.iter().map(|(file, _)| &**file), &folder);
        let env = run_config::env_for(c.kind, &self.state.found, self.state.semantics.settings(), &root, (&folder, &of), &c.env);
        let plan = match env.and_then(|env| run_config::plan(&c, &root, &env, &self.index_cache_dir)) {
            Ok(plan) => plan,
            Err(why) => return self.launch_refused(&why),
        };
        // Tests run from the saved files: an unsaved one would run as it was.
        let dirty = self.state.tabs.iter().find(|t| self.state.view(t.id).is_some_and(|v| v.dirty()) && marks.iter().any(|(f, _)| *f == t.source));
        if let Some(tab) = dirty { return self.run_refused(&format!("Save {} first", tab.title())); }
        let (id, kind) = (self.test_runs.next_id(), c.kind);
        let last = Last::Configuration(Box::new(c));
        let at = marks.first().map_or_else(|| plan.cwd.clone(), |(file, _)| file.clone());
        match self.start_test_plan(plan, kind, (&root, &of), (id, 1), debug.then_some((&last, &*at)), true) {
            Ok((started, effect)) => {
                self.run_started(Run::new(id, started, 1, Default::default()), marks, last);
                effect
            }
            Err(why) => self.run_refused(&why),
        }
    }

    /// `run` started: `marks` (files, and the test in each) show as running, and `last` is what Rerun runs again.
    fn run_started(&mut self, run: Run, marks: Vec<(PathBuf, Option<String>)>, last: Last) {
        self.state.test_results.start(run.id, marks);
        if let Last::Targets(groups) = &last {
            // The run widget follows it, as it does a configuration that was run; it has one name, run or debugged.
            let label = run.label();
            let name = label.strip_prefix("Debug ").unwrap_or(&label).to_owned();
            self.state.run_selected = Some(name.clone());
            // A configuration of that name is what the name means.
            self.test_runs.listed = (!self.state.runs.has(&name)).then(|| Listed { name, groups: groups.clone() });
        }
        self.test_runs.last = Some(last);
        self.test_runs.failure = None;
        self.begin_test_view(run.id);
        self.test_runs.run = Some(run);
    }

    /// The project's test files that `c` runs, each with the test it names: the file its path names (`spec/a_spec.rb:12`),
    /// those in the folder it names, or without a path all those in its own folder.
    fn covered(&self, c: &Configuration, root: &Path) -> Vec<(PathBuf, Option<String>)> {
        let Some(project) = self.state.project.as_ref() else { return Vec::new() };
        let Some((path, inside, test)) = c.kind.tests.and_then(|t| (t.covers)(c)) else { return Vec::new() };
        let Some(rel) = project.relative(&run_config::normal(&root.join(c.cwd.as_deref().unwrap_or_default()).join(path))) else { return Vec::new() };
        let folder = if rel.is_empty() { String::new() } else { format!("{rel}/") };
        let held = |p: &str| p.strip_prefix(&folder).is_some_and(|name| inside || !name.contains('/'));
        let paths = project.paths();
        // Those of its language, then those of them that it runs.
        let mut files: Vec<(String, Kind)> = paths.iter().filter(|p| held(p)).filter_map(|p| Some((p.to_string(), swept_framework(p).filter(|k| run_config::same_group(k, c.kind))?))).collect();
        files.sort_unstable_by(|a, b| files_first(&a.0).cmp(files_first(&b.0)));
        let named = paths.iter().filter(|p| ***p == *rel).map(|p| p.to_string());
        named.chain(run_config::runners(root, files, self.state.semantics.settings(), Some(c.kind)).0.into_iter().filter(|(_, kind)| *kind == c.kind).map(|(rel, _)| rel))
            .map(|p| (root.join(p), test.clone())).collect()
    }

    /// Starts `plan`, group `part` of run `id` with `kind`'s tests, in that group's terminal tab: with its results read,
    /// under the debugger when `debug` says what Rerun debugs again and a file of its tests (`root`: how far up its bundle
    /// is looked for; `of`: whose choices count).
    /// `front`: its tab is shown.
    fn start_test_plan(&mut self, mut plan: crate::test_run::Plan, kind: Kind, (root, of): (&Path, &Path), (id, part): (u64, usize), debug: Option<(&Last, &Path)>, front: bool) -> Result<(Started, Effect), String> {
        let tests = kind.tests.ok_or(NO_RUNNER)?;
        let begun = self.begin(&mut plan, kind, of, debug.is_some())?;
        let own = plan.env.clone();
        let (report, note) = match self.test_report_file(id, part).and_then(|report| (tests.report)(&mut plan, &report).map(|()| report)) {
            Ok(report) => (Some(report), None),
            Err(why) => (None, Some(format!("Results and Show Difference are unavailable: {why}"))),
        };
        let key = if part == 1 { REUSE.to_owned() } else { format!("{REUSE}:{part}") };
        // Debugged, it is the same command under the debugger, and the reporter is told so.
        let debugging = if let Some((last, at)) = debug {
            plan.env.push(("LENZ_TEST_DEBUG".into(), "1".into()));
            let more = std::mem::take(&mut plan.debugged);
            plan.args.extend(more);
            let (with, id, reach) = self.reach_tests(kind, &mut plan, Site { root, own, key: &key, at })?;
            Some((with, id, reach, last))
        } else { None };
        let (tab, mut effect) = match &debugging {
            Some((_, _, reach, _)) if !reach.tab_first() => (None, Effect::default()),
            Some((_, id, ..)) => { let (tab, effect) = self.run_plan(&plan, &key, front).inspect_err(|_| self.forget_socket(*id))?; (Some(tab), effect) }
            None => { let (tab, effect) = self.run_plan(&plan, &key, front)?; (Some(tab), effect) }
        };
        if let Some((with, id, reach, last)) = debugging { self.debug_test_started(with, id, tab, plan.label.clone(), reach, last); }
        self.state.messages.push(match &plan.from {
            Some(from) => format!("Running {} ({from})", plan.label),
            None => format!("Running {}", plan.label),
        });
        for note in begun.into_iter().chain(note) { self.state.messages.push(note); }
        effect.repaint = true;
        Ok((Started { tab, cwd: plan.cwd, reader: report.map(|r| report::Reader::new(r.file)), label: plan.label }, effect))
    }

    /// Has `plan`, `kind`'s, begin as the user chose for the folder `dir`. Returns what of it was left out.
    fn begin(&self, plan: &mut crate::test_run::Plan, kind: Kind, dir: &Path, debug: bool) -> Result<Option<String>, String> {
        let Some((starts, of, text)) = run_config::beginning(kind, dir, self.state.semantics.settings()).filter(|_| plan.start.is_some()) else { return Ok(None) };
        let with = plan.under.map_or_else(|| run_config::for_kind(kind, &self.state.found), Ok);
        if debug && !with.is_ok_and(|d| d.any_command) { return Ok(Some(format!("Debugging starts {} itself, without “{text}”", kind.label))) }
        // The options of an interpreter that is no longer there.
        let own = if plan.start.is_some_and(|start| plan.own < start) { plan.own } else { 0 };
        let lost: Vec<String> = plan.args.iter().take(own).map(|a| a.to_string_lossy().into_owned()).collect();
        run_config::begin_with(plan, starts, of, text)?;
        let language = run_config::group_of(kind).map(|g| g.name).unwrap_or_default();
        Ok((!lost.is_empty()).then(|| format!("“{text}” takes the place of {language} and its arguments: {} is left out", lost.join(" "))))
    }

    /// The name of the test a target runs, from an open tab's tests (`None`: the whole file).
    fn target_name(&self, target: &Target) -> Option<String> {
        let line = target.line?;
        let tab = self.state.tabs.iter().find(|t| t.source == target.file)?;
        Some(tab.tests.as_ref()?.starting((line as usize).saturating_sub(1))?.item.name.clone())
    }

    /// The report file of run `id`'s group `part` in the private folder, and the cache for its framework's reporter.
    fn test_report_file(&mut self, id: u64, part: usize) -> Result<crate::test_run::Report, String> {
        let dir = self.test_runs.private_dir().map_err(|e| e.to_string())?;
        let file = dir.join(format!("run-{id}-{part}.jsonl"));
        let _ = std::fs::remove_file(&file);
        Ok(crate::test_run::Report { cache: self.index_cache_dir.clone(), file })
    }

    pub(super) fn rerun_tests(&mut self, failed: bool) -> Effect {
        let id = if failed { CommandId::RerunFailedTests } else { CommandId::RerunTests };
        if let Some(why) = self.disabled(id) { return self.command(Command::Notice(format!("{}: {why}", id.label()))); }
        if !failed {
            return self.test_runs.last.clone().map_or_else(Effect::default, |last| self.run_again(last));
        }
        let failures: Vec<_> = self.state.test_results.failures().map(|(f, e)| (f.to_path_buf(), e.clone())).collect();
        // What dbt skipped, it skipped because of a failure.
        let skipped = self.state.test_results.left_out().map(|(f, e)| (f.to_path_buf(), e.clone()));
        let unfinished: Vec<_> = failures.iter().cloned().chain(skipped).collect();
        if let Some(effect) = self.dbt_rerun(&unfinished, true) { return effect; }
        self.start_test_groups(self.groups_for(failures))
    }

    /// Which group of the last run a file ran in, and with what; one that was not asked for (a shared helper) goes with the
    /// first's of its language.
    fn ran_in(&self) -> impl Fn(&Path) -> Option<(usize, Kind)> {
        type Of = (usize, Kind);
        let (ran, kinds): (HashMap<&Path, Of>, Vec<Of>) = match &self.test_runs.last {
            Some(Last::Targets(groups)) => (groups.iter().enumerate().flat_map(|(i, g)| g.targets.iter().map(move |t| (t.file.as_path(), (i, t.framework)))).collect(),
                groups.iter().enumerate().filter_map(|(i, g)| Some((i, g.targets.first()?.framework))).collect()),
            Some(Last::Configuration(c)) => (HashMap::new(), vec![(0, c.kind)]),
            None => (HashMap::new(), Vec::new()),
        };
        move |file| {
            let near = || kinds.iter().find(|(_, k)| run_config::same_language(k, file)).or(kinds.first()).copied();
            ran.get(file).copied().or_else(near).or_else(|| test_framework(&self.project_relative(file)).map(|k| (0, k)))
        }
    }

    /// The framework that `file`'s tests ran with in the last run.
    pub(super) fn ran_with(&self, file: &Path) -> Option<Kind> {
        self.ran_in()(file).map(|(_, kind)| kind)
    }

    /// What runs the tests that `picked` are results of, in the groups their files ran in.
    pub(super) fn groups_for(&self, picked: Vec<(PathBuf, Entry)>) -> Vec<TestGroup> {
        let ran = self.ran_in();
        let mut groups: Vec<((usize, Kind), TestGroup)> = Vec::new();
        for (file, entry) in picked {
            let file = entry.package.clone().unwrap_or(file);
            let Some(of) = ran(&file) else { continue };
            let framework = of.1;
            let package = (entry.extent == Extent::Package).then_some(Selector::Package);
            let name = entry.of.unwrap_or(entry.name);
            let selector = package.or_else(|| framework.tests.and_then(|kind| (kind.named)(&name).or_else(|| {
                let tests = self.state.tabs.iter().find(|t| t.source == file)?.tests.as_ref()?;
                tests.iter().find(|t| t.item.name == name).and_then(|t| (kind.select)(tests, &t))
            })));
            let target = Target { file, line: Some(entry.line), framework, selector, lines: Vec::new() };
            match groups.iter_mut().find(|(g, _)| *g == of) {
                Some((_, group)) => { group.targets.push(target); group.names.get_or_insert_default().push(Some(name)) }
                None => groups.push((of, TestGroup { targets: vec![target], names: Some(vec![Some(name)]), what: None })),
            }
        }
        groups.sort_by_key(|((i, _), _)| *i);
        groups.into_iter().map(|(_, group)| group).collect()
    }

    /// Runs, or debugs, the tests that the run lists call `name`.
    pub(super) fn launch_listed(&mut self, name: &str, debug: bool) -> Option<Effect> {
        let tests = self.test_runs.listed(name)?;
        let (why, last) = (tests.undebugged(&self.state.found).filter(|_| debug), Last::Targets(tests.groups.clone()));
        Some(match why { Some(why) => self.launch_refused(why), None => self.repeat(last, debug) })
    }

    /// Runs `last` again, or debugs it.
    pub(super) fn repeat(&mut self, last: Last, debug: bool) -> Effect {
        self.test_runs.debug_next = debug;
        let effect = self.run_again(last);
        self.test_runs.debug_next = false;
        effect
    }

    pub(super) fn run_again(&mut self, last: Last) -> Effect {
        match last {
            Last::Targets(groups) => self.start_test_groups(groups),
            Last::Configuration(c) => match self.as_now(*c) {
                Ok(c) => self.run_test_configuration(c, false),
                Err(why) => self.launch_refused(&why),
            },
        }
    }

    pub(super) fn stop_tests(&mut self) -> Effect {
        let Some(run) = self.test_runs.run.as_ref().filter(|_| self.state.test_results.running()) else {
            return self.command(Command::Notice("Stop Test Run: No test run is in progress".into()));
        };
        let Some((terminal, _)) = run.now.tab else {
            let program = self.launches.programs.iter().find(|p| p.tests && !p.over).map(|p| p.id);
            return program.map_or_else(Effect::default, |id| self.stop_program(id));
        };
        // Said first: closing the program may be all that its results wait for.
        if let Some(run) = self.test_runs.run.as_mut() { (run.restart, run.stopped) = (false, true) }
        self.stop_terminal(terminal);
        Effect { repaint: true, ..Effect::default() }
    }

    /// The terminal tab of the run still in progress, and that tab's generation (`None`: the tab is gone).
    pub(super) fn test_run_tab(&self) -> Option<(crate::terminal::Id, Option<u64>)> {
        let (terminal, _) = self.test_runs.run.as_ref().filter(|r| !r.finished)?.now.tab?;
        Some((terminal, self.state.terminal.tabs.iter().find(|t| t.id == terminal).map(|t| t.generation())))
    }

    /// The test terminal woke: read what the reporter wrote; once its program has exited the next group starts, or the
    /// run is over.
    pub(super) fn test_run_wake(&mut self, terminal: crate::terminal::Id) -> Effect {
        // Another program in the tab (or the run was replaced): this run ended.
        let over = self.test_runs.tab().filter(|(id, _)| *id == terminal).and_then(|(id, generation)| self.terminal_over(id, generation));
        let Some((run, generation)) = self.test_runs.run.as_mut().filter(|r| !r.finished).and_then(|r| { let (id, generation) = r.now.tab?; (id == terminal).then_some((r, generation)) }) else { return Effect::default() };
        let tab = self.state.terminal.tabs.iter().find(|t| t.id == terminal);
        let (closed, failed_start) = (tab.is_none(), tab.is_some_and(|t| t.generation() == generation && !t.running() && t.error().is_some()));
        // Closing its tab stops it too.
        run.stopped |= closed;
        let cwd = run.now.cwd.clone();
        let events = match run.now.reader.as_mut().map(report::Reader::poll) {
            Some(Ok(events)) => events,
            Some(Err(_)) | None => Vec::new(),
        };
        let mut repaint = false;
        for event in events {
            match event {
                Event::Start { .. } => {}
                Event::Finish { .. } => {}
                Event::End { file, name } => { let file = self.reported(&cwd, &file); self.state.test_results.end(&file, &name) }
                Event::Begin { file, line, name } => { let file = self.reported(&cwd, &file); self.state.test_results.begin(file, line, name) }
                Event::Example(example) => {
                    self.test_ended(example);
                    repaint = true;
                }
            }
        }
        if over.is_none() && !failed_start { return Effect { repaint, ..Effect::default() } }
        for (file, line, name) in self.state.test_results.take_begun() {
            self.test_ended(report::Example::unfinished(file, line, name));
        }
        let ended = if failed_start { "did not start".to_owned() } else { over.flatten().unwrap_or(crate::terminal::Exit { code: None, signal: None }).to_string() };
        self.test_group_over(&ended, closed)
    }

    /// The debugged tests got no tab, as `why` says: their run is over.
    pub(super) fn tests_without_tab(&mut self, why: &str) {
        if self.test_runs.run.as_ref().is_some_and(|r| !r.finished && r.now.tab.is_none()) { self.test_group_over(why, true); }
    }

    /// Keeps the result of a test of the running group.
    fn test_ended(&mut self, example: report::Example) {
        let Some(run) = self.test_runs.run.as_mut() else { return };
        let (id, stopped, cwd) = (run.id, run.stopped, run.now.cwd.clone());
        // One outside the folder the run is in is named by the way there.
        let file = self.reported(&cwd, &example.file);
        self.state.test_results.end(&file, &example.name);
        let again = example.again;
        let entry = self.entry_of(id, &file, &cwd, example);
        let Some(entry) = (if stopped { interrupted(entry) } else { Some(entry) }) else { return };
        if let Some(run) = self.test_runs.run.as_mut() {
            if entry.extent != Extent::Outer && !again { run.counted.add(entry.outcome) }
            if entry.difference.is_some() && !run.auto_opened && self.state.settings.open_test_difference {
                run.auto_opened = true;
                self.test_runs.difference = Some((file.clone(), entry.name.clone(), entry.line));
            }
        }
        self.state.test_results.record(file, entry);
    }

    /// The running group ended, as `ended` says; `closed` with its tab. The next one starts, unless the run was stopped.
    fn test_group_over(&mut self, ended: &str, closed: bool) -> Effect {
        let Some(run) = self.test_runs.run.as_mut() else { return Effect::default() };
        run.finished = true;
        let (id, count, restart, label) = (run.id, run.groups, run.restart, run.now.label.clone());
        let summary = std::mem::take(&mut run.counted);
        run.before.join(summary);
        if summary.total() == 0 { run.silent += 1 }
        let limited = run.now.reader.as_ref().is_some_and(|r| r.capped() || r.oversized() > 0 || r.malformed() > 0);
        let stopped = run.stopped || closed;
        let mut rest = std::mem::take(&mut run.rest);
        if restart && let Some(last) = self.test_runs.last.clone() {
            self.state.test_results.finish(id);
            return self.run_again(last);
        }
        self.state.messages.push(if summary.total() == 0 { format!("{label}: no results reported ({ended})") } else { format!("{label}: {summary}") });
        if limited { self.state.messages.push("Some test results could not be read (too large or malformed); they are not shown".into()); }
        if stopped && !rest.is_empty() {
            let left: Vec<&str> = rest.iter().map(|g| g.plan.label.as_str()).collect();
            self.state.messages.push(format!("Stopped: {} not run", left.join(", ")));
        } else if !rest.is_empty() {
            // Its tab comes to the front only in place of the one before it, and never under the keys.
            let view = self.state.terminal.view(crate::terminal::Panel::Run);
            let front = view.shown() && !view.focused() && view.active().map(|t| (t.id(), t.generation())) == self.test_runs.tab();
            let waiting = rest.len();
            let started = self.start_next_group(&mut rest, id, None, front);
            let Some(run) = self.test_runs.run.as_mut() else { return Effect::default() };
            run.silent += waiting - rest.len() - usize::from(started.is_some());
            if let Some((started, marks, effect)) = started {
                // Those that ended, or could not start, no longer run.
                self.state.test_results.run_only(id, &marks.iter().chain(rest.iter().flat_map(|g| &g.marks)).map(|(f, _)| f.as_path()).collect());
                run.earlier.extend(run.now.tab);
                (run.now, run.rest, run.finished) = (started, rest, false);
                return effect;
            }
        }
        self.state.test_results.finish(id);
        if count > 1 && !stopped && let Some(run) = &self.test_runs.run {
            let silent = match run.silent { 0 => String::new(), 1 => "; 1 group reported nothing".into(), n => format!("; {n} groups reported nothing") };
            self.state.messages.push(format!("Tests: {} in {count} groups{silent}", run.before));
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// `file` as a report names it, from `cwd` or by its real path: below the folder that was opened, also when that is a link.
    fn reported(&self, cwd: &Path, file: &Path) -> PathBuf {
        let file = run_config::normal(&cwd.join(file));
        let below = self.state.project.as_ref().zip(self.project_real.as_deref()).filter(|(p, real)| p.root() != *real).and_then(|(p, real)| Some(p.root().join(file.strip_prefix(real).ok()?)));
        below.unwrap_or(file)
    }

    fn entry_of(&self, run: u64, file: &Path, cwd: &Path, example: report::Example) -> Entry {
        // The open tab's name for the test on that line, so its mark finds it however the reporter named it.
        let of = self.state.tabs.iter().find(|t| t.source == file && !crate::test_results::naming(file).exact).and_then(|t| t.tests.as_ref())
            .and_then(|tests| tests.starting((example.line as usize).saturating_sub(1)).filter(|t| !t.is_group()).map(|t| t.item.name.clone()))
            .filter(|of| *of != example.name);
        let outcome = match example.status {
            report::Status::Passed => Outcome::Passed,
            report::Status::Failed => Outcome::Failed,
            report::Status::Error => Outcome::Error,
            report::Status::Pending | report::Status::Skipped => Outcome::Skipped,
        };
        let difference = match (example.kind, example.expected, example.actual) {
            (Some(kind), Some(expected), Some(actual)) => Some(Arc::new(Difference {
                json: kind == report::ValueKind::Json, expected, actual, truncated: example.truncated,
                fixture: example.fixture.map(|f| self.reported(cwd, &f)),
            })),
            _ => None,
        };
        let frames = example.backtrace.into_iter().map(|f| Frame { file: self.reported(cwd, &f.file), line: f.line, label: f.label }).collect();
        Entry { name: example.name, of, line: example.line, outcome, message: example.message, difference, frames, duration: example.duration, run, extent: example.extent, package: example.package.map(|f| self.reported(cwd, &f)) }
    }

    /// The failure Show Difference shows: with the keys in the results that of the selected row, else the one of the test at the caret, else the last run's first with values.
    pub(super) fn difference_target(&self) -> Option<&Entry> {
        let results = &self.state.test_results;
        if self.test_view_has_keys() && let Some(row) = self.state.selected_test() { return self.state.test_entry(&row.key).filter(|e| e.difference.is_some()) }
        let at_caret = self.state.active().and_then(|tab| {
            let tests = tab.tests.as_ref()?;
            let line = self.caret_line(tab)?;
            let mut test = tests.at(line);
            while let Some(t) = test {
                if let Some(e) = results.entries_of(&tab.source, &t).into_iter().find(|e| e.difference.is_some()) { return Some(e); }
                test = t.item.parent.and_then(|p| tests.get(p as usize));
            }
            None
        });
        at_caret.or_else(|| results.failures().map(|(_, e)| e).find(|e| e.difference.is_some()))
    }

    /// Lenz Diff on the failure's expected and actual values (or, when the expected value came from a project
    /// fixture, on that file against the actual value, so the actual can be taken into it).
    pub fn test_difference_launch(&mut self, exe: &Path, terminal: bool) -> Result<lenz_content::open::Launch, String> {
        let entry = self.difference_target().cloned().ok_or("Show Test Difference: No failed comparison to show")?;
        self.difference_launch_for(&entry, exe, terminal)
    }

    /// A run asked for Lenz Diff to open by itself: the adapter calls [`Session::take_test_difference`].
    pub fn test_difference_pending(&self) -> bool {
        self.test_runs.difference.is_some() || self.dbt_comparison_pending()
    }

    /// The Lenz Diff that is to open by itself, once: a run's (Open Lenz Diff on Test Value Mismatch), or dbt's two
    /// versions of its SQL.
    pub fn take_test_difference(&mut self, exe: &Path, terminal: bool) -> Option<Result<lenz_content::open::Launch, String>> {
        let Some((file, name, line)) = self.test_runs.difference.take() else { return self.take_dbt_comparison(exe, terminal) };
        let entry = self.state.test_results.entries(&file).iter().find(|e| e.name == name && e.line == line && e.difference.is_some())?.clone();
        Some(self.difference_launch_for(&entry, exe, terminal))
    }

    fn difference_launch_for(&mut self, entry: &Entry, exe: &Path, terminal: bool) -> Result<lenz_content::open::Launch, String> {
        const WHAT: &str = "Show Test Difference";
        let difference = entry.difference.as_ref().ok_or("Show Test Difference: No failed comparison to show")?;
        let dir = self.test_runs.private_dir().map_err(|e| format!("{WHAT}: {e}"))?;
        let folder = dir.join(format!("difference-{}", self.test_runs.next_id()));
        std::fs::create_dir(&folder).map_err(|e| format!("Show Test Difference: {e}"))?;
        let extension = if difference.json { "json" } else { "txt" };
        let write = |name: &str, text: &str| -> Result<PathBuf, String> {
            let path = folder.join(format!("{name}.{extension}"));
            std::fs::write(&path, text).map_err(|e| format!("Show Test Difference: {e}"))?;
            Ok(path)
        };
        let actual = write("actual", &with_newline(&difference.actual))?;
        let fixture = difference.fixture.as_ref().filter(|f| f.is_file());
        let expected = match fixture {
            Some(fixture) => fixture.clone(),
            None => write("expected", &with_newline(&difference.expected))?,
        };
        let launch = self.compare_launch_as(WHAT, &expected, &actual, exe, terminal)?;
        let name = &entry.name;
        let what = match fixture {
            Some(f) => format!("Lenz Diff: {} (fixture) and the actual value of “{name}”", f.file_name().map_or_else(|| f.to_string_lossy(), |n| n.to_string_lossy())),
            None => format!("Lenz Diff: expected and actual values of “{name}”"),
        };
        self.state.messages.push(what);
        if difference.truncated { self.state.messages.push("The values were cut at 8 MiB; the difference may continue".into()); }
        Ok(launch)
    }

    /// Go to Test's equally good candidates for `rel`, listed to choose among.
    pub(super) fn show_counterparts(&mut self, rel: &str, candidates: &[String]) {
        self.search_seq += 1;
        let root = self.state.project.as_ref().map(|p| (p.root().to_path_buf(), p.generation()));
        let name = rel.rsplit('/').next().unwrap_or(rel).to_owned();
        let mut results = self.new_results(self.search_seq, ResultsKind::Counterparts, name, Scope::Project, root, 0, false);
        for c in candidates {
            results.hits.push(search::Hit { path: c.as_str().into(), line: 0, range: 0..0, text: c.as_str().into(), decl: None, origin: None });
        }
        results.done = true;
        results.rebuild_rows();
        self.replace_results(results);
    }

    /// The next (or previous) failure of the last run: its file opens at the failing line.
    pub(super) fn step_failure(&mut self, forward: bool) -> Effect {
        let failures: Vec<(PathBuf, u32, String, u32)> = self.state.test_results.failures().map(|(f, e)| (f.to_path_buf(), e.failure_line(f), e.name.clone(), e.line)).collect();
        if failures.is_empty() { return self.command(Command::Notice("No test failures".into())); }
        let n = failures.len();
        let index = match (self.test_runs.failure, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.test_runs.failure = Some(index);
        let Some((file, line, name, at)) = failures.get(index).cloned() else { return Effect::default() };
        self.select_failure(&file, name, at);
        let effect = self.command(Command::OpenAt { path: file, at: lenz_content::goto::LineColumn { line, column: None } });
        self.state.messages.push(format!("Failure {} of {n}", index + 1));
        effect
    }

    /// Run Tests for Local Changes / Branch Changes: the changed tests whole, and the tests of changed sources.
    /// Git runs off the UI thread; [`Session::changed_files_found`] starts the run.
    pub(super) fn run_changed_tests(&mut self, branch: bool) -> Effect {
        let id = if branch { CommandId::RunBranchChangesTests } else { CommandId::RunLocalChangesTests };
        if let Some(why) = self.disabled(id) { return self.command(Command::Notice(format!("{}: {why}", id.label()))); }
        let Some(project) = self.state.project.as_ref() else { return Effect::default() };
        let root = project.root().to_path_buf();
        let request = self.test_runs.next_id();
        self.test_runs.changed_request = Some(request);
        let (tx, bases) = (self.tx.clone(), self.branch_bases.clone());
        self.jobs.submit(Priority::Visible, move || {
            let result = changed_files(&root, branch, &bases);
            let _ = tx.send_blocking(Completion::ChangedFiles { request, root, branch, result });
        });
        self.state.messages.push(format!("{}: finding changed files…", id.label()));
        Effect { repaint: true, ..Effect::default() }
    }

    pub(super) fn changed_files_found(&mut self, request: u64, root: &Path, branch: bool, result: Result<(Vec<String>, Option<String>), String>) -> Effect {
        // Only the latest request, for the project still open.
        if self.test_runs.changed_request != Some(request) { return Effect::default(); }
        self.test_runs.changed_request = None;
        let id = if branch { CommandId::RunBranchChangesTests } else { CommandId::RunLocalChangesTests };
        let Some(project) = self.state.project.as_ref().filter(|p| p.root() == root) else { return Effect::default() };
        let changed = match result {
            Ok((changed, gone)) => {
                if let Some(gone) = gone { self.state.messages.push(format!("{}: {gone} no longer exists; using the default base", id.label())); }
                changed
            }
            Err(why) => return self.command(Command::Notice(format!("{}: {why}", id.label()))),
        };
        let paths = project.paths();
        let mut files: Vec<(String, Kind)> = Vec::new();
        for rel in changed.iter().filter(|r| runs_tests(Path::new(r))) {
            // A changed test runs whole; a changed source runs its test. Test support (helpers, factories) runs none.
            let test = match swept_framework(rel) {
                Some(framework) => Some((rel.clone(), framework)),
                None if run_config::test_path(rel) => None,
                None => crate::relevant::counterparts(rel, paths.iter().map(|p| &**p)).ok()
                    .and_then(|c| c.candidates.into_iter().next())
                    .and_then(|t| swept_framework(&t).map(|f| (t, f))),
            };
            if let Some(test) = test.filter(|(t, _)| project.has_file(t) && !files.iter().any(|(f, _)| f == t)) { files.push(test); }
        }
        let (files, unknown) = run_config::runners(root, files, self.state.semantics.settings(), None);
        if files.is_empty() { return self.command(Command::Notice(format!("{}: {}", id.label(), unknown.unwrap_or("no changed tests, or tests of changed files")))); }
        // One command runs one framework in one project: they run in turn, the largest first.
        let groups = by_home(root, files);
        let several = groups.len() > 1;
        let groups = groups.into_iter().map(|((home, framework), files)| TestGroup {
            targets: files.iter().map(|rel| Target::whole(root.join(rel), framework)).collect(),
            names: None,
            what: several.then(|| format!("{} ({})", within_project(root, &home), counted_files(files.len()))),
        }).collect();
        self.start_test_groups(groups)
    }

    /// The Changed watcher saw `paths` change: results of tests in them become stale.
    pub(super) fn tests_changed(&mut self, paths: &std::collections::BTreeSet<PathBuf>, overflow: bool) {
        let files: Vec<PathBuf> = self.state.test_results.files().filter(|f| overflow || paths.contains(*f)).map(Path::to_path_buf).collect();
        for file in files {
            self.state.test_results.changed(&file);
            self.listed_tests_changed(&file);
        }
    }
}

/// `3 files`.
fn counted_files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// The project folder `home` as `root` holds it: `engines/billing`, and `.` for the root itself.
fn within_project(root: &Path, home: &Path) -> String {
    home.strip_prefix(root).ok().filter(|h| !h.as_os_str().is_empty()).map_or_else(|| ".".into(), |h| h.to_string_lossy().into_owned())
}

/// Test files of the project at `root` by what one run takes, a framework in one project: the most files first, then by
/// path.
fn by_home(root: &Path, files: Vec<(String, Kind)>) -> Vec<((PathBuf, Kind), Vec<String>)> {
    // Looked up on disk once per folder.
    let mut homes: HashMap<(String, &str), PathBuf> = HashMap::new();
    let mut groups: Vec<((PathBuf, Kind), Vec<String>)> = Vec::new();
    for (path, kind) in files {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned();
        let home = homes.entry((folder, kind.id)).or_insert_with(|| kind.tests.map_or_else(|| root.to_path_buf(), |t| (t.home)(&root.join(&path), Some(root)))).clone();
        match groups.iter_mut().find(|((h, k), _)| *h == home && *k == kind) {
            Some((_, files)) => files.push(path),
            None => groups.push(((home, kind), vec![path])),
        }
    }
    groups.sort_by(|(_, a), (_, b)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    groups
}

/// The order in which a command names its files: a folder's own before its folders', each by name. The inventory has them
/// as the disk lists them, which differs from disk to disk.
fn files_first(path: &str) -> impl Iterator<Item = (bool, &str)> {
    let mut parts = path.split('/').peekable();
    std::iter::from_fn(move || { let part = parts.next()?; Some((parts.peek().is_some(), part)) })
}

/// Files changed in the worktree at `root` (against HEAD, untracked included), and with `branch` also what the branch
/// changed since it split from its base; relative to `root`. Git lists them NUL-separated, so no name is quoted.
pub(super) fn changed_files(root: &Path, branch: bool, bases: &lenz_content::branch_bases::BranchBases) -> Result<(Vec<String>, Option<String>), String> {
    let mut files = std::collections::BTreeSet::new();
    let mut add = |args: &[&str]| -> Result<(), String> {
        let out = lenz_content::git::run(root, args)?;
        files.extend(out.split(|&b| b == 0).filter(|n| !n.is_empty()).map(|n| String::from_utf8_lossy(n).into_owned()));
        Ok(())
    };
    add(&["diff", "-z", "--name-only", "--relative", "HEAD"])?;
    add(&["ls-files", "-z", "--others", "--exclude-standard"])?;
    let mut gone = None;
    if branch {
        let (fork, was) = fork(root, bases)?;
        gone = was;
        add(&["diff", "-z", "--name-only", "--relative", &fork, "HEAD"])?;
    }
    Ok((files.into_iter().collect(), gone))
}

/// Where the branch at `root` left its base, and the base chosen for it that no longer exists.
pub(super) fn fork(root: &Path, bases: &lenz_content::branch_bases::BranchBases) -> Result<(String, Option<String>), String> {
    // the base Show Branch Changes counts from: chosen in Lenz Diff, else main or master
    let current = lenz_content::branches::git_dir(root).ok().and_then(|gd| lenz_content::branches::head(root, &gd))
        .and_then(|h| h.branch).map_or_else(|| "HEAD".into(), |b| format!("refs/heads/{b}"));
    let (base, gone) = lenz_content::branch_bases::branch_base(root, &current, None, bases);
    Ok((lenz_content::branches::merge_base(root, &base?.name, "HEAD")?, gone))
}

fn with_newline(text: &str) -> String {
    if text.ends_with('\n') { text.to_owned() } else { format!("{text}\n") }
}

/// The runner of the tests in `tests` (file `rel`).
fn framework_of(tests: &TabTests, rel: &str) -> Option<Kind> {
    let style = tests.get(0).map_or(lenz_content::highlight::TestStyle::Spec, |t| t.item.style);
    framework(style, rel)
}

fn target_of(file: &Path, rel: &str, tests: &TabTests, test: &Test<'_>) -> Option<Target> {
    let kind = framework(test.item.style, rel)?;
    let mut lines = Vec::new();
    if test.is_group() {
        // The tests it holds; a group holding every test in the file runs the file itself.
        let leaves: Vec<Test<'_>> = tests.iter().filter(|t| !t.is_group()).collect();
        let held: Vec<u32> = leaves.iter().filter(|t| tests.holds(test.index, t)).map(|t| t.first_line as u32 + 1).collect();
        if !held.is_empty() && held.len() == leaves.len() && !tests.limited() {
            return Some(Target::whole(file.to_path_buf(), kind));
        }
        lines = held;
    }
    let selector = kind.tests.and_then(|t| (t.select)(tests, test));
    Some(Target { file: file.to_path_buf(), line: Some(test.first_line as u32 + 1), framework: kind, selector, lines })
}
