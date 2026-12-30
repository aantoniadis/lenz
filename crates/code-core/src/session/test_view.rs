//! The Tests tab of the Run and Debug windows: the last run's rows ([`crate::test_view`]), what is selected in them, the details of
//! it and what can be done with it. Both editors draw these rows and send [`TestCommand`]s.

use super::run_debug::{SUPPORTED, UNSUPPORTED};
use super::*;
use crate::terminal::{Command as T, Id, Panel};
use crate::test_items::{TabTests, Test};
use crate::test_results::{Entry, Extent, Mark, Outcome, Summary};
use crate::test_view::{Folds, Row, RowKey, RowKind, rows, shown_time};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

/// So many files with a failure open by themselves.
const OPENED: usize = 20;

const UNSELECTED: &str = "Select a test in the results";

/// The tabs of a test run in the Run window: what ran, and where it is too narrow for both its details apart, or its own text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestTab {
    Tests,
    Details,
    Output,
}

impl TestTab {
    pub fn label(self) -> &'static str {
        match self { Self::Tests => "Tests", Self::Details => "Details", Self::Output => "Output" }
    }
}

/// What the results view does. Rows and details are meant by their places in [`State::test_rows`] and [`State::test_details`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestCommand {
    /// Brings a tab of the Run window's test run to the front.
    Tab(TestTab),
    Select(usize),
    /// Opens (`true`) or closes a file, a group or a test with cases.
    Fold(usize, bool),
    /// Selects a row and goes to its test, for a failed one to where it failed.
    Open(usize),
    SelectDetail(usize),
    OpenDetail(usize),
    /// Run or debug what the selected row has.
    Run { debug: bool },
    GoToTest,
    GoToFailure,
    CopyFailure,
    FailedOnly(bool),
}

/// A line of what is known of the selected row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail {
    Name(String),
    Result { mark: Option<Mark>, text: String },
    Place { text: String, file: PathBuf, line: u32 },
    /// Why it failed or was skipped, as its runner says it: several lines.
    Message(String),
    /// Show Difference, for two values that were compared.
    Difference,
    /// A place in the backtrace.
    Frame { text: String, file: PathBuf, line: u32 },
    Note(String),
}

impl Detail {
    /// Whether it can be chosen and opened.
    pub fn opens(&self) -> bool {
        matches!(self, Detail::Place { .. } | Detail::Difference | Detail::Frame { .. })
    }
}

/// A line of the details as an editor draws it: which of [`State::test_details`] it is of, and its text. An empty one between
/// two of them is of none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailLine {
    pub detail: Option<usize>,
    pub text: String,
}

/// `details` in lines of at most `columns`.
pub fn detail_lines(details: &[Detail], columns: usize) -> Vec<DetailLine> {
    let columns = columns.max(8);
    let mut lines = Vec::new();
    for (i, detail) in details.iter().enumerate() {
        let first_frame = matches!(detail, Detail::Frame { .. }) && !matches!(i.checked_sub(1).map(|i| &details[i]), Some(Detail::Frame { .. }));
        if i > 0 && (first_frame || matches!(detail, Detail::Message(_) | Detail::Difference)) { lines.push(DetailLine { detail: None, text: String::new() }) }
        let text = match detail {
            Detail::Name(text) | Detail::Result { text, .. } | Detail::Place { text, .. } | Detail::Message(text) | Detail::Frame { text, .. } | Detail::Note(text) => text,
            Detail::Difference => "Show Difference",
        };
        for line in text.split('\n') {
            let line: String = line.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect();
            let (starts, indent) = (lenz_content::wrap::wrap_starts(&line, columns), lenz_content::wrap::continuation_indent(&line, columns));
            let mut from = 0;
            for to in starts.into_iter().chain([line.len()]) {
                let part = line.get(from..to).unwrap_or_default().trim_end();
                lines.push(DetailLine { detail: Some(i), text: if from == 0 { part.to_owned() } else { " ".repeat(indent) + part } });
                from = to;
            }
        }
    }
    lines
}

