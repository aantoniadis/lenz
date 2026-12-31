//! The last test run as rows of files, groups and tests, for the Tests tab of the Run and Debug windows: made from
//! [`crate::test_results`] and the tests a file's own syntax gives. What is selected and what the rows do is the session's.

use crate::test_items::TabTests;
use crate::test_results::{Entry, Extent, Mark, Outcome, Summary, TestResults, naming};
use lenz_content::highlight::TestStyle;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Which row it is, however the others move.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RowKey {
    pub file: PathBuf,
    /// The name of a test or group; `None` for the file's own row.
    pub name: Option<String>,
    /// The 1-based line it is on, which tells two of one name apart; 0 for the file.
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    File,
    Group,
    Test,
    /// What kept a package from running its tests.
    Package,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: RowKey,
    pub depth: u16,
    pub kind: RowKind,
    /// `None`: `note` stands in its place.
    pub mark: Option<Mark>,
    /// `no result`, `stopped`, or empty.
    pub note: &'static str,
    /// Its name without those of what it is in.
    pub name: String,
    /// In seconds; a file's and a group's is what their tests took.
    pub time: Option<f64>,
    /// What it holds, or is.
    pub counts: Summary,
    /// Whether its rows show; `None` where it holds none.
    pub open: Option<bool>,
}

/// What the user folded and left out.
#[derive(Clone, Debug, Default)]
pub struct Folds {
    /// The rows opened (`true`) or closed by hand or for a failure; the others are as their kind has it.
    pub set: HashMap<RowKey, bool>,
    pub failed_only: bool,
}

/// A test's time: `12 ms`, `3.2 s`, `1 min 5 s`.
pub fn shown_time(seconds: f64) -> String {
    let ms = (seconds * 1000.0).round();
    if ms < 1000.0 { return format!("{ms} ms") }
    if (seconds * 10.0).round() < 600.0 { return format!("{seconds:.1} s") }
    let whole = seconds.round() as u64;
    format!("{} min {} s", whole / 60, whole % 60)
}

/// The last run's rows, a file after the other by path. `tests` has what each open file's syntax gives; without it a file's
/// results are directly below it.
pub(crate) fn rows(results: &TestResults, tests: &HashMap<PathBuf, TabTests>, root: Option<&Path>, folds: &Folds) -> Vec<Row> {
    let files = results.last_files();
    let mut begun: HashMap<&Path, Vec<Leaf>> = HashMap::new();
    for (file, line, name) in results.begun() { begun.entry(file).or_default().push(Leaf::begun(name, *line)) }
    let mut out = Vec::new();
    for file in files {
        let mut leaves = begun.remove(file.as_path()).unwrap_or_default();
        // One that runs again replaces what it was.
        let again = leaves.len();
        for e in results.last_entries(file) {
            if !leaves.iter().take(again).any(|l| l.name == e.name && l.line == e.line) { leaves.push(Leaf::ended(e)) }
        }
        let mut sum = Sum::default();
        for leaf in &leaves { sum.add(leaf) }
        sum.time = whole_time(&leaves);
        let runs = results.still_runs(file);
        if folds.failed_only && !(sum.telling() || runs) { continue }
        let key = RowKey { file: file.clone(), name: None, line: 0 };
        let holds = if folds.failed_only { sum.telling() } else { !leaves.is_empty() };
        let open = holds.then(|| folds.set.get(&key).copied().unwrap_or(files.len() == 1));
        let (mark, note) = sum.mark(runs);
        let name = root.and_then(|r| file.strip_prefix(r).ok()).unwrap_or(file).display().to_string();
        out.push(Row { key, depth: 0, kind: RowKind::File, mark, note, name, time: sum.time, counts: sum.counts, open });
        if open == Some(true) {
            let placed = Placed::new(file, tests.get(file), &leaves);
            File { file, runs, folds, placed: &placed, leaves: &leaves }.below(None, &mut Vec::new(), &mut out);
        }
    }
    out
}

/// What a file's tests took. What a test with tests of its own took holds theirs.
fn whole_time(leaves: &[Leaf]) -> Option<f64> {
    let outer: HashSet<&str> = leaves.iter().filter(|l| l.extent == Extent::Outer).map(|l| l.name).collect();
    let held = |name: &str| !outer.is_empty() && name.char_indices().any(|(at, c)| !c.is_alphanumeric() && name.get(..at).is_some_and(|n| outer.contains(n)));
    let mut sum = Sum::default();
    for leaf in leaves.iter().filter(|l| !held(l.name)) { sum.took(leaf.time) }
    sum.time
}

