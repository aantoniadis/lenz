//! Java tests found in a parse's tree, for the editor's run controls: the methods that JUnit 3 to 5 and TestNG run, and the
//! classes that hold them, named from the file's own class (`CartTest.Empty.costsNothing`).

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// The annotations that make a method a test.
pub(super) const TESTS: &[&str] = &["Test", "ParameterizedTest", "RepeatedTest", "TestFactory", "TestTemplate"];

/// How a class says which of its methods are tests.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// Each by its annotation.
    Annotated,
    /// TestNG's `@Test` on the class: every public method.
    Public,
    /// JUnit 3's `TestCase`: those named `test…`.
    Named,
}

/// The tests in `tree`, a parse of Java `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let root = tree.root_node();
    let mut out = TestItems { syntax_errors: root.has_error(), ..TestItems::default() };
    let mut visited = 0usize;
    // Each with the class it is in, by its place in the list, and that class's rule.
    let mut stack = vec![(root, None::<u32>, Rule::Annotated)];
    while let Some((node, class, rule)) = stack.pop() {
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
        let inside = match node.kind() {
            "program" | "enum_body_declarations" => Some((node, class, rule)),
            "method_declaration" => {
                if class.is_some() && is_test(node, rule, text) { push(&mut out, node, text, TestKind::Example, class); }
                None
            }
            // An enum holds no tests itself, but a class in it may.
            "class_declaration" | "record_declaration" | "enum_declaration" => test_class(node, class.is_some(), text).and_then(|rule| {
                let class = push(&mut out, node, text, TestKind::Group, class)?;
                let body = node.child_by_field_name("body")?;
                Some((body, Some(class), rule))
            }),
            _ => None,
        };
        if out.limited { break }
        let Some((body, class, rule)) = inside else { continue };
        let n = stack.len();
        let mut cursor = body.walk();
        stack.extend(body.named_children(&mut cursor).map(|c| (c, class, rule)));
        if let Some(added) = stack.get_mut(n..) { added.reverse() }
    }
    keep_those_with_tests(&mut out);
    debug_assert!(out.items.windows(2).all(|w| w[0].first_line <= w[1].first_line));
    out.items.shrink_to_fit();
    Some(out)
}

fn push(out: &mut TestItems, node: Node, text: &str, kind: TestKind, parent: Option<u32>) -> Option<u32> {
    let place = node.child_by_field_name("name")?;
    add(out, place, node, text.get(place.byte_range())?, kind, parent)
}

/// Lists the method or class at `node`, whose name `own` stands at `place`, and returns its place in the list; `None` when the
/// list is full or its name too long.
pub(super) fn add(out: &mut TestItems, place: Node, node: Node, own: &str, kind: TestKind, parent: Option<u32>) -> Option<u32> {
    if out.items.len() >= MAX_ITEMS { out.limited = true; return None }
    let name = match parent.and_then(|p| out.items.get(p as usize)) { Some(class) => format!("{}.{own}", class.name), None => own.to_owned() };
    // A name cut short is none that a build tool knows.
    if name.len() > MAX_NAME { return None }
    // The control goes beside the name: the annotations stand above it.
    out.items.push(TestItem { style: TestStyle::Java, kind, first_line: place.start_position().row as u32, last_line: super::lines_of(node).1, name, method: None, parent });
    Some(out.items.len() as u32 - 1)
}

/// Leaves out the classes that hold no test, themselves or in a class inside.
pub(super) fn keep_those_with_tests(out: &mut TestItems) {
    let mut keep = vec![false; out.items.len()];
    for (i, item) in out.items.iter().enumerate().rev() {
        let holds = item.kind == TestKind::Example || keep.get(i).copied().unwrap_or_default();
        if !holds { continue }
        // A parent stands before what it holds.
        for i in [Some(i), item.parent.map(|p| p as usize)].into_iter().flatten() { if let Some(k) = keep.get_mut(i) { *k = true } }
    }
    // Where each stands once the others are out.
    let moved: Vec<u32> = keep.iter().scan(0u32, |n, &kept| { let place = *n; *n += u32::from(kept); Some(place) }).collect();
    let mut kept = keep.into_iter();
    out.items.retain(|_| kept.next().unwrap_or_default());
    for item in &mut out.items { item.parent = item.parent.and_then(|p| moved.get(p as usize).copied()) }
}

/// What stands before a declaration: its words (`public static`), and its annotations by the last part of their names.
fn modifiers<'s>(node: Node, text: &'s str) -> (Vec<&'s str>, Vec<&'s str>) {
    let mut cursor = node.walk();
    let Some(list) = node.children(&mut cursor).find(|n| n.kind() == "modifiers") else { return Default::default() };
    let mut cursor = list.walk();
    let (mut words, mut annotations) = (Vec::new(), Vec::new());
    for n in list.children(&mut cursor) {
        match n.kind() {
            "annotation" | "marker_annotation" => {
                let name = n.child_by_field_name("name").and_then(|n| text.get(n.byte_range())).unwrap_or_default();
                annotations.push(name.rsplit('.').next().unwrap_or(name).trim());
            }
            word => words.extend(["public", "static", "abstract", "private"].into_iter().find(|w| *w == word)),
        }
    }
    (words, annotations)
}

fn is_test(node: Node, rule: Rule, text: &str) -> bool {
    let (words, annotations) = modifiers(node, text);
    if words.contains(&"abstract") { return false }
    if annotations.iter().any(|a| TESTS.contains(a)) { return true }
    let nothing = node.child_by_field_name("type").is_some_and(|t| t.kind() == "void_type");
    match rule {
        Rule::Annotated => false,
        // `@BeforeMethod` and its like prepare a test.
        Rule::Public => nothing && words.contains(&"public") && !words.contains(&"static") && annotations.is_empty(),
        Rule::Named => nothing && words.contains(&"public") && node.child_by_field_name("name").and_then(|n| text.get(n.byte_range())).is_some_and(|n| n.starts_with("test")),
    }
}