/// The view's state, on [`State`]. All but `failed_only` is of one run.
pub(super) struct TestView {
    /// The last run (0: none yet), for jobs that read its files: they do not start for one that is over.
    run: Arc<AtomicU64>,
    /// Its terminal tabs, each with which of its programs it was.
    tabs: Vec<(Id, u64)>,
    pub(super) tab: TestTab,
    /// The user chose the tab in this run.
    chosen: bool,
    rows: Vec<Row>,
    counts: Summary,
    /// The results' revision that was counted, and the one that the rows show; `None`: they are to be made again.
    counted: Option<u64>,
    built: Option<u64>,
    folds: Folds,
    /// The files that opened because a test in them failed.
    opened: HashSet<PathBuf>,
    selected: Option<RowKey>,
    /// Where that is among the rows.
    at: Option<usize>,
    by_user: bool,
    detail: Option<usize>,
    /// The tests of the files that are open in the list, and those files that were read for them.
    pub(super) tests: HashMap<PathBuf, TabTests>,
    /// Those as they were when they ran: the lines that the results tell are of these.
    ran_tests: HashMap<PathBuf, TabTests>,
    asked: HashSet<PathBuf>,
    started: Instant,
    took: Option<Duration>,
}

impl Default for TestView {
    fn default() -> Self {
        TestView {
            run: Arc::default(), tabs: Vec::new(), tab: TestTab::Tests, chosen: false, rows: Vec::new(), counts: Summary::default(), counted: None, built: None, folds: Folds::default(), opened: HashSet::new(),
            selected: None, at: None, by_user: false, detail: None, tests: HashMap::new(), ran_tests: HashMap::new(), asked: HashSet::new(), started: Instant::now(), took: None,
        }
    }
}

impl TestView {
    fn ran(&self) -> bool {
        self.run.load(Ordering::Relaxed) != 0
    }

    /// `tests` are those of `file` now; `ran`: it has not changed since it ran.
    fn found(&mut self, file: PathBuf, tests: TabTests, ran: bool) {
        if ran { self.ran_tests.entry(file.clone()).or_insert_with(|| tests.clone()); }
        self.tests.insert(file, tests);
    }

    fn select(&mut self, key: RowKey) {
        if self.selected.as_ref() != Some(&key) { self.detail = None }
        self.at = self.rows.iter().position(|r| r.key == key);
        self.selected = Some(key);
    }
}

fn file_key(file: &Path) -> RowKey {
    RowKey { file: file.to_path_buf(), name: None, line: 0 }
}

/// `2 failed · 14 passed · 1 skipped`, or while it goes on what passed first.
fn counted(counts: Summary, running: bool) -> Vec<String> {
    let mut all = [(counts.failed, "failed"), (counts.passed, "passed"), (counts.skipped, "skipped")];
    if running { all.swap(0, 1) }
    all.into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect()
}

impl State {
    /// The rows of the last test run, as they were when the view was last on the screen.
    pub fn test_rows(&self) -> &[Row] {
        &self.tests_view.rows
    }

    /// The selected row.
    pub fn test_row(&self) -> Option<usize> {
        self.tests_view.at
    }

    /// The chosen line of [`State::test_details`].
    pub fn test_detail(&self) -> Option<usize> {
        self.tests_view.detail
    }

    /// Whether only failed and running tests are listed.
    pub fn failed_tests_only(&self) -> bool {
        self.tests_view.folds.failed_only
    }