/// One test of the run: over, or running now.
struct Leaf<'a> {
    name: &'a str,
    /// The parsed test that it is one of, where its own name says another.
    of: Option<&'a str>,
    /// 1-based.
    line: u32,
    /// `None`: it runs.
    outcome: Option<Outcome>,
    time: Option<f64>,
    extent: Extent,
}

impl<'a> Leaf<'a> {
    fn begun(name: &'a str, line: u32) -> Leaf<'a> {
        Leaf { name, of: None, line, outcome: None, time: None, extent: Extent::Test }
    }

    fn ended(e: &'a Entry) -> Leaf<'a> {
        let ran = e.extent != Extent::Package && !matches!(e.outcome, Outcome::Skipped | Outcome::Stopped);
        Leaf { name: &e.name, of: e.of.as_deref(), line: e.line, outcome: Some(e.outcome), time: ran.then_some(e.duration), extent: e.extent }
    }

    fn mark(&self) -> (Option<Mark>, &'static str) {
        match self.outcome {
            None => (Some(Mark::Running), ""),
            Some(Outcome::Stopped) => (None, "stopped"),
            Some(outcome) => (Some(Mark::Ended(outcome)), ""),
        }
    }
}

/// What the tests in a row add up to.
#[derive(Clone, Copy, Default)]
struct Sum {
    failed: bool,
    running: bool,
    skipped: bool,
    passed: bool,
    stopped: bool,
    time: Option<f64>,
    counts: Summary,
}

impl Sum {
    fn add(&mut self, leaf: &Leaf) {
        match leaf.outcome {
            None => self.running = true,
            Some(Outcome::Failed | Outcome::Error) => self.failed = true,
            Some(Outcome::Skipped) => self.skipped = true,
            Some(Outcome::Passed) => self.passed = true,
            Some(Outcome::Stopped) => self.stopped = true,
        }
        if let Some(outcome) = leaf.outcome && leaf.extent != Extent::Outer { self.counts.add(outcome) }
        self.took(leaf.time);
    }

    fn join(&mut self, other: Sum) {
        self.failed |= other.failed;
        self.running |= other.running;
        self.skipped |= other.skipped;
        self.passed |= other.passed;
        self.stopped |= other.stopped;
        self.counts.join(other.counts);
        self.took(other.time);
    }

    fn took(&mut self, time: Option<f64>) {
        if let Some(time) = time { self.time = Some(self.time.unwrap_or(0.0) + time) }
    }

    /// What Failed Only is about.
    fn telling(self) -> bool {
        self.failed || self.running
    }

    /// The mark of a file, group or test with these in it, while the command that runs them has not ended (`runs`): a failure
    /// shows at once, a pass only then.
    fn mark(self, runs: bool) -> (Option<Mark>, &'static str) {
        let mark = if self.failed { Mark::Ended(Outcome::Failed) }
            else if self.running || runs { Mark::Running }
            else if self.skipped { Mark::Ended(Outcome::Skipped) }
            else if self.passed { Mark::Ended(Outcome::Passed) }
            else { return (None, if self.stopped { "stopped" } else { "no result" }) };
        (Some(mark), "")
    }
}

/// A row's children: parsed tests, and results that no parsed test is.
#[derive(Clone, Copy)]
enum Below {
    Item(usize),
    Leaf(usize),
}

/// Where a file's results stand among its parsed tests.
struct Placed<'t> {
    tests: Option<&'t TabTests>,
    /// By parsed test: the results it has itself, and what is below it, by line.
    own: Vec<Vec<usize>>,
    below: Vec<Vec<Below>>,
    /// What is directly below the file.
    top: Vec<Below>,
}

impl<'t> Placed<'t> {
    fn new(file: &Path, tests: Option<&'t TabTests>, leaves: &[Leaf]) -> Placed<'t> {
        let count = tests.map_or(0, TabTests::len);
        let mut placed = Placed { tests, own: vec![vec![]; count], below: vec![vec![]; count], top: vec![] };
        let naming = naming(file);
        let (mut by_name, mut by_line): (HashMap<&str, Vec<usize>>, HashMap<u32, usize>) = Default::default();
        for t in tests.iter().flat_map(|t| t.iter()) {
            by_name.entry(t.item.name.as_str()).or_default().push(t.index);
            if !t.is_group() { by_line.insert(t.first_line as u32 + 1, t.index); }
        }
        for (at, leaf) in leaves.iter().enumerate() {
            let line = |i: usize| tests.and_then(|t| t.get(i)).map(|t| t.first_line as u32 + 1);
            // Of tests with one name each has the results on its line.
            let named = [Some(leaf.name), leaf.of].into_iter().flatten().find_map(|name| by_name.get(name));
            let named = named.and_then(|all| all.iter().copied().find(|&i| line(i) == Some(leaf.line)).or(all.first().copied()));
            let here = by_line.get(&leaf.line).copied();
            let own = if leaf.extent == Extent::Package { None } else { named.or(here.filter(|_| !naming.exact)) };
            if let Some(own) = own.and_then(|i| placed.own.get_mut(i)) { own.push(at); continue }
            let holder = tests.filter(|_| leaf.extent != Extent::Package).and_then(|tests| {
                let holds = |i: &usize| tests.get(*i).is_some_and(|t| (naming.within)(leaf.name, &t.item.name));
                let longest = |all: &mut dyn Iterator<Item = usize>| all.filter(holds).max_by_key(|&i| tests.get(i).map_or(0, |t| t.item.name.len()));
                // A title that is filled in when it runs may fit a neighbour's too: then the line says whose it is.
                match here.filter(holds) {
                    Some(own) => longest(&mut (own..tests.len()).filter(|&i| i == own || tests.get(i).is_some_and(|t| tests.holds(own, &t)))),
                    None => longest(&mut (0..tests.len())),
                }
            });
            match holder.and_then(|i| placed.below.get_mut(i)) {
                Some(below) => below.push(Below::Leaf(at)),
                None => placed.top.push(Below::Leaf(at)),
            }
        }
        // Parents come before their children.
        for i in (0..count).rev() {
            let used = placed.own.get(i).is_some_and(|o| !o.is_empty()) || placed.below.get(i).is_some_and(|b| !b.is_empty());
            if !used { continue }
            let parent = tests.and_then(|t| t.get(i)).and_then(|t| t.item.parent).map(|p| p as usize).filter(|&p| p < i);
            match parent.and_then(|p| placed.below.get_mut(p)) {
                Some(below) => below.push(Below::Item(i)),
                None => placed.top.push(Below::Item(i)),
            }
        }
        let line = |b: &Below| match *b {
            Below::Item(i) => tests.and_then(|t| t.get(i)).map_or(0, |t| t.first_line as u32 + 1),
            Below::Leaf(i) => leaves.get(i).filter(|l| l.extent != Extent::Package).map_or(0, |l| l.line),
        };
        // Tests of one line stay as they were written: they were found from the last to the first.
        let index = |b: &Below| match *b { Below::Item(i) => i, Below::Leaf(_) => 0 };
        for below in placed.below.iter_mut().chain([&mut placed.top]) { below.sort_by_key(|b| (line(b), index(b))) }
        placed
    }
}

/// The one of `tests`, which `file` had, that `entry` is a result of: itself, else the one that it is a case of.
pub(crate) fn test_of(file: &Path, tests: &TabTests, entry: &Entry) -> Option<usize> {
    let placed = Placed::new(file, Some(tests), &[Leaf::ended(entry)]);
    let holds = |below: &Vec<Below>| below.iter().any(|b| matches!(b, Below::Leaf(_)));
    placed.own.iter().position(|own| !own.is_empty()).or_else(|| placed.below.iter().position(holds))
}

/// One open file while its rows are made.
struct File<'a> {
    file: &'a Path,
    runs: bool,
    folds: &'a Folds,
    placed: &'a Placed<'a>,
    leaves: &'a [Leaf<'a>],
}

