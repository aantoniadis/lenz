//! C++ tests found in a parse's tree, for the editor's run controls: GoogleTest's (`TEST(Cart, Adds)`) and Catch2's
//! (`TEST_CASE("prices")`), each by the macro it is written with. A test that a macro of the project's own writes has its name
//! only in the results.

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// GoogleTest's macros, and whether one runs once for each of several values or types.
const GOOGLE: &[(&str, bool)] = &[("TEST", false), ("TEST_F", false), ("GTEST_TEST", false), ("TEST_P", true), ("TYPED_TEST", true), ("TYPED_TEST_P", true)];
/// The names of Catch2's, all of which are also written with `CATCH_` before them.
const CATCH: &[&str] = &["TEST_CASE", "TEST_CASE_METHOD", "TEST_CASE_PERSISTENT_FIXTURE", "SCENARIO", "SCENARIO_METHOD", "TEMPLATE_TEST_CASE", "TEMPLATE_TEST_CASE_SIG", "TEMPLATE_TEST_CASE_METHOD",
    "TEMPLATE_TEST_CASE_METHOD_SIG", "TEMPLATE_PRODUCT_TEST_CASE", "TEMPLATE_PRODUCT_TEST_CASE_SIG", "TEMPLATE_PRODUCT_TEST_CASE_METHOD", "TEMPLATE_PRODUCT_TEST_CASE_METHOD_SIG", "TEMPLATE_LIST_TEST_CASE", "TEMPLATE_LIST_TEST_CASE_METHOD"];
/// What may hold tests.
const HOLDS: &[&str] = &["namespace_definition", "declaration_list", "linkage_specification", "preproc_ifdef", "preproc_if", "preproc_else", "preproc_elif", "preproc_elifdef"];

/// The tests in `tree`, a parse of C++ `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let root = tree.root_node();
    let mut out = TestItems { syntax_errors: root.has_error(), ..TestItems::default() };
    let mut open = vec![children(root).peekable()];
    // doctest has Catch2's words, and other names for everything else.
    let (mut visited, mut doctest) = (0usize, false);
    while let Some(left) = open.last_mut() {
        let Some(node) = left.next() else { open.pop(); continue };
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
        let kind = node.kind();
        if kind == "preproc_include" { doctest |= text.get(node.byte_range()).is_some_and(|t| t.contains("doctest")) }
        let (first_line, mut last_line) = super::lines_of(node);
        let found = if kind == "function_definition" {
            google(node, text)
        } else {
            let found = catch(node, text).filter(|_| !doctest);
            // The macro's block is a statement of its own to a parser that does not know the macro.
            if found.is_some() && let Some(body) = left.next_if(|n| n.kind() == "compound_statement") { last_line = super::lines_of(body).1 }
            found
        };
        if let Some((style, name, method)) = found {
            if out.items.len() >= MAX_ITEMS { out.limited = true; break }
            // A name cut short is none that a test program knows.
            if name.len() <= MAX_NAME { out.items.push(TestItem { style, kind: TestKind::Example, first_line, last_line, name, method, parent: None }) }
        } else if HOLDS.contains(&kind) {
            open.push(children(node).peekable());
        }
    }
    out.items.shrink_to_fit();
    Some(out)
}

fn children(node: Node<'_>) -> std::vec::IntoIter<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect::<Vec<_>>().into_iter()
}

type Found = Option<(TestStyle, String, Option<String>)>;

/// `TEST(Cart, Adds) { … }`, which looks like a function without a type: `Cart.Adds`.
fn google(node: Node, text: &str) -> Found {
    let declarator = node.child_by_field_name("declarator")?;
    let of = |field: &str| text.get(declarator.child_by_field_name(field)?.byte_range());
    let (_, several) = GOOGLE.iter().find(|(name, _)| of("declarator") == Some(name))?;
    let (suite, test) = of("parameters")?.strip_prefix('(')?.strip_suffix(')')?.split_once(',')?;
    let (suite, test) = (suite.trim(), test.trim());
    let word = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_');
    (word(suite) && word(test)).then(|| (TestStyle::GoogleTest, format!("{suite}.{test}"), (!several).then(|| test.to_owned())))
}

/// `TEST_CASE("prices", "[cart]")`: its first string is its name.
fn catch(node: Node, text: &str) -> Found {
    let call = if node.kind() == "call_expression" { node } else { node.named_child(0).filter(|c| c.kind() == "call_expression" && matches!(node.kind(), "expression_statement" | "ERROR"))? };
    let name = text.get(call.child_by_field_name("function")?.byte_range())?;
    let name = name.strip_prefix("CATCH_").unwrap_or(name);
    if !CATCH.contains(&name) { return None }
    let mut strings = children(call.child_by_field_name("arguments")?).filter(|n| matches!(n.kind(), "string_literal" | "raw_string_literal" | "concatenated_string"));
    let title = literal(strings.next()?, text)?;
    let title = if name.starts_with("SCENARIO") { format!("Scenario: {title}") } else { title };
    // One with such a tag runs only when it is asked for.
    let hidden = strings.next().and_then(|tags| literal(tags, text)).is_some_and(|tags| ["[.", "[!benchmark]"].iter().any(|t| tags.contains(t)));
    let method = (!hidden).then(|| title.clone());
    (!title.is_empty()).then_some((TestStyle::Catch2, title, method))
}