    /// The run's mark and counts: `2 failed · 14 passed · 1 skipped · 3.2 s`.
    pub fn test_heading(&self) -> (Option<Mark>, String) {
        let v = &self.tests_view;
        if !v.ran() { return (None, String::new()) }
        let running = self.test_results.running();
        let mut said = counted(v.counts, running);
        if said.is_empty() { said.push(if running { "Running" } else { "No results" }.to_owned()) }
        let took = v.took.unwrap_or_else(|| v.started.elapsed());
        // While it goes on, whole seconds.
        said.push(match took.as_secs() { _ if !running => shown_time(took.as_secs_f64()), s if s < 60 => format!("{s} s"), s => shown_time(s as f64) });
        let mark = if running { Some(Mark::Running) }
            else if v.counts.failed > 0 { Some(Mark::Ended(Outcome::Failed)) }
            else if v.counts.skipped > 0 { Some(Mark::Ended(Outcome::Skipped)) }
            else { (v.counts.passed > 0).then_some(Mark::Ended(Outcome::Passed)) };
        (mark, said.join(" · "))
    }

    /// The tab in front in the Run window's test run. A window with room for the details beside the list shows `Details` as `Tests`.
    pub fn test_tab(&self) -> TestTab {
        self.tests_view.tab
    }

    /// The tabs of the Run window; none when the tab in front of it is not one of the last test run's.
    pub fn test_tabs(&self, two_columns: bool) -> Vec<TestTab> {
        let ours = self.terminal.view(Panel::Run).active().is_some_and(|t| self.tests_view.tabs.contains(&(t.id(), t.generation())));
        if !ours || self.run_hosted() { return Vec::new() }
        if two_columns { vec![TestTab::Tests, TestTab::Output] } else { vec![TestTab::Tests, TestTab::Details, TestTab::Output] }
    }

    /// Whether the list or the details are in front in the Run window, and not a program's output.
    pub fn tests_in_run_window(&self) -> bool {
        self.tests_view.tab != TestTab::Output && !self.test_tabs(true).is_empty()
    }

    /// Whether the program of the debug session shown is the last test run's.
    pub(super) fn debugs_tests(&self) -> bool {
        self.debug().and_then(|d| d.program).is_some_and(|p| self.tests_view.tabs.contains(&p))
    }

    fn tests_in_debug_window(&self) -> bool {
        self.debug_window_shown() && self.debug().is_some_and(|d| matches!(d.tab, DebugTab::Tests | DebugTab::TestDetails)) && self.debugs_tests()
    }

    /// Whether the list or the details are on the screen.
    pub fn test_view_shown(&self) -> bool {
        self.terminal.view(Panel::Run).shown() && self.tests_in_run_window() || self.tests_in_debug_window()
    }

    /// Whether the run's counts are on the screen: beside its output too.
    fn test_heading_shown(&self) -> bool {
        self.terminal.view(Panel::Run).shown() && !self.test_tabs(true).is_empty() || self.tests_in_debug_window()
    }

    /// Whether the heading's time moves on the screen.
    pub fn test_clock_runs(&self) -> bool {
        self.test_results.running() && self.test_heading_shown()
    }

