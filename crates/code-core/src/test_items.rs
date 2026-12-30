//! A tab's tests, for run controls: the items one parse found (shared, names included) and the lines each spans
//! in the tab's current text. Edits move the lines without a parse, and a draft that does not parse keeps the last
//! list, so controls neither vanish nor drift while typing.

use crate::run_config::{GROUPS, Kind, ruby::MINITEST};
use crate::test_run::Selector;
use lenz_content::highlight::{Language, TestItem, TestItems, TestKind, TestStyle, Want, detect, parse_with};
use std::path::Path;
use std::sync::Arc;

/// The framework of a test written in `style` in project-relative file `rel`. For a language with several that run the same
/// tests it stands for all of them, until [`crate::run_config::runner`] says which.
pub fn framework(style: TestStyle, rel: &str) -> Option<Kind> {
    GROUPS.iter().find_map(|g| (g.test)(style, rel))
}

/// The framework of project-relative `rel` by its name and place alone, when that names a Ruby test file: `_spec.rb`
/// as [`framework`] places spec syntax, `_test.rb` and `test_*.rb` Minitest. Helpers (`spec_helper.rb`,
/// `test_helper.rb`) and other files are not tests: `None`.
pub fn ruby_test_file(rel: &str) -> Option<Kind> {
    let name = rel.rsplit_once('/').map_or(rel, |(_, n)| n);
    let stem = name.strip_suffix(".rb")?;
    if stem.ends_with("_spec") { return framework(TestStyle::Spec, rel); }
    (stem.ends_with("_test") || (stem.starts_with("test_") && stem != "test_helper")).then_some(&MINITEST)
}

/// What plain Minitest filters `test` by.
pub(crate) fn minitest_selector(tests: &TabTests, test: &Test<'_>) -> Option<Selector> {
    // A spec block's name less its parent's: the reporter's names join them with spaces.
    let own = |t: &Test<'_>| -> String {
        let parent = t.item.parent.and_then(|p| tests.get(p as usize));
        parent.map_or(t.item.name.as_str(), |p| t.item.name.strip_prefix(p.item.name.as_str()).unwrap_or(&t.item.name).trim_start()).to_owned()
    };
    match (test.item.style, test.is_group()) {
        (TestStyle::Unit, false) => test.item.method.clone().map(Selector::Method),
        (TestStyle::Unit, true) => Some(Selector::Class(test.item.name.clone())),
        (TestStyle::Spec, false) => Some(Selector::Example(own(test))),
        (TestStyle::Spec, true) => {
            // Nested `describe`s name nested classes: `Calc::Adding`.
            let mut names = vec![];
            let mut at = Some(*test);
            while let Some(t) = at {
                names.push(own(&t));
                at = t.item.parent.and_then(|p| tests.get(p as usize));
            }
            names.reverse();
            Some(Selector::Class(names.join("::")))
        }
        _ => None,
    }
}

/// The tests of the file at `path` as it is on disk; `None` where its language has none, or it cannot be read.
pub(crate) fn read(path: &Path) -> Option<TabTests> {
    let text = crate::run_config::blood::text(path);
    if matches!(detect(path, ""), Some(Language::Sql | Language::Yaml)) { return crate::dbt::items::of_file(path, None, || text).filter(|t| !t.items.is_empty()).map(|t| TabTests::new(Arc::new(t), 1)); }
    let found = parse_with(detect(path, "")?, text.into(), Want { tests: true, ..Want::default() }, || true)?.tests.or_else(|| crate::dbt::items::of_file(path, None, String::new))?;
    (!found.items.is_empty()).then(|| TabTests::new(Arc::new(found), 1))
}

/// The tests of one tab's text.
#[derive(Debug, Clone)]
pub struct TabTests {
    items: Arc<TestItems>,
    /// Each item's first and last line in the text of `version`, in item order (never decreasing by first line).
    lines: Arc<[(u32, u32)]>,
    /// The document version the lines are for.
    version: u64,
    /// The version that was parsed.
    parsed: u64,
}

/// One test as the tab shows it now.
#[derive(Debug, Clone, Copy)]
pub struct Test<'a> {
    pub item: &'a TestItem,
    /// Its position in [`TabTests`], stable until the next parse replaces the list.
    pub index: usize,
    pub first_line: usize,
    pub last_line: usize,
}

impl Test<'_> {
    pub fn is_group(&self) -> bool {
        self.item.kind == TestKind::Group
    }
}

