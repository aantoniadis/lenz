//! Python tests found in a parse's tree, for the editor's run controls: the functions and classes that pytest collects by its
//! own rules, named as it writes them after their file (`TestCart::test_total`).

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// Statements whose own statements belong to the file or class they are in.
const INSIDE: &[&str] = &["block", "if_statement", "elif_clause", "else_clause", "try_statement", "except_clause", "finally_clause", "with_statement"];

/// What statements are in.
#[derive(Clone, Copy)]
struct Scope {
    /// The test class, by its place in the list.
    class: Option<u32>,
    /// That class is unittest's, in which no class holds tests.
    unittest: bool,
}

/// The tests in `tree`, a parse of Python `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let root = tree.root_node();
    let mut out = TestItems { syntax_errors: root.has_error(), ..TestItems::default() };
    let mut visited = 0usize;
    let mut stack = vec![(root, Scope { class: None, unittest: false })];
    while let Some((node, scope)) = stack.pop() {
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
        // What to look in next: a class's body, or the statements of one that only holds them.
        let inside = match node.kind() {
            "decorated_definition" => {
                if !is_fixture(node, text) { stack.extend(node.child_by_field_name("definition").map(|d| (d, scope))) }
                continue;
            }
            "function_definition" => {
                if let Some(own) = name(node, text).filter(|n| n.starts_with("test")) { push(&mut out, node, own, TestKind::Example, scope.class); }
                None
            }
            "class_definition" => test_class(node, scope, text).and_then(|(own, unittest)| {
                let class = push(&mut out, node, own, TestKind::Group, scope.class)?;
                Some((node.child_by_field_name("body")?, Scope { class: Some(class), unittest }))
            }),
            kind => (kind == "module" || INSIDE.contains(&kind)).then_some((node, scope)),
        };
        if out.limited { break }
        let Some((body, scope)) = inside else { continue };
        let n = stack.len();
        let mut cursor = body.walk();
        stack.extend(body.named_children(&mut cursor).map(|c| (c, scope)));
        if let Some(added) = stack.get_mut(n..) { added.reverse() }
    }
    debug_assert!(out.items.windows(2).all(|w| w[0].first_line <= w[1].first_line));
    out.items.shrink_to_fit();
    Some(out)
}

fn name<'s>(node: Node, text: &'s str) -> Option<&'s str> {
    text.get(node.child_by_field_name("name")?.byte_range())
}

/// Lists the test or class at `node` and returns its place in the list; `None` when the list is full or its name too long.
fn push(out: &mut TestItems, node: Node, own: &str, kind: TestKind, parent: Option<u32>) -> Option<u32> {
    if out.items.len() >= MAX_ITEMS { out.limited = true; return None }
    let name = match parent.and_then(|p| out.items.get(p as usize)) { Some(class) => format!("{}::{own}", class.name), None => own.to_owned() };
    // A name cut short is none that pytest knows.
    if name.len() > MAX_NAME { return None }
    let (first_line, last_line) = super::lines_of(node);
    out.items.push(TestItem { style: TestStyle::Python, kind, first_line, last_line, name, method: None, parent });
    Some(out.items.len() as u32 - 1)
}

/// Whether the function `node` decorates is a fixture: pytest runs none as a test, whatever its name.
fn is_fixture(node: Node, text: &str) -> bool {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).filter(|n| n.kind() == "decorator").any(|n| {
        let called = text.get(n.byte_range()).unwrap_or_default().trim_start_matches('@').split('(').next().unwrap_or_default();
        called.rsplit('.').next().is_some_and(|name| name.trim() == "fixture")
    })
}