    /// What an empty list says.
    pub fn test_list_note(&self) -> Option<&'static str> {
        let (v, running) = (&self.tests_view, self.test_results.running());
        if !v.rows.is_empty() || !v.ran() { return None }
        Some(if v.folds.failed_only { "No failed tests" } else if running { "Waiting for the first result" } else { "No results" })
    }

    /// The right-click menu of a row.
    pub fn test_row_menu(&self) -> Vec<MenuEntry> {
        use MenuEntry::{Command as C, Separator};
        vec![C(CommandId::RunSelectedTest), C(CommandId::DebugSelectedTest), Separator, C(CommandId::GoToSelectedTest), C(CommandId::GoToSelectedFailure), C(CommandId::ShowTestDifference), Separator, C(CommandId::CopyTestFailure)]
    }

    pub(super) fn selected_test(&self) -> Option<&Row> {
        self.tests_view.rows.get(self.tests_view.at?)
    }

    /// The result `key`'s row has itself: none for a file or a group.
    pub(super) fn test_entry(&self, key: &RowKey) -> Option<&Entry> {
        let name = key.name.as_deref()?;
        let named = || self.test_results.last_entries(&key.file).filter(|e| e.name == name);
        named().find(|e| e.line == key.line).or_else(|| named().next())
    }

    /// The result of the selected row, when that failed.
    fn selected_failure(&self) -> Option<(&Path, &Entry)> {
        let row = self.selected_test()?;
        self.test_entry(&row.key).filter(|e| e.outcome.failed()).map(|e| (row.key.file.as_path(), e))
    }

    /// The test of `key`'s row, or the one that it is a case of, as its file has it now: with all of the file's, and the lines
    /// that it has moved by.
    fn test_now(&self, key: &RowKey) -> Option<(&TabTests, Test<'_>, i64)> {
        let (v, file, entry) = (&self.tests_view, &key.file, self.test_entry(key));
        let open = self.tabs.iter().find(|t| t.source == *file).and_then(Tab::runnable_tests);
        let now = open.or_else(|| v.tests.get(file))?;
        // A row without a result has its line from the tests that were read last.
        let Some(before) = (if entry.is_some() { &v.ran_tests } else { &v.tests }).get(file) else {
            // It changed before it was read: the reported line is all that is known.
            let name = entry.and_then(|e| e.of.as_ref()).or(key.name.as_ref())?;
            let named = || now.iter().filter(|t| t.item.name == *name);
            let test = named().find(|t| t.first_line as u32 + 1 == key.line).or_else(|| named().next())?;
            return Some((now, test, test.first_line as i64 + 1 - i64::from(key.line)));
        };
        let test = match entry {
            Some(e) => before.get(crate::test_view::test_of(file, before, e)?)?,
            None => before.iter().find(|t| Some(&t.item.name) == key.name.as_ref() && t.first_line as u32 + 1 == key.line)?,
        };
        // Of several with one name, the one in the same place among them.
        let nth = before.iter().take(test.index).filter(|t| t.item.name == test.item.name).count();
        let named = || now.iter().filter(|t| t.item.name == test.item.name);
        let found = named().nth(nth).or_else(|| named().last())?;
        Some((now, found, found.first_line as i64 - test.first_line as i64))
    }

    /// Where 1-based `line` of the file of `key`'s row is now, by how far the row's test moved.
    fn moved(&self, key: &RowKey, line: u32) -> u32 {
        self.test_now(key).map_or(line, |(.., by)| (i64::from(line) + by).clamp(1, u32::MAX.into()) as u32)
    }

    /// A place in the project's files, as the details show it: `spec/cart_spec.rb:12`.
    fn test_place(&self, file: &Path, line: u32) -> String {
        format!("{}:{line}", self.project_relative(file))
    }

    fn frame_text(&self, f: &crate::test_results::Frame) -> String {
        let place = self.test_place(&f.file, f.line);
        if f.label.is_empty() { place } else { format!("{place}  in {}", f.label) }
    }

    /// What is known of the selected row.
    pub fn test_details(&self) -> Vec<Detail> {
        let Some(row) = self.selected_test() else { return if self.tests_view.rows.is_empty() { Vec::new() } else { vec![Detail::Note(UNSELECTED.into())] } };
        let (file, entry) = (&row.key.file, self.test_entry(&row.key));
        let counts = counted(row.counts, false);
        let mut result = if entry.is_none() && !counts.is_empty() { counts } else { vec![row.mark.map_or(row.note, Mark::label).to_owned()] };
        result.extend(row.time.map(shown_time));
        let mut all = vec![Detail::Name(row.key.name.clone().unwrap_or_else(|| self.project_relative(file))), Detail::Result { mark: row.mark, text: result.join(" · ") }];
        if row.kind != RowKind::File {
            let line = entry.map_or(row.key.line, |e| e.line);
            all.push(Detail::Place { text: self.test_place(file, line), file: file.clone(), line });
        }
        if self.test_results.stale(file) { all.push(Detail::Note("file changed since".into())) }
        let Some(entry) = entry else { return all };
        let message = entry.message.as_deref().map(str::trim_end).filter(|m| !m.is_empty());
        all.extend(message.map(|m| Detail::Message(m.to_owned())));
        if entry.difference.is_some() { all.push(Detail::Difference) }
        all.extend(entry.frames.iter().map(|f| Detail::Frame { text: self.frame_text(f), file: f.file.clone(), line: f.line }));
        all
    }
}