impl File<'_> {
    /// Adds what is below parsed test `of`, or below the file; `within` has that test and what it is in.
    fn below(&self, of: Option<usize>, within: &mut Vec<usize>, out: &mut Vec<Row>) -> Sum {
        let mut sum = Sum::default();
        let several = of.and_then(|i| self.placed.own.get(i)).filter(|own| own.len() > 1);
        for &leaf in several.into_iter().flatten() { sum.join(self.leaf(leaf, within, out)) }
        let all = of.map_or(Some(&self.placed.top), |i| self.placed.below.get(i));
        for below in all.into_iter().flatten() {
            sum.join(match *below {
                Below::Leaf(leaf) => self.leaf(leaf, within, out),
                Below::Item(item) => self.item(item, within, out),
            });
        }
        sum
    }

    fn leaf(&self, leaf: usize, within: &[usize], out: &mut Vec<Row>) -> Sum {
        let mut sum = Sum::default();
        let Some(leaf) = self.leaves.get(leaf) else { return sum };
        sum.add(leaf);
        if self.folds.failed_only && !sum.telling() { return sum }
        let (mark, note) = leaf.mark();
        let kind = if leaf.extent == Extent::Package { RowKind::Package } else { RowKind::Test };
        let name = self.own_name(leaf.name, within);
        out.push(Row { key: self.key(leaf.name, leaf.line), depth: within.len() as u16 + 1, kind, mark, note, name, time: leaf.time, counts: sum.counts, open: None });
        sum
    }

    fn item(&self, item: usize, within: &mut Vec<usize>, out: &mut Vec<Row>) -> Sum {
        let Some(test) = self.placed.tests.and_then(|t| t.get(item)) else { return Sum::default() };
        let one = self.placed.own.get(item).and_then(|own| if let [one] = own.as_slice() { Some(*one) } else { None });
        let bare = self.placed.below.get(item).is_none_or(Vec::is_empty);
        if let (Some(one), true) = (one, bare) { return self.leaf(one, within, out) }
        let (at, depth) = (out.len(), within.len() as u16 + 1);
        let key = self.key(&test.item.name, test.first_line as u32 + 1);
        let name = self.own_name(&test.item.name, within);
        let kind = if test.is_group() { RowKind::Group } else { RowKind::Test };
        out.push(Row { key, depth, kind, mark: None, note: "", name, time: None, counts: Summary::default(), open: None });
        within.push(item);
        let mut sum = self.below(Some(item), within, out);
        within.pop();
        let own = one.and_then(|i| self.leaves.get(i));
        if let Some(own) = own {
            let time = own.time.or(sum.time);
            sum.add(own);
            sum.time = time;
        }
        if self.folds.failed_only && !sum.telling() { out.truncate(at); return sum }
        let holds = out.len() > at + 1;
        let Some(row) = out.get_mut(at) else { return sum };
        // It has said itself how it ended.
        (row.mark, row.note) = sum.mark(self.runs && own.is_none_or(|own| own.outcome.is_none()));
        (row.time, row.counts) = (sum.time, sum.counts);
        let open = self.folds.set.get(&row.key).copied().unwrap_or(test.is_group() || sum.failed);
        row.open = holds.then_some(open);
        if !open { out.truncate(at + 1) }
        sum
    }

    fn key(&self, name: &str, line: u32) -> RowKey {
        RowKey { file: self.file.to_path_buf(), name: Some(name.to_owned()), line }
    }

    /// `name` without that of the innermost of `within` that begins it.
    fn own_name(&self, name: &str, within: &[usize]) -> String {
        let holds = naming(self.file).within;
        within.iter().rev().filter_map(|&i| self.placed.tests?.get(i)).find_map(|outer| {
            let rest = name.strip_prefix(outer.item.name.as_str()).filter(|_| holds(name, &outer.item.name))?;
            let apart: &[char] = match outer.item.style {
                // `describe "#total"` has the sign in its title.
                TestStyle::Spec => &[' '],
                TestStyle::Script | TestStyle::Dbt => &[' ', '›'],
                _ => &[' ', ':', '/', '.', '#'],
            };
            Some(rest.trim_start_matches(apart)).filter(|rest| !rest.is_empty())
        }).unwrap_or(name).to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_results::{Entry, Extent};
    use lenz_content::highlight::{Language, Want, parse_with};
    use std::sync::Arc;

    fn parsed(language: Language, text: &str) -> TabTests {
        let items = parse_with(language, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        TabTests::new(Arc::new(items), 1)
    }

    fn entry(name: &str, line: u32, outcome: Outcome) -> Entry {
        Entry { name: name.into(), of: None, line, outcome, message: None, difference: None, frames: vec![], duration: 0.001, run: 1, extent: Extent::Test, package: None }
    }

    /// A run of `file` alone that reported `entries`.
    fn ran(file: &str, entries: &[(&str, u32, Outcome)]) -> TestResults {
        let mut r = TestResults::default();
        r.start(1, vec![(file.into(), None)]);
        for (name, line, outcome) in entries { r.record(file.into(), entry(name, *line, *outcome)) }
        r
    }

    fn shown(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| format!("{}{} {}", "  ".repeat(r.depth.into()), r.mark.map_or(r.note.to_owned(), |m| m.glyph().to_string()), r.name)).collect()
    }

    fn list(results: &TestResults, tests: &[(&str, TabTests)], folds: &Folds) -> Vec<String> {
        let tests = tests.iter().map(|(file, t)| (PathBuf::from(file), t.clone())).collect();
        shown(&rows(results, &tests, Some(Path::new("/p")), folds))
    }

    use Outcome::{Error, Failed, Passed, Skipped, Stopped};

    const CART: &str = "RSpec.describe 'Cart' do\n  it 'starts empty' do\n  end\n  it 'adds both prices' do\n  end\n  context 'with a voucher' do\n    it 'takes it once' do\n    end\n    it 'refuses an old one' do\n    end\n  end\n  describe '#total' do\n    it 'is not run' do\n    end\n  end\nend\n";
    const SPEC: &str = "/p/spec/cart_spec.rb";
    const RESULTS: [(&str, u32, Outcome); 4] = [("Cart starts empty", 2, Passed), ("Cart adds both prices", 4, Failed), ("Cart with a voucher takes it once", 7, Failed), ("Cart with a voucher refuses an old one", 9, Skipped)];

    #[test]
    fn a_ruby_file_shows_its_groups_and_tests() {
        let mut r = ran(SPEC, &RESULTS);
        r.finish(1);
        let tests = [(SPEC, parsed(Language::Ruby, CART))];
        assert_eq!(list(&r, &tests, &Folds::default()), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✓ starts empty", "    ✗ adds both prices", "    ✗ with a voucher", "      ✗ takes it once", "      ○ refuses an old one"]);
        let all = rows(&r, &tests.into_iter().map(|(f, t)| (f.into(), t)).collect(), None, &Folds::default());
        assert_eq!(all[0].name, SPEC, "outside the folder a file has its whole path");
        assert_eq!(all.iter().map(|r| (r.kind, r.open)).collect::<Vec<_>>(), [(RowKind::File, Some(true)), (RowKind::Group, Some(true)), (RowKind::Test, None), (RowKind::Test, None), (RowKind::Group, Some(true)), (RowKind::Test, None), (RowKind::Test, None)]);
        // The time of a skipped test says nothing; a group's and the file's are their tests'.
        assert_eq!(all.iter().map(|r| r.time.map(shown_time).unwrap_or_default()).collect::<Vec<_>>(), ["3 ms", "3 ms", "1 ms", "1 ms", "1 ms", "1 ms", ""]);
        let voucher = RowKey { file: SPEC.into(), name: Some("Cart with a voucher".into()), line: 6 };
        assert_eq!(all[4].key, voucher);
        let folds = Folds { set: HashMap::from([(voucher, false)]), failed_only: false };
        let tests = [(SPEC, parsed(Language::Ruby, CART))];
        assert_eq!(list(&r, &tests, &folds)[4..], ["    ✗ with a voucher"]);
        let file = RowKey { file: SPEC.into(), name: None, line: 0 };
        assert_eq!(list(&r, &tests, &Folds { set: HashMap::from([(file, false)]), failed_only: false }), ["✗ spec/cart_spec.rb"]);
    }

    /// A `describe "#total"` keeps the sign that is part of its title.
    #[test]
    fn a_ruby_groups_own_sign_stays() {
        let mut r = ran(SPEC, &[("Cart#total is not run", 13, Passed)]);
        r.finish(1);
        assert_eq!(list(&r, &[(SPEC, parsed(Language::Ruby, CART))], &Folds::default())[1..], ["  ✓ Cart", "    ✓ #total", "      ✓ is not run"]);
    }

    #[test]
    fn go_subtests_stand_below_their_test() {
        let file = "/p/store/cart_test.go";
        let text = "package store\n\nfunc TestTotal(t *testing.T) {\n\tt.Run(\"two prices\", func(t *testing.T) {})\n\tfor _, c := range cases {\n\t\tt.Run(c.name, func(t *testing.T) {})\n\t}\n}\n\nfunc TestTax(t *testing.T) {}\n";
        let tests = [(file, parsed(Language::Go, text))];
        let mut r = ran(file, &[("TestTotal/two_prices", 3, Passed), ("TestTotal/three_prices", 3, Failed)]);
        assert_eq!(list(&r, &tests, &Folds::default()), ["✗ store/cart_test.go", "  ✗ TestTotal", "    ✗ three_prices", "    ✓ two_prices"]);
        r.record(file.into(), Entry { extent: Extent::Outer, duration: 5.0, ..entry("TestTotal", 3, Failed) });
        r.record(file.into(), entry("TestTax", 10, Passed));
        r.finish(1);
        let folds = Folds::default();
        assert_eq!(list(&r, &tests, &folds), ["✗ store/cart_test.go", "  ✗ TestTotal", "    ✗ three_prices", "    ✓ two_prices", "  ✓ TestTax"]);
        let all = rows(&r, &tests.into_iter().map(|(f, t)| (f.into(), t)).collect(), None, &folds);
        assert_eq!((all[0].time.map(shown_time), all[1].time.map(shown_time)), (Some("5.0 s".into()), Some("5.0 s".into())), "a test's own time holds its subtests'");
        // As much closed, and with every test directly below the file.
        let file = RowKey { file: file.into(), name: None, line: 0 };
        for open in [true, false] {
            let folds = Folds { set: HashMap::from([(file.clone(), open)]), failed_only: false };
            assert_eq!(rows(&r, &HashMap::new(), None, &folds)[0].time.map(shown_time), Some("5.0 s".into()));
        }
    }

    const PRICES: &str = "def test_add(n):\n    pass\n\nclass TestCart:\n    def test_total(self):\n        pass\n";

    #[test]
    fn cases_stand_below_their_test_and_are_closed_unless_one_failed() {
        let file = "/p/tests/test_cart.py";
        let tests = [(file, parsed(Language::Python, PRICES))];
        let mut r = ran(file, &[("test_add[1-2]", 1, Passed), ("test_add[2-2]", 1, Passed), ("TestCart::test_total", 5, Passed)]);
        assert_eq!(list(&r, &tests, &Folds::default()), ["● tests/test_cart.py", "  ● test_add", "  ● TestCart", "    ✓ test_total"], "pytest does not say that it is done with a test's cases");
        r.finish(1);
        assert_eq!(list(&r, &tests, &Folds::default())[1..], ["  ✓ test_add", "  ✓ TestCart", "    ✓ test_total"]);
        let mut r = ran(file, &[("test_add[1-2]", 1, Passed), ("test_add[2-2]", 1, Failed)]);
        r.finish(1);
        assert_eq!(list(&r, &tests, &Folds::default())[1..], ["  ✗ test_add", "    ✓ [1-2]", "    ✗ [2-2]"]);
    }

    #[test]
    fn a_loops_examples_stand_below_their_line() {
        let text = "RSpec.describe 'Api' do\n  [1, 2].each do |n|\n    it \"adds #{n}\" do\n    end\n  end\nend\n";
        let tests = [(SPEC, parsed(Language::Ruby, text))];
        let mut r = ran(SPEC, &[("Api adds 1", 3, Failed), ("Api adds 2", 3, Passed)]);
        r.finish(1);
        assert_eq!(list(&r, &tests, &Folds::default())[1..], ["  ✗ Api", "    ✗ adds #{n}", "      ✗ adds 1", "      ✓ adds 2"]);
        // One of them alone is that test.
        let mut r = ran(SPEC, &[("Api adds 1", 3, Failed)]);
        r.finish(1);
        assert_eq!(list(&r, &tests, &Folds::default())[1..], ["  ✗ Api", "    ✗ adds 1"]);
    }

    /// Two groups or tests of one name are two rows, each with its own results.
    #[test]
    fn two_tests_of_one_name_are_two_rows() {
        let text = "RSpec.describe 'Api' do\n  it 'works' do\n  end\n  it 'works' do\n  end\nend\n";
        let mut r = ran(SPEC, &[("Api works", 2, Failed), ("Api works", 4, Passed)]);
        r.finish(1);
        assert_eq!(list(&r, &[(SPEC, parsed(Language::Ruby, text))], &Folds::default())[1..], ["  ✗ Api", "    ✗ works", "    ✓ works"]);
    }

    /// Each language's reported names, below the file: without the names of what they are in.
    #[test]
    fn names_of_every_language_lose_their_parents() {
        type Case<'a> = (&'a str, Language, &'a str, &'a [(&'a str, u32)], &'a [&'a str]);
        let cases: &[Case] = &[
            ("/p/test/cart_test.rb", Language::Ruby, "class CartTest < Minitest::Test\n  def test_a\n  end\nend\n", &[("CartTest#test_a", 2)], &["  ✓ CartTest", "    ✓ test_a"]),
            ("/p/tests/test_cart.py", Language::Python, PRICES, &[("TestCart::test_total", 5), ("test_add", 1)], &["  ✓ test_add", "  ✓ TestCart", "    ✓ test_total"]),
            ("/p/src/test/java/CartTest.java", Language::Java, "class CartTest {\n  @Test void adds() {}\n  @Nested class Empty {\n    @Test void isFree() {}\n  }\n}\n", &[("CartTest.adds", 2), ("CartTest.Empty.isFree", 4)], &["  ✓ CartTest", "    ✓ adds", "    ✓ Empty", "      ✓ isFree"]),
            ("/p/src/cart.test.js", Language::JavaScript, "describe('Cart', () => {\n  test('adds', () => {});\n  test.each([1, 2])('price %i', (n) => {});\n});\n", &[("Cart › adds", 2), ("Cart › price 1", 3), ("Cart › price 2", 3)], &["  ✓ Cart", "    ✓ adds", "    ✓ price %i"]),
            ("/p/src/cart.rs", Language::Rust, "mod tests {\n    #[test]\n    fn adds() {}\n}\n", &[("tests::adds", 2)], &["  ✓ tests", "    ✓ adds"]),
            ("/p/cart_test.cpp", Language::Cpp, "#include <gtest/gtest.h>\nTEST(CartTest, Adds) {}\n", &[("CartTest.Adds", 2)], &["  ✓ CartTest.Adds"]),
            ("/p/test/cart.bats", Language::Bash, "@test \"adds two prices\" {\n  true\n}\n", &[("adds two prices", 1)], &["  ✓ adds two prices"]),
            ("/p/cart.blood", Language::Blood, "namespace shop.cart\n\ntest \"adds prices\" {\n  assert true\n}\n", &[("shop.cart.adds prices", 3)], &["  ✓ shop.cart.adds prices"]),
            ("/p/src/total.rt", Language::Rattle, "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n", &[("tests::adds", 3)], &["  ✓ tests", "    ✓ adds"]),
        ];
        for (file, language, text, results, expected) in cases {
            let mut r = ran(file, &results.iter().map(|(name, line)| (*name, *line, Passed)).collect::<Vec<_>>());
            r.finish(1);
            assert_eq!(list(&r, &[(file, parsed(*language, text))], &Folds::default())[1..], **expected, "{file}");
        }
    }

    #[test]
    fn a_result_no_parsed_test_holds_is_below_the_file() {
        let mut r = ran(SPEC, &[("Cart starts empty", 2, Passed), ("it_behaves_like a list", 40, Failed)]);
        r.finish(1);
        assert_eq!(list(&r, &[(SPEC, parsed(Language::Ruby, CART))], &Folds::default())[1..], ["  ✓ Cart", "    ✓ starts empty", "  ✗ it_behaves_like a list"]);
    }

    #[test]
    fn without_a_parse_full_names_are_below_the_file() {
        let mut r = ran(SPEC, &RESULTS);
        r.finish(1);
        assert_eq!(list(&r, &[], &Folds::default()), ["✗ spec/cart_spec.rb", "  ✓ Cart starts empty", "  ✗ Cart adds both prices", "  ✗ Cart with a voucher takes it once", "  ○ Cart with a voucher refuses an old one"]);
    }

    #[test]
    fn a_file_passes_only_when_its_command_ended_and_fails_at_once() {
        let tests = [(SPEC, parsed(Language::Ruby, CART))];
        let mut r = ran(SPEC, &RESULTS[..1]);
        r.begin(SPEC.into(), 4, "Cart adds both prices".into());
        assert_eq!(list(&r, &tests, &Folds::default()), ["● spec/cart_spec.rb", "  ● Cart", "    ✓ starts empty", "    ● adds both prices"]);
        r.end(Path::new(SPEC), "Cart adds both prices");
        r.record(SPEC.into(), entry("Cart adds both prices", 4, Failed));
        assert_eq!(list(&r, &tests, &Folds::default()), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✓ starts empty", "    ✗ adds both prices"]);
        let mut r = ran(SPEC, &[("Cart starts empty", 2, Passed), ("Cart with a voucher refuses an old one", 9, Skipped)]);
        r.finish(1);
        assert_eq!(list(&r, &tests, &Folds::default())[..2], ["○ spec/cart_spec.rb", "  ○ Cart"], "as the margin has it");
    }

    #[test]
    fn files_without_a_result_say_so_and_count_for_nothing() {
        let mut r = TestResults::default();
        r.start(1, ["/p/spec/tax_spec.rb", SPEC, "/p/spec/a/b_spec.rb"].map(|f| (f.into(), None)).to_vec());
        assert_eq!(list(&r, &[], &Folds::default()), ["● spec/a/b_spec.rb", "● spec/cart_spec.rb", "● spec/tax_spec.rb"], "all are there from the start, by path");
        r.record(SPEC.into(), entry("Cart starts empty", 2, Stopped));
        r.record("/p/spec/tax_spec.rb".into(), entry("Tax is paid", 2, Passed));
        r.finish(1);
        let all = rows(&r, &HashMap::new(), Some(Path::new("/p")), &Folds::default());
        assert_eq!(shown(&all), ["no result spec/a/b_spec.rb", "stopped spec/cart_spec.rb", "✓ spec/tax_spec.rb"]);
        assert_eq!(all.iter().map(|r| (r.open, r.time.is_some())).collect::<Vec<_>>(), [(None, false), (Some(false), false), (Some(false), true)]);
    }

    #[test]
    fn a_package_that_does_not_compile_is_one_row() {
        let file = "/p/store/cart.go";
        let mut r = TestResults::default();
        r.start(1, vec![("/p/store/cart_test.go".into(), None)]);
        r.record(file.into(), Entry { extent: Extent::Package, ..entry("store: does not compile", 3, Error) });
        assert_eq!(list(&r, &[], &Folds { set: HashMap::from([(RowKey { file: file.into(), name: None, line: 0 }, true)]), failed_only: false }), ["✗ store/cart.go", "  ✗ store: does not compile", "● store/cart_test.go"]);
        r.finish(1);
        let all = rows(&r, &HashMap::new(), None, &Folds { set: HashMap::from([(RowKey { file: file.into(), name: None, line: 0 }, true)]), failed_only: false });
        assert_eq!((all[1].kind, all[1].time, all[2].note), (RowKind::Package, None, "no result"));
    }

    #[test]
    fn failed_only_keeps_failed_and_running_rows() {
        let tests = [(SPEC, parsed(Language::Ruby, CART))];
        let folds = Folds { failed_only: true, ..Folds::default() };
        let mut r = ran(SPEC, &RESULTS);
        r.finish(1);
        assert_eq!(list(&r, &tests, &folds), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✗ adds both prices", "    ✗ with a voucher", "      ✗ takes it once"]);
        let mut r = ran(SPEC, &RESULTS[..1]);
        assert_eq!(list(&r, &tests, &folds), ["● spec/cart_spec.rb"]);
        r.begin(SPEC.into(), 7, "Cart with a voucher takes it once".into());
        assert_eq!(list(&r, &tests, &folds), ["● spec/cart_spec.rb", "  ● Cart", "    ● with a voucher", "      ● takes it once"]);
        r.end(Path::new(SPEC), "Cart with a voucher takes it once");
        r.finish(1);
        assert_eq!(list(&r, &tests, &folds), [""; 0]);
    }

    #[test]
    fn times_read_as_people_write_them() {
        let said = [0.0004, 0.012, 0.9996, 3.21, 59.97, 65.0, 3605.0].map(shown_time);
        assert_eq!(said, ["0 ms", "12 ms", "1.0 s", "3.2 s", "1 min 0 s", "1 min 5 s", "60 min 5 s"]);
    }
}