impl TabTests {
    pub(crate) fn new(items: Arc<TestItems>, version: u64) -> Self {
        let lines = items.items.iter().map(|t| (t.first_line, t.last_line)).collect();
        TabTests { items, lines, version, parsed: version }
    }

    /// The list for a new parse of `version`: the parse's own, unless the text does not parse and an earlier list
    /// (already moved to this version by edits) exists.
    pub(crate) fn parsed(previous: Option<&TabTests>, items: Arc<TestItems>, version: u64) -> TabTests {
        match previous {
            Some(kept) if items.syntax_errors && kept.version == version && !kept.items.items.is_empty() => kept.clone(),
            _ => TabTests::new(items, version),
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// The line of the first module of tests in the text of `version`, with tests or without. The outer `None`: the parse at
    /// hand does not tell.
    pub(crate) fn module(&self, version: u64) -> Option<Option<usize>> {
        let known = self.parsed == version && !self.items.syntax_errors && (!self.items.limited || self.items.module.is_some());
        known.then(|| self.items.module.map(|line| line as usize))
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Not every test is listed (too many, or the parse hit its time limit).
    pub fn limited(&self) -> bool {
        self.items.limited
    }

    pub fn get(&self, index: usize) -> Option<Test<'_>> {
        let item = self.items.items.get(index)?;
        let &(first, last) = self.lines.get(index)?;
        Some(Test { item, index, first_line: first as usize, last_line: last as usize })
    }

    pub fn iter(&self) -> impl Iterator<Item = Test<'_>> {
        (0..self.len()).filter_map(|i| self.get(i))
    }

    /// The tests whose run control sits on lines `rows` (a viewport), outermost first on each line.
    pub fn starting_in(&self, rows: std::ops::Range<usize>) -> impl Iterator<Item = Test<'_>> {
        let from = self.lines.partition_point(|&(first, _)| (first as usize) < rows.start);
        (from..self.len()).map_while(move |i| self.get(i).filter(|t| t.first_line < rows.end))
    }

    /// Whether `test` is inside the group at `group` (at any depth).
    pub fn holds(&self, group: usize, test: &Test<'_>) -> bool {
        let mut parent = test.item.parent;
        // Parents come before their children, so the walk ends; the bound guards a malformed list.
        for _ in 0..self.len() {
            match parent {
                Some(p) if p as usize == group => return true,
                Some(p) => parent = self.items.items.get(p as usize).and_then(|t| t.parent),
                None => return false,
            }
        }
        false
    }

    /// The outermost test whose run control is on `line`.
    pub fn starting(&self, line: usize) -> Option<Test<'_>> {
        self.starting_in(line..line + 1).next()
    }

    /// The innermost test spanning `line`: what Run Test at Caret runs.
    pub fn at(&self, line: usize) -> Option<Test<'_>> {
        let end = self.lines.partition_point(|&(first, _)| first as usize <= line);
        (0..end).rev().find(|&i| self.lines.get(i).is_some_and(|&(_, last)| last as usize >= line)).and_then(|i| self.get(i))
    }

    /// The same tests after an edit from `previous` to `next`: each line moves with its text (`moved` maps a byte of
    /// `previous` to `next`); a test whose lines were deleted collapses onto the edit's line.
    pub(crate) fn edited(&self, previous: &crate::text::TextSnapshot, next: &crate::text::TextSnapshot, moved: impl Fn(usize) -> usize) -> TabTests {
        let line = |old: u32, end: bool| {
            let range = previous.reader_line_range(old as usize);
            let byte = if end { range.end } else { range.start };
            next.line_of(moved(byte)) as u32
        };
        let lines: Arc<[(u32, u32)]> = self.lines.iter().map(|&(first, last)| {
            let first = line(first, false);
            (first, line(last, true).max(first))
        }).collect();
        TabTests { items: self.items.clone(), lines, version: next.key().version, parsed: self.parsed }
    }
}