/// What a string in the code stands for.
fn literal(node: Node, text: &str) -> Option<String> {
    if node.kind() == "concatenated_string" { return children(node).map(|part| literal(part, text)).collect() }
    let written = text.get(node.byte_range())?;
    if node.kind() == "raw_string_literal" {
        let (_, rest) = written.split_once('(')?;
        return rest.rsplit_once(')').map(|(own, _)| own.to_owned());
    }
    let mut own = String::with_capacity(written.len());
    let mut left = written.trim_start_matches(|c| c != '"').strip_prefix('"')?.strip_suffix('"')?.chars();
    while let Some(c) = left.next() {
        own.push(match c { '\\' => match left.next()? { 'n' => '\n', 't' => '\t', same @ ('"' | '\\' | '\'' | '?') => same, _ => return None }, c => c });
    }
    Some(own)
}

#[cfg(test)]
mod tests {
    use super::super::{Language, TestItems, TestStyle, Want, parse_with};
    use super::MAX_ITEMS;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Cpp, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// Each item: its name, its library, whether it has a plain name (`t`) or not (`s`), and its lines.
    fn rows(items: &TestItems) -> Vec<(&str, char, char, u32, u32)> {
        items.items.iter().map(|t| {
            let library = match t.style { TestStyle::GoogleTest => 'g', TestStyle::Catch2 => 'c', other => panic!("{other:?}") };
            (t.name.as_str(), library, if t.method.is_some() { 't' } else { 's' }, t.first_line, t.last_line)
        }).collect()
    }

    #[test]
    fn googletest_tests_are_found() {
        let found = find_in("\
#include <gtest/gtest.h>
// TEST(No, Comment) {}
TEST(CartTest, Total) {
    EXPECT_EQ(1, 1);
}
namespace shop { namespace {
class Fix : public ::testing::Test {};
TEST_F(Fix,
       Two) { }
} }
TEST_P(Sizes, Small) { EXPECT_LT(GetParam(), 3); }
TYPED_TEST(Typed, Zero) {}
#ifdef SLOW
TEST(CartTest, Slow) {}
#else
GTEST_TEST(CartTest, Quick) {}
#endif
extern \"C\" { TEST(C, D) {} }
INSTANTIATE_TEST_SUITE_P(Some, Sizes, ::testing::Values(1, 2, 3));
static int f() { return TEST(A, B); }
TEST(A) {}
TEST(::a, b) {}
");
        assert_eq!(rows(&found), [("CartTest.Total", 'g', 't', 2, 4), ("Fix.Two", 'g', 't', 7, 8), ("Sizes.Small", 'g', 's', 10, 10), ("Typed.Zero", 'g', 's', 11, 11), ("CartTest.Slow", 'g', 't', 13, 13),
            ("CartTest.Quick", 'g', 't', 15, 15), ("C.D", 'g', 't', 17, 17)]);
    }

    #[test]
    fn catch2_tests_are_found() {
        let found = find_in(r#"#include <catch2/catch_test_macros.hpp>
TEST_CASE("prices, \"added\" up", "[cart][fast]") {
    SECTION("one") { REQUIRE(1); }
}
namespace a { SCENARIO("a full cart") { GIVEN("a cart") { WHEN("x") { } } } }
TEST_CASE("a " "b") {}
TEST_CASE_METHOD(Fix<int>, "with a fixture", "[x]") { REQUIRE(n == 1); }
TEMPLATE_TEST_CASE("typed", "[t]", int, (std::map<int, int>)) { REQUIRE(1); }
CATCH_TEST_CASE("many") { auto n = GENERATE(1, 2, 3); }
TEST_CASE("slow", "[.][x]") {}
TEST_CASE("bench", "[!benchmark]") {}
TEST_CASE(R"(raw "one")") {}
TEST_CASE() {}
TEST_CASE("odd \x41") {}
int f() { return 1; }
"#);
        assert_eq!(rows(&found), [("prices, \"added\" up", 'c', 't', 1, 3), ("Scenario: a full cart", 'c', 't', 4, 4), ("a b", 'c', 't', 5, 5), ("with a fixture", 'c', 't', 6, 6), ("typed", 'c', 't', 7, 7),
            ("many", 'c', 't', 8, 8), ("slow", 'c', 's', 9, 9), ("bench", 'c', 's', 10, 10), ("raw \"one\"", 'c', 't', 11, 11)]);
        assert_eq!(rows(&find_in("#include \"doctest.h\"\nTEST_CASE(\"x\") {}\n")), []);
    }

    #[test]
    fn a_file_being_typed_keeps_its_other_tests() {
        let found = find_in("TEST(A, One) {}\n\nTEST(A, Two) { int x = ;\n");
        assert!(found.syntax_errors);
        assert_eq!(found.items[0].name, "A.One");
        let deep = format!("{}TEST(A, B) {{}}{}", "namespace a { ".repeat(400), " }".repeat(400));
        assert!(find_in(&deep).items.len() <= 1);
        let many = find_in(&"TEST(A, B) {}\n".repeat(MAX_ITEMS + 1));
        assert_eq!((many.items.len(), many.limited), (MAX_ITEMS, true));
    }
}
