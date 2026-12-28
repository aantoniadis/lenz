//! Kotlin tests found in a parse's tree, for the editor's run controls: the functions that JUnit, kotlin.test and TestNG run,
//! and the classes that hold them, named as Java's are ([`super::java_tests`]), without the backticks:
//! `CartTest.When empty.costs nothing`.

use tree_sitter::{Node, Tree};

use super::{java_tests::{Rule, TESTS, add, keep_those_with_tests}, ruby_tests::{CHECK_EVERY, TestItems, TestKind}};

/// The tests in `tree`, a parse of Kotlin `text`; `None` once `current` says the work is obsolete.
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
            "source_file" => Some((node, class, rule)),
            "function_declaration" => {
                if class.is_some() && let Some(internal) = is_test(node, rule, text) {
                    let test = named(node, "simple_identifier", text).and_then(|(place, name)| add(&mut out, place, node, name, TestKind::Example, class));
                    // The compiler adds the module's name to it.
                    if internal && let Some(item) = test.and_then(|t| out.items.get_mut(t as usize)) { item.method = item.name.rsplit('.').next().map(|n| format!("{n}$")) }
                }
                None
            }
            "class_declaration" => test_class(node, class.is_some(), text).and_then(|rule| {
                let (place, name) = named(node, "type_identifier", text)?;
                let class = add(&mut out, place, node, name, TestKind::Group, class)?;
                Some((child(node, "class_body")?, Some(class), rule))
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

fn child<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).find(|n| n.kind() == kind)
}

/// Where a declaration's name stands, a node of this `kind`, and that name.
fn named<'t, 's>(node: Node<'t>, kind: &str, text: &'s str) -> Option<(Node<'t>, &'s str)> {
    let place = child(node, kind)?;
    let name = text.get(place.byte_range())?;
    Some((place, name.strip_prefix('`').and_then(|n| n.strip_suffix('`')).unwrap_or(name)))
}

/// What stands before a declaration: its words (`internal inner`), and its annotations by the last part of their names.
fn modifiers<'s>(node: Node, text: &'s str) -> (Vec<&'s str>, Vec<&'s str>) {
    let Some(list) = child(node, "modifiers") else { return Default::default() };
    let mut cursor = list.walk();
    let (annotations, words): (Vec<Node>, Vec<Node>) = list.named_children(&mut cursor).partition(|n| n.kind() == "annotation");
    let text = |n: Node| text.get(n.byte_range()).unwrap_or_default();
    // `@org.junit.Test(timeout = 5)`
    let name = |n: Node| { let name = text(n).trim_start_matches('@').split('(').next().unwrap_or_default(); name.rsplit('.').next().unwrap_or(name).trim() };
    (words.into_iter().map(text).collect(), annotations.into_iter().map(name).collect())
}

/// Whether the function `node` is a test, and then whether it is an `internal` one.
fn is_test(node: Node, rule: Rule, text: &str) -> Option<bool> {
    let (words, annotations) = modifiers(node, text);
    let hidden = ["abstract", "private", "protected"].iter().any(|w| words.contains(w));
    let internal = words.contains(&"internal");
    let found = !hidden && (annotations.iter().any(|a| TESTS.contains(a)) || !internal && match rule {
        Rule::Annotated => false,
        // `@BeforeMethod` and its like prepare a test.
        Rule::Public => annotations.is_empty(),
        Rule::Named => named(node, "simple_identifier", text).is_some_and(|(_, n)| n.starts_with("test")),
    });
    found.then_some(internal)
}

/// How the class `node` names its tests, when a runner looks for them in it; `within`: it stands in another one.
fn test_class(node: Node, within: bool, text: &str) -> Option<Rule> {
    let (words, annotations) = modifiers(node, text);
    if words.contains(&"abstract") || words.contains(&"sealed") || within && words.contains(&"private") { return None }
    // A runner makes no object of a class that needs the one around it, unless it is told to.
    if words.contains(&"inner") && !annotations.contains(&"Nested") { return None }
    let mut cursor = node.walk();
    if node.children(&mut cursor).any(|n| n.kind() == "interface") { return None }
    if annotations.contains(&"Test") { return Some(Rule::Public) }
    let mut cursor = node.walk();
    let bases: Vec<&str> = node.named_children(&mut cursor).filter(|n| n.kind() == "delegation_specifier").filter_map(|n| text.get(n.byte_range())).collect();
    Some(if bases.iter().any(|b| b.split(['(', '<']).next().is_some_and(|b| b.trim().ends_with("TestCase"))) { Rule::Named } else { Rule::Annotated })
}