/// How the class `node` names its tests, when a runner looks for them in it; `within`: it stands in another one.
fn test_class(node: Node, within: bool, text: &str) -> Option<Rule> {
    let (words, annotations) = modifiers(node, text);
    if words.contains(&"abstract") || words.contains(&"private") { return None }
    // A runner makes no object of a class that needs the one around it, unless it is told to.
    if within && node.kind() == "class_declaration" && !words.contains(&"static") && !annotations.contains(&"Nested") { return None }
    if annotations.contains(&"Test") { return Some(Rule::Public) }
    let base = node.child_by_field_name("superclass").and_then(|s| text.get(s.byte_range())).unwrap_or_default();
    Some(if base.ends_with("TestCase") { Rule::Named } else { Rule::Annotated })
}

#[cfg(test)]
mod tests {
    use super::super::{Language, Want, parse_with};
    use super::*;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Java, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// `(name, whether it is a class, first line, last line, parent)` of each item.
    fn rows(items: &TestItems) -> Vec<(&str, bool, u32, u32, Option<u32>)> {
        assert!(items.items.iter().all(|t| t.style == TestStyle::Java && t.method.is_none()));
        items.items.iter().map(|t| (t.name.as_str(), t.kind == TestKind::Group, t.first_line, t.last_line, t.parent)).collect()
    }

    #[test]
    fn java_tests_are_found_with_their_classes() {
        let src = "\
package shop;

@DisplayName(\"A cart\")
@ExtendWith(Mocks.class)
class CartTest {
    @BeforeEach void setUp() {}
    // @Test void commented() {}
    @Test
    @DisplayName(\"adds\")
    void addsPrices() {
    }
    @org.junit.jupiter.api.Test void named() {}
    @ParameterizedTest @ValueSource(ints = {1, 2}) void positive(int n) {}
    @RepeatedTest(3) void again() {}
    @TestFactory Stream<DynamicTest> made() { return null; }
    void helper() { class Local { @Test void not() {} } }
    @TestConfiguration static class Beans { @Bean Cart cart() { return null; } }
    @Nested
    class Empty {
        @Nested class Deep { @Test void costsNothing() {} }
    }
    class Inner { @Test void not() {} }
    static class Alone { @Test void runs() {} }
    enum Kind { A; void x() {} static class InEnum { @Test void too() {} } }
    record Row(int n) { @Test void row() {} }
}
abstract class Base { @Test void inherited() {} }
interface Contract { @Test default void kept() {} }
class Cart { void test() {} }
class OldTest extends junit.framework.TestCase { public void testOld() {} public void helps() {} void testHidden() {} }
@Test
public class NgTest {
    @BeforeMethod public void before() {}
    public void covers() {}
    void hidden() {}
    @Test(groups = \"slow\") void slow() {}
}
";
        let items = find_in(src);
        assert_eq!(rows(&items), [
            ("CartTest", true, 4, 25, None),
            ("CartTest.addsPrices", false, 9, 10, Some(0)),
            ("CartTest.named", false, 11, 11, Some(0)),
            ("CartTest.positive", false, 12, 12, Some(0)),
            ("CartTest.again", false, 13, 13, Some(0)),
            ("CartTest.made", false, 14, 14, Some(0)),
            ("CartTest.Empty", true, 18, 20, Some(0)),
            ("CartTest.Empty.Deep", true, 19, 19, Some(6)),
            ("CartTest.Empty.Deep.costsNothing", false, 19, 19, Some(7)),
            ("CartTest.Alone", true, 22, 22, Some(0)),
            ("CartTest.Alone.runs", false, 22, 22, Some(9)),
            ("CartTest.Kind", true, 23, 23, Some(0)),
            ("CartTest.Kind.InEnum", true, 23, 23, Some(11)),
            ("CartTest.Kind.InEnum.too", false, 23, 23, Some(12)),
            ("CartTest.Row", true, 24, 24, Some(0)),
            ("CartTest.Row.row", false, 24, 24, Some(14)),
            ("OldTest", true, 29, 29, None),
            ("OldTest.testOld", false, 29, 29, Some(16)),
            ("NgTest", true, 31, 36, None),
            ("NgTest.covers", false, 33, 33, Some(18)),
            ("NgTest.slow", false, 35, 35, Some(18)),
        ]);
        assert!(!items.limited && !items.syntax_errors);
    }

    #[test]
    fn a_file_of_too_many_java_tests_or_too_long_names_is_cut() {
        let many: String = (0..MAX_ITEMS + 1).map(|i| format!("@Test void t{i}() {{}}\n")).collect();
        let items = find_in(&format!("class A {{\n{many}}}\n"));
        assert_eq!((items.items.len(), items.limited), (MAX_ITEMS, true));
        // A name Lenz would cut is none that a build tool finds.
        let long = "x".repeat(MAX_NAME);
        assert_eq!(rows(&find_in(&format!("class {long}T {{ @Test void a() {{}} }}\nclass B {{\n@Test void {long}() {{}}\n@Test void b() {{}}\n}}\n"))), [("B", true, 1, 4, None), ("B.b", false, 3, 3, Some(0))]);
        // A test the editor is still writing keeps those before it.
        let items = find_in("class A {\n    @Test void a() {}\n    @Test void b(\n}\n");
        assert!(items.syntax_errors && items.items.iter().any(|t| t.name == "A.a"));
        assert_eq!(rows(&find_in("class Cart {}\n")), []);
    }
}