impl Session {
    /// Whether what is typed goes to the list or the details: their window has the keys and they are in front of it.
    pub fn test_view_has_keys(&self) -> bool {
        let terminal = &self.state.terminal;
        // The run's program may have had them when its tests came to the front; an agent's beside the window keeps them.
        if terminal.focused() { terminal.panel() == Panel::Run && self.state.test_view_shown() } else { self.launches.debug_keys && self.state.tests_in_debug_window() }
    }

    /// A run started: the view is of it alone from now on.
    pub(super) fn begin_test_view(&mut self, run: u64) {
        let v = &mut self.state.tests_view;
        v.run.store(run, Ordering::Relaxed);
        let folds = Folds { failed_only: v.folds.failed_only, ..Folds::default() };
        *v = TestView { run: v.run.clone(), folds, ..TestView::default() };
        // The debugger's window of an earlier run has none of it.
        for d in self.state.debug.iter_mut().filter(|d| matches!(d.tab, DebugTab::Tests | DebugTab::TestDetails)) { d.tab = DebugTab::Output }
    }

    /// Why the last run's list cannot be shown.
    pub(super) fn tests_gone(&self) -> Option<&'static str> {
        if !self.state.tests_view.ran() { return Some("No test run yet") }
        self.last_tests_tab().is_none().then_some("The last run's tab was closed: run the tests again")
    }

    /// A tab of the last test run: the one in front of the Run window, where it is one of them.
    fn last_tests_tab(&self) -> Option<Id> {
        let terminal = &self.state.terminal;
        let ours = |t: &&crate::terminal::Tab| self.state.tests_view.tabs.contains(&(t.id(), t.generation()));
        terminal.view(Panel::Run).active().filter(ours).or_else(|| terminal.tabs.iter().find(ours)).map(|t| t.id())
    }

    /// Show Test Results: the last run's tab on its tests, with the keys there; a debugged run's in the Debug window.
    pub(super) fn show_test_results(&mut self) -> Effect {
        if let Some(why) = self.disabled(CommandId::ShowTestResults) { return self.command(Command::Notice(format!("{}: {why}", CommandId::ShowTestResults.label()))) }
        let Some(tab) = self.last_tests_tab() else { return Effect::default() };
        self.terminal_command(T::Activate(tab));
        self.terminal_command(T::Show(Panel::Run));
        if self.state.run_hosted() { if let Some(d) = self.state.debug_mut() { d.tab = DebugTab::Tests } }
        else { self.test_view_command(TestCommand::Tab(TestTab::Tests)); }
        Effect { repaint: true, ..Effect::default() }
    }

    /// After each input: makes the rows again when the results or the view changed, while it shows. Returns whether it did.
    pub(super) fn sync_test_view(&mut self) -> bool {
        if !self.state.tests_view.ran() { return false }
        if !self.state.tests_view.tabs.iter().copied().eq(self.test_runs.tabs()) { self.state.tests_view.tabs = self.test_runs.tabs().collect() }
        if self.state.tests_view.took.is_none() && !self.state.test_results.running() { self.test_view_over() }
        if !self.state.test_heading_shown() { return false }
        let shown = self.state.test_view_shown();
        let (v, results) = (&mut self.state.tests_view, &self.state.test_results);
        let revision = Some(results.revision());
        let counted = v.counted != revision;
        if counted { (v.counts, v.counted) = (results.last_summary(), revision) }
        if !shown || v.built == revision { return counted }
        for file in results.failed_files() {
            if v.opened.len() == OPENED { break }
            if v.opened.contains(file) { continue }
            v.opened.insert(file.to_path_buf());
            v.folds.set.entry(file_key(file)).or_insert(true);
        }
        let files = results.last_files();
        let open: Vec<PathBuf> = files.iter().filter(|f| !v.asked.contains(*f) && v.folds.set.get(&file_key(f)).copied().unwrap_or(files.len() == 1)).cloned().collect();
        for file in open { self.read_tests(file) }
        let root = self.state.project.as_ref().map(|p| p.root().to_path_buf());
        let (v, results) = (&mut self.state.tests_view, &self.state.test_results);
        v.rows = rows(results, &v.tests, root.as_deref(), &v.folds);
        v.built = revision;
        v.at = v.selected.as_ref().and_then(|key| v.rows.iter().position(|r| r.key == *key));
        let free = if v.selected.is_some() { v.folds.failed_only } else { !v.by_user };
        if v.at.is_none() && free {
            let first = results.failures().next().map(|(file, e)| RowKey { file: file.to_path_buf(), name: Some(e.name.clone()), line: e.line });
            if let Some(first) = first { v.select(first) }
        }
        true
    }

    /// The run is over: where it says nothing of its tests, its output does; and the debugger has nothing more to show.
    fn test_view_over(&mut self) {
        let results = &self.state.test_results;
        let silent = results.last_files().iter().all(|f| results.last_entries(f).next().is_none());
        let debugged = self.state.debugs_tests();
        let v = &mut self.state.tests_view;
        v.took = Some(v.started.elapsed());
        if silent && !v.chosen { v.tab = TestTab::Output }
        if let Some(d) = self.state.debug_mut().filter(|d| debugged && matches!(d.tab, DebugTab::Variables | DebugTab::Frames)) {
            (d.tab, d.pane_at) = (if silent { DebugTab::Output } else { DebugTab::Tests }, None);
        }
    }

    /// The tests of `file`, whose row is open: from its tab, where that is as on disk, else read in the background.
    fn read_tests(&mut self, file: PathBuf) {
        let open = self.state.tabs.iter().find(|t| t.source == file && !self.state.view(t.id).is_none_or(|v| v.dirty())).and_then(Tab::runnable_tests).cloned();
        let v = &mut self.state.tests_view;
        v.asked.insert(file.clone());
        if let Some(tests) = open { let ran = !self.state.test_results.stale(&file); v.found(file, tests, ran); return }
        let (tx, live) = (self.tx.clone(), v.run.clone());
        let run = live.load(Ordering::Relaxed);
        self.jobs.submit(Priority::Visible, move || {
            if live.load(Ordering::Relaxed) != run { return }
            let tests = crate::test_items::read(&file);
            let _ = tx.send_blocking(Completion::TestsRead { run, file, tests });
        });
    }

    pub(super) fn tests_read(&mut self, run: u64, file: PathBuf, tests: Option<TabTests>) -> Effect {
        let v = &mut self.state.tests_view;
        if v.run.load(Ordering::Relaxed) == run {
            match tests { Some(tests) => { let ran = !self.state.test_results.stale(&file); v.found(file, tests, ran) } None => { v.tests.remove(&file); } }
            v.built = None;
        }
        Effect::default()
    }

    /// `file` changed on disk: its tests are read again when they are next looked at.
    pub(super) fn listed_tests_changed(&mut self, file: &Path) {
        let v = &mut self.state.tests_view;
        if v.asked.remove(file) { v.built = None }
    }

    /// Selects the failure `name` on `line` of `file` in the list, and opens what holds it.
    pub(super) fn select_failure(&mut self, file: &Path, name: String, line: u32) {
        let v = &mut self.state.tests_view;
        v.folds.set.retain(|k, open| *open || k.file != file || k.name.is_none());
        v.folds.set.insert(file_key(file), true);
        (v.by_user, v.built) = (true, None);
        v.select(RowKey { file: file.to_path_buf(), name: Some(name), line });
    }

    pub(super) fn test_view_disabled(&self, id: CommandId) -> Option<&'static str> {
        if id == CommandId::ShowFailedTestsOnly { return (!self.state.tests_view.ran()).then_some("No test run yet") }
        let Some(row) = self.state.selected_test().filter(|_| self.state.test_view_shown()) else { return Some(UNSELECTED) };
        let file = &row.key.file;
        match id {
            CommandId::RunSelectedTest | CommandId::DebugSelectedTest => {
                let dirty = self.state.tabs.iter().any(|t| t.source == *file && self.state.view(t.id).is_some_and(|v| v.dirty()));
                self.run_file_blocked(dirty).or_else(|| {
                    if id == CommandId::RunSelectedTest { return None }
                    if !SUPPORTED { return Some(UNSUPPORTED) }
                    crate::run_config::undebugged_tests(self.ran_with(file)?, &self.state.found)
                })
            }
            CommandId::GoToSelectedFailure | CommandId::CopyTestFailure => self.state.selected_failure().is_none().then_some("The selected test did not fail"),
            _ => None,
        }
    }

    pub(super) fn test_view_command(&mut self, c: TestCommand) -> Effect {
        let id = match &c {
            TestCommand::Run { debug: false } => Some(CommandId::RunSelectedTest),
            TestCommand::Run { debug: true } => Some(CommandId::DebugSelectedTest),
            TestCommand::GoToTest => Some(CommandId::GoToSelectedTest),
            TestCommand::GoToFailure => Some(CommandId::GoToSelectedFailure),
            TestCommand::CopyFailure => Some(CommandId::CopyTestFailure),
            TestCommand::FailedOnly(_) => Some(CommandId::ShowFailedTestsOnly),
            TestCommand::Tab(_) | TestCommand::Select(_) | TestCommand::Fold(..) | TestCommand::Open(_) | TestCommand::SelectDetail(_) | TestCommand::OpenDetail(_) => None,
        };
        if let Some(id) = id && let Some(why) = self.disabled(id) { return self.command(Command::Notice(format!("{}: {why}", id.label()))) }
        let repaint = Effect { repaint: true, ..Effect::default() };
        let v = &mut self.state.tests_view;
        match c {
            TestCommand::Tab(tab) => {
                (v.tab, v.chosen) = (tab, true);
                // What is looked for is in the output.
                if tab != TestTab::Output && self.state.terminal.current() == Panel::Run { self.terminal_command(T::FindClose); }
                repaint
            }
            TestCommand::Select(at) => {
                let Some(key) = v.rows.get(at).map(|r| r.key.clone()) else { return Effect::default() };
                v.by_user = true;
                v.select(key);
                repaint
            }
            TestCommand::Fold(at, open) => {
                let Some(row) = v.rows.get(at).filter(|r| r.open.is_some()) else { return Effect::default() };
                let key = row.key.clone();
                let inside = v.at.is_some_and(|i| i > at && v.rows.iter().take(i + 1).skip(at + 1).all(|r| r.depth > row.depth));
                if inside && !open { v.select(key.clone()) }
                v.folds.set.insert(key, open);
                v.built = None;
                repaint
            }
            TestCommand::Open(at) => {
                if v.rows.get(at).is_none() { return Effect::default() }
                self.test_view_command(TestCommand::Select(at));
                self.go_to_selected_test(true)
            }
            TestCommand::SelectDetail(at) => {
                if !self.state.test_details().get(at).is_some_and(Detail::opens) { return Effect::default() }
                self.state.tests_view.detail = Some(at);
                repaint
            }
            TestCommand::OpenDetail(at) => self.open_detail(at),
            TestCommand::Run { debug } => {
                self.test_runs.debug_next = debug;
                let effect = self.run_selected_test();
                self.test_runs.debug_next = false;
                effect
            }
            TestCommand::GoToTest => self.go_to_selected_test(false),
            TestCommand::GoToFailure => self.go_to_selected_test(true),
            TestCommand::CopyFailure => {
                let Some((_, e)) = self.state.selected_failure() else { return Effect::default() };
                let frames: Vec<String> = e.frames.iter().map(|f| self.state.frame_text(f)).collect();
                let parts = [e.name.clone(), e.message.as_deref().unwrap_or_default().trim_end().to_owned(), frames.join("\n")];
                let text = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n") + "\n";
                self.command(Command::CopyText(text))
            }
            TestCommand::FailedOnly(on) => {
                (v.folds.failed_only, v.built) = (on, None);
                repaint
            }
        }
    }

    /// Goes to the selected row's test as it is now; with `failure`, for a failed one to the line that failed.
    fn go_to_selected_test(&mut self, failure: bool) -> Effect {
        let Some(row) = self.state.selected_test() else { return Effect::default() };
        let (key, file) = (&row.key, row.key.file.clone());
        let Some(name) = &key.name else {
            let effect = self.command(Command::Open(file));
            return self.with_keys_in_editor(effect);
        };
        let line = match (self.state.test_entry(key), self.state.test_now(key)) {
            (Some(e), _) if failure && e.outcome.failed() => self.state.moved(key, e.failure_line(&file)),
            (_, Some((_, test, _))) if test.item.name == *name => test.first_line as u32 + 1,
            (e, _) => self.state.moved(key, e.map_or(key.line, |e| e.line)),
        };
        self.go_to_line_of(file, line)
    }

    fn open_detail(&mut self, at: usize) -> Effect {
        let Some(row) = self.state.selected_test() else { return Effect::default() };
        let (key, entry) = (&row.key, self.state.test_entry(&row.key));
        let (file, line) = match self.state.test_details().into_iter().nth(at) {
            Some(Detail::Place { .. }) => return self.go_to_selected_test(false),
            Some(Detail::Frame { file, line, .. }) => {
                let line = if file == key.file { self.state.moved(key, line) } else { line };
                (file, line)
            }
            Some(Detail::Difference) => {
                // The editor asks for it, as for one that opens by itself.
                self.test_runs.difference = entry.map(|e| (key.file.clone(), e.name.clone(), e.line));
                return Effect { repaint: true, ..Effect::default() };
            }
            _ => return Effect::default(),
        };
        self.go_to_line_of(file, line)
    }

    fn go_to_line_of(&mut self, path: PathBuf, line: u32) -> Effect {
        let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line, column: None } });
        self.with_keys_in_editor(effect)
    }

    fn with_keys_in_editor(&mut self, effect: Effect) -> Effect {
        if self.state.terminal.focused() { self.terminal_command(T::Focus(false)); }
        effect
    }

    /// Runs what the selected row has: a file, a group or test as at the caret, or a case or a package as Rerun Failed Tests does.
    fn run_selected_test(&mut self) -> Effect {
        let Some(key) = self.state.selected_test().map(|r| r.key.clone()) else { return Effect::default() };
        let entry = self.state.test_entry(&key).cloned();
        let picked: Vec<_> = match &entry { Some(e) => vec![(key.file.clone(), e.clone())], None if key.name.is_some() => Vec::new(), None => self.state.test_results.entries(&key.file).iter().map(|e| (key.file.clone(), e.clone())).collect() };
        if let Some(effect) = self.dbt_rerun(&picked, false) { return effect; }
        let groups = match (&key.name, entry) {
            (None, _) => match self.ran_with(&key.file) {
                Some(kind) => vec![test_runs::TestGroup::of(crate::test_run::Target::whole(key.file, kind), None)],
                None => return self.run_refused(test_runs::NO_RUNNER),
            },
            (Some(_), Some(e)) if e.extent == Extent::Package => self.groups_for(vec![(key.file, e)]),
            (Some(name), entry) => match (self.state.test_now(&key).filter(|(_, test, _)| test.item.name == *name), entry) {
                (Some((tests, test, _)), _) => match self.target_at(&key.file, tests, &test) {
                    Ok(target) => { let name = target.line.map(|_| name.clone()); vec![test_runs::TestGroup::of(target, Some(name))] }
                    Err(why) => return self.run_refused(why),
                },
                (None, Some(e)) => { let line = self.state.moved(&key, e.line); self.groups_for(vec![(key.file, Entry { line, ..e })]) }
                (None, None) => return self.run_refused(UNSELECTED),
            },
        };
        self.start_test_groups(groups)
    }
}