#[cfg(test)]
mod tests {
    use super::super::{Language, TestStyle, Want, parse_with};
    use super::*;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Kotlin, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// `(name, whether it is a class, first line, last line, parent)` of each item.
    fn rows(items: &TestItems) -> Vec<(&str, bool, u32, u32, Option<u32>)> {
        assert!(items.items.iter().all(|t| t.style == TestStyle::Java));
        items.items.iter().map(|t| (t.name.as_str(), t.kind == TestKind::Group, t.first_line, t.last_line, t.parent)).collect()
    }

    #[test]
    fn kotlin_tests_are_found_with_their_classes() {
        let src = "\
package shop

import kotlin.test.Test

@DisplayName(\"A cart\")
class CartTest(private val info: TestInfo) {
    @BeforeTest fun setUp() {}
    // @Test fun commented() {}
    @Test
    fun `adds two prices, both (of them)`() {
    }
    @org.junit.jupiter.api.Test fun named() = Unit
    @ParameterizedTest @ValueSource(ints = [1, 2]) fun positive(n: Int) {}
    @RepeatedTest(3)
    fun again() {}
    @TestFactory fun made(): List<DynamicTest> = emptyList()
    @Test internal fun hidden() {}
    @Test private fun not() {}
    fun helper() { class Local { @Test fun not() {} } }
    companion object { @JvmStatic @BeforeAll fun start() {} }
    @Nested
    inner class `When empty` {
        @Nested inner class Deep { @Test fun costsNothing() {} }
    }
    inner class Inner { @Test fun not() {} }
    class Alone { @Test suspend fun runs() {} }
}
abstract class Base { @Test fun inherited() {} }
interface Contract { @Test fun kept() {} }
class Cart { fun test() {} }
private class OldTest : junit.framework.TestCase() { fun testOld() {}; fun helps() {}; private fun testHidden() {} }
@Test
class NgTest {
    @BeforeMethod fun before() {}
    fun covers() {}
    internal fun hidden() {}
}
@Test fun loose() {}
";
        let items = find_in(src);
        assert_eq!(rows(&items), [
            ("CartTest", true, 5, 26, None),
            ("CartTest.adds two prices, both (of them)", false, 9, 10, Some(0)),
            ("CartTest.named", false, 11, 11, Some(0)),
            ("CartTest.positive", false, 12, 12, Some(0)),
            ("CartTest.again", false, 14, 14, Some(0)),
            ("CartTest.made", false, 15, 15, Some(0)),
            ("CartTest.hidden", false, 16, 16, Some(0)),
            ("CartTest.When empty", true, 21, 23, Some(0)),
            ("CartTest.When empty.Deep", true, 22, 22, Some(7)),
            ("CartTest.When empty.Deep.costsNothing", false, 22, 22, Some(8)),
            ("CartTest.Alone", true, 25, 25, Some(0)),
            ("CartTest.Alone.runs", false, 25, 25, Some(10)),
            ("OldTest", true, 30, 30, None),
            ("OldTest.testOld", false, 30, 30, Some(12)),
            ("NgTest", true, 32, 36, None),
            ("NgTest.covers", false, 34, 34, Some(14)),
        ]);
        assert!(!items.limited);
        assert_eq!(items.items.iter().filter_map(|t| t.method.as_deref()).collect::<Vec<_>>(), ["hidden$"]);
    }

    #[test]
    fn a_kotlin_test_still_being_written_keeps_those_before_it() {
        let items = find_in("class A {\n    @Test fun a() {}\n    @Test fun b(\n}\n");
        assert!(items.syntax_errors && items.items.iter().any(|t| t.name == "A.a"), "{items:?}");
        assert_eq!(rows(&find_in("class Cart\nfun main() {}\n")), []);
    }
}