/// The name of the class `node` when pytest looks for tests in it, and whether it does so as unittest's.
fn test_class<'s>(node: Node, scope: Scope, text: &'s str) -> Option<(&'s str, bool)> {
    if scope.unittest { return None }
    let own = name(node, text)?;
    if let Some(bases) = node.child_by_field_name("superclasses") {
        let mut cursor = bases.walk();
        let unittest = |b: Node| matches!(b.kind(), "identifier" | "attribute") && text.get(b.byte_range()).is_some_and(|base| base.ends_with("TestCase"));
        if bases.named_children(&mut cursor).any(unittest) { return Some((own, true)) }
    }
    if !own.starts_with("Test") { return None }
    // One that is made with arguments is no test class.
    let body = node.child_by_field_name("body")?;
    let mut cursor = body.walk();
    let made = body.named_children(&mut cursor).any(|n| n.kind() == "function_definition" && matches!(name(n, text), Some("__init__" | "__new__")));
    (!made).then_some((own, false))
}

#[cfg(test)]
mod tests {
    use super::super::{Language, Want, parse_with};
    use super::*;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Python, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// `(name, whether it is a class, first line, last line, parent)` of each item.
    fn rows(items: &TestItems) -> Vec<(&str, bool, u32, u32, Option<u32>)> {
        assert!(items.items.iter().all(|t| t.style == TestStyle::Python && t.method.is_none()));
        items.items.iter().map(|t| (t.name.as_str(), t.kind == TestKind::Group, t.first_line, t.last_line, t.parent)).collect()
    }

    #[test]
    fn python_tests_are_found_with_their_classes() {
        let src = "\
import pytest
def helper(): pass
def test_total():
    def test_inner(): pass
    assert total([1]) == 1
async def test_async(): pass
@pytest.mark.parametrize(\"n\", [1, 2])
@skip
def test_prices(n):
    pass
@pytest.fixture(scope=\"module\")
def test_client(): pass
class TestCart:
    @pytest.fixture
    def cart(self): pass
    def test_total(self): pass
    @staticmethod
    def test_static(): pass
    class TestInner:
        def test_deep(self): pass
    class Other:
        def test_not(self): pass
class OldCart(unittest.TestCase):
    def setUp(self): pass
    def testOld(self): pass
    class TestNot:
        def test_not(self): pass
class CartTest(Mixin, TestCase, metaclass=Meta):
    def test_x(self): pass
class Testing:
    def __init__(self, cart): pass
    def test_not(self): pass
class Cart:
    def test_not(self): pass
if sys.platform != \"win32\":
    def test_unix(): pass
else:
    class TestWindows:
        def test_y(self): pass
";
        let items = find_in(src);
        assert_eq!(rows(&items), [
            ("test_total", false, 2, 4, None),
            ("test_async", false, 5, 5, None),
            ("test_prices", false, 8, 9, None),
            ("TestCart", true, 12, 21, None),
            ("TestCart::test_total", false, 15, 15, Some(3)),
            ("TestCart::test_static", false, 17, 17, Some(3)),
            ("TestCart::TestInner", true, 18, 19, Some(3)),
            ("TestCart::TestInner::test_deep", false, 19, 19, Some(6)),
            ("OldCart", true, 22, 26, None),
            ("OldCart::testOld", false, 24, 24, Some(8)),
            ("CartTest", true, 27, 28, None),
            ("CartTest::test_x", false, 28, 28, Some(10)),
            ("test_unix", false, 35, 35, None),
            ("TestWindows", true, 37, 38, None),
            ("TestWindows::test_y", false, 38, 38, Some(13)),
        ]);
        assert!(!items.limited && !items.syntax_errors);
    }

    #[test]
    fn a_file_of_too_many_python_tests_or_too_long_names_is_cut() {
        let many: String = (0..MAX_ITEMS + 1).map(|i| format!("def test_{i}(): pass\n")).collect();
        let items = find_in(&many);
        assert_eq!((items.items.len(), items.limited), (MAX_ITEMS, true));
        // A name Lenz would cut is none that pytest finds.
        let long = "x".repeat(MAX_NAME);
        assert_eq!(rows(&find_in(&format!("class Test{long}:\n    def test_a(self): pass\ndef test_b(): pass\ndef test_{long}(): pass\n"))), [("test_b", false, 2, 2, None)]);
        // A test the editor is still writing keeps those before it.
        let items = find_in("def test_a(): pass\n\ndef test_b(:\n");
        assert!(items.syntax_errors && items.items[0].name == "test_a");
    }
}