/// A test's name for status text and terminal titles: its own description, or the file for a whole-file run.
pub fn short_name(test: &Test<'_>) -> String {
    let name = &test.item.name;
    match (test.item.style, &test.item.method) {
        (TestStyle::Unit, Some(method)) => method.clone(),
        _ => name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_config::{go::GO_TEST, java::JUNIT, javascript::VITEST, python::PYTEST, ruby::RSPEC, rust::CARGO_TEST};
    use lenz_content::highlight::Language;

    fn parsed(src: &str, version: u64) -> TabTests {
        let items = parse_with(Language::Ruby, src.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        TabTests::new(Arc::new(items), version)
    }

    #[test]
    fn a_file_is_read_as_it_is_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| { std::fs::write(d.path().join(name), text).unwrap(); d.path().join(name) };
        let tests = read(&file("a_spec.rb", "describe 'A' do\n  it 'b' do\n  end\nend\n")).unwrap();
        assert_eq!(tests.iter().map(|t| (t.item.name.as_str(), t.first_line)).collect::<Vec<_>>(), [("A", 0), ("A b", 1)]);
        assert!(read(&file("a.rb", "class A\nend\n")).is_none() && read(&file("a.txt", "describe 'A' do")).is_none() && read(&d.path().join("gone_spec.rb")).is_none());
    }

    #[test]
    fn frameworks_follow_style_and_place() {
        assert_eq!(framework(TestStyle::Unit, "test/models/post_test.rb"), Some(&MINITEST));
        assert_eq!(framework(TestStyle::Spec, "spec/models/post_spec.rb"), Some(&RSPEC));
        assert_eq!(framework(TestStyle::Spec, "test/models/post_test.rb"), Some(&MINITEST), "Minitest's spec syntax");
        assert_eq!(framework(TestStyle::Spec, "gems/a/test/calc_test.rb"), Some(&MINITEST));
        assert_eq!(framework(TestStyle::Spec, "lib/thing.rb"), Some(&RSPEC));
        assert_eq!(framework(TestStyle::Go, "test/store_test.go"), Some(&GO_TEST));
        assert_eq!(framework(TestStyle::Python, "test/test_store.py"), Some(&PYTEST));
        assert_eq!(framework(TestStyle::Java, "src/test/java/StoreTest.java"), Some(&JUNIT));
        assert_eq!(framework(TestStyle::Script, "web/a.test.ts"), Some(&VITEST));
        assert_eq!(framework(TestStyle::Rust, "src/lib.rs"), Some(&CARGO_TEST));
        assert_eq!(framework(TestStyle::Bats, "test/store.bats"), Some(&crate::run_config::shell::BATS));
    }

    #[test]
    fn test_files_are_known_by_name_and_helpers_are_not_tests() {
        assert_eq!(ruby_test_file("spec/models/post_spec.rb"), Some(&RSPEC));
        assert_eq!(ruby_test_file("test/models/post_spec.rb"), Some(&MINITEST), "spec syntax in a test folder");
        assert_eq!(ruby_test_file("test/models/post_test.rb"), Some(&MINITEST));
        assert_eq!(ruby_test_file("test/test_post.rb"), Some(&MINITEST));
        for not_a_test in ["test/test_helper.rb", "spec/spec_helper.rb", "spec/rails_helper.rb", "app/models/post.rb", "spec/post_spec.txt"] {
            assert_eq!(ruby_test_file(not_a_test), None, "{not_a_test}");
        }
    }

    #[test]
    fn lookups_use_the_current_lines() {
        let t = parsed("describe 'a' do\n  it 'b' do\n    x\n  end\n\n  it 'c' do; end\nend\n", 1);
        assert_eq!(t.starting(0).map(|t| t.item.name.as_str()), Some("a"));
        assert_eq!(t.at(2).map(|t| t.item.name.as_str()), Some("a b"));
        assert_eq!(t.starting(1).map(|t| t.item.name.as_str()), Some("a b"));
        assert!(t.starting(2).is_none());
        assert_eq!(t.at(4).map(|t| t.item.name.as_str()), Some("a"));
        assert_eq!(t.at(5).map(|t| t.item.name.as_str()), Some("a c"));
        assert_eq!(t.starting_in(1..6).map(|t| t.first_line).collect::<Vec<_>>(), [1, 5]);
        assert!(t.at(9).is_none());
    }

    #[test]
    fn a_draft_that_does_not_parse_keeps_the_previous_list() {
        let good = parsed("describe 'a' do\n  it 'b' do; end\n  it 'c' do; end\nend\n", 2);
        let broken = parse_with(Language::Ruby, "describe 'a' do\n  it 'b' do\n  it 'c' do; end\nend\n".into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).unwrap();
        assert!(broken.syntax_errors);
        let kept = TabTests::parsed(Some(&good), Arc::new(broken.clone()), 2);
        assert_eq!(kept.len(), 3);
        let fresh = TabTests::parsed(Some(&good), Arc::new(broken), 3);
        assert_ne!(fresh.len(), 3, "an earlier list for another version is not kept");
    }
}
