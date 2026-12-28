//! JavaScript and TypeScript tests found in a parse's tree, for the editor's run controls: the calls of `describe`, `test` and
//! `it` as Vitest, Jest, Node's own runner and Bun have them, named by their titles (`Cart › adds prices`).

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// What stands between a suite's title and its tests'.
pub const APART: &str = " › ";

const SUITES: &[&str] = &["describe", "suite", "fdescribe", "xdescribe"];
const TESTS: &[&str] = &["test", "it", "fit", "xit", "xtest"];
/// What may follow those: `test.only(…)`.
const MODIFIERS: &[&str] = &["only", "skip", "todo", "concurrent", "sequential", "shuffle", "failing", "fails"];
/// The same, called before the test's own call: `test.each([…])(…)`.
const CALLED: &[&str] = &["each", "for", "skipIf", "runIf", "if", "todoIf"];
/// What holds statements, or the callback that does.
const HOLDS: &[&str] = &["program", "statement_block", "expression_statement", "arrow_function", "function_expression", "function_declaration", "generator_function", "arguments", "await_expression", "parenthesized_expression",
    "if_statement", "else_clause", "for_statement", "for_in_statement", "while_statement", "do_statement", "try_statement", "catch_clause", "finally_clause", "switch_statement", "switch_body", "switch_case", "switch_default",
    "labeled_statement", "export_statement", "return_statement", "unary_expression", "non_null_expression", "internal_module", "ambient_declaration"];
/// The longest expression shown in the place of a title.
const MAX_EXPRESSION: usize = 80;

/// What a node stands in: the innermost suite or test, by its place in the list, and whether that is a test, with the name of
/// the context it is given (`t`), whose own `test` makes tests in it.
#[derive(Clone, Copy)]
struct Scope<'t> {
    parent: Option<u32>,
    in_test: bool,
    context: Option<&'t str>,
}

/// The tests in `tree`, a parse of `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let root = tree.root_node();
    let mut out = TestItems { syntax_errors: root.has_error(), ..TestItems::default() };
    let mut visited = 0usize;
    let mut stack = vec![(root, Scope { parent: None, in_test: false, context: None })];
    while let Some((node, scope)) = stack.pop() {
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
        let n = stack.len();
        let mut cursor = node.walk();
        if node.kind() == "call_expression" {
            match test_call(node, text, scope) {
                Some((kind, title, arguments)) => {
                    let Some(item) = push(&mut out, node, arguments, kind, &title, scope.parent) else { if out.limited { break } else { continue } };
                    let callback = arguments.named_children(&mut cursor).filter(|a| matches!(a.kind(), "arrow_function" | "function_expression")).last();
                    let context = callback.filter(|_| kind == TestKind::Example).and_then(|f| parameter(f, text));
                    // Without a context of its own a test makes no others.
                    if kind == TestKind::Group || context.is_some() {
                        stack.extend(callback.and_then(|f| f.child_by_field_name("body")).map(|body| (body, Scope { parent: Some(item), in_test: kind == TestKind::Example, context })));
                    }
                }
                // Any other call may be given a callback with tests in it: `cases.forEach(c => { test(…) })`.
                None => stack.extend(node.child_by_field_name("arguments").map(|a| (a, scope))),
            }
        } else if HOLDS.contains(&node.kind()) || node.is_error() {
            stack.extend(node.named_children(&mut cursor).map(|c| (c, scope)));
        }
        if let Some(added) = stack.get_mut(n..) { added.reverse() }
    }
    debug_assert!(out.items.windows(2).all(|w| w[0].first_line <= w[1].first_line));
    out.items.shrink_to_fit();
    Some(out)
}

/// Lists the call `node`; `None` when the list is full or its name too long.
fn push(out: &mut TestItems, node: Node, arguments: Node, kind: TestKind, title: &str, parent: Option<u32>) -> Option<u32> {
    if out.items.len() >= MAX_ITEMS { out.limited = true; return None }
    let name = match parent.and_then(|p| out.items.get(p as usize)) { Some(suite) => format!("{}{APART}{title}", suite.name), None => title.to_owned() };
    // A name cut short is none that a runner knows.
    if name.len() > MAX_NAME { return None }
    // Where the runners say it is: at the title's call, below a table.
    out.items.push(TestItem { style: TestStyle::Script, kind, first_line: arguments.start_position().row as u32, last_line: super::lines_of(node).1, name, method: None, parent });
    Some(out.items.len() as u32 - 1)
}

/// What the call `node` makes, a suite or a test, with its title and its arguments.
fn test_call<'t>(node: Node<'t>, text: &str, scope: Scope) -> Option<(TestKind, String, Node<'t>)> {
    let arguments = node.child_by_field_name("arguments").filter(|a| a.kind() == "arguments")?;
    let (kind, todo) = callee(node.child_by_field_name("function")?, text, scope)?;
    let mut cursor = arguments.walk();
    let mut given = arguments.named_children(&mut cursor).filter(|a| !a.is_extra());
    let first = given.next()?;
    // Without a body it is another function of that name.
    if given.next().is_none() && !todo { return None }
    Some((kind, title(first, text, kind)?, arguments))
}

/// What is called: a suite's or a test's function, below its modifiers; and whether it is one still to be written.
fn callee(function: Node, text: &str, scope: Scope) -> Option<(TestKind, bool)> {
    let (mut at, mut todo, mut outermost) = (function, false, true);
    let of = |node: Node| text.get(node.byte_range());
    // Each step takes off one modifier.
    for _ in 0..8 {
        match at.kind() {
            "identifier" => {
                let name = of(at)?;
                if scope.in_test { return None }
                return if SUITES.contains(&name) { Some((TestKind::Group, todo)) } else if TESTS.contains(&name) { Some((TestKind::Example, todo)) } else { None };
            }
            "member_expression" => {
                let (object, name) = (at.child_by_field_name("object")?, of(at.child_by_field_name("property")?)?);
                if scope.context.is_some() && of(object) == scope.context && TESTS.contains(&name) { return Some((TestKind::Example, todo)) }
                // `test.each([…])` alone is only the first half.
                if CALLED.contains(&name) && outermost || !CALLED.contains(&name) && !MODIFIERS.contains(&name) { return None }
                todo |= name == "todo";
                at = object;
            }
            "call_expression" if outermost => {
                at = at.child_by_field_name("function").filter(|f| f.kind() == "member_expression")?;
                if !CALLED.contains(&of(at.child_by_field_name("property")?)?) { return None }
            }
            _ => return None,
        }
        outermost = false;
    }
    None
}

/// The title the argument `node` gives, with what is filled in when it runs as `${…}`.
fn title(node: Node, text: &str, kind: TestKind) -> Option<String> {
    let written = text.get(node.byte_range())?;
    let inside = || written.get(1..written.len().checked_sub(1)?);
    match node.kind() {
        "string" => Some(unescaped(inside()?)),
        "template_string" => {
            let (mut out, mut at) = (String::new(), node.start_byte() + 1);
            let mut cursor = node.walk();
            for part in node.named_children(&mut cursor).filter(|p| p.kind() == "template_substitution") {
                out += &unescaped(text.get(at..part.start_byte())?);
                out += &filled(text.get(part.start_byte() + 2..part.end_byte().checked_sub(1)?)?);
                at = part.end_byte();
            }
            Some(out + &unescaped(text.get(at..node.end_byte().checked_sub(1)?)?))
        }
        "arrow_function" | "function_expression" | "object" => None,
        // A suite may be named by its class. A name all in capitals is a constant's.
        "identifier" if kind == TestKind::Group && written.starts_with(char::is_uppercase) && written.contains(char::is_lowercase) => Some(written.to_owned()),
        "member_expression" if written.ends_with(".name") && written.starts_with(char::is_uppercase) && written.matches('.').count() == 1 => Some(written.strip_suffix(".name")?.to_owned()),
        _ => Some(filled(written)),
    }
}

/// An expression in a title's place.
fn filled(expression: &str) -> String {
    let expression = expression.trim();
    if expression.len() > MAX_EXPRESSION || expression.contains('\n') { "${…}".into() } else { format!("${{{expression}}}") }
}

/// The text a string's source stands for.
pub(super) fn unescaped(source: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(source.len()), source);
    while let Some((before, after)) = rest.split_once('\\') {
        out += before;
        let mut chars = after.chars();
        let Some(c) = chars.next() else { return out };
        rest = chars.as_str();
        // A character by its number, of so many digits or in braces.
        let mut number = |digits: usize| {
            let (code, left) = match rest.strip_prefix('{').filter(|_| digits == 4).and_then(|r| r.split_once('}')) {
                Some(split) => split,
                None => rest.split_at_checked(digits)?,
            };
            let c = u32::from_str_radix(code, 16).ok().and_then(char::from_u32)?;
            rest = left;
            Some(c)
        };
        match c {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            '\n' => {}
            'x' => out.push(number(2).unwrap_or('x')),
            'u' => out.push(number(4).unwrap_or('u')),
            c => out.push(c),
        }
    }
    out + rest
}

/// The name of the first thing the function `node` is given.
fn parameter<'t>(node: Node, text: &'t str) -> Option<&'t str> {
    let first = match node.child_by_field_name("parameter") {
        Some(only) => only,
        None => node.child_by_field_name("parameters")?.named_child(0)?,
    };
    // TypeScript's stands in a node with its type.
    let name = first.child_by_field_name("pattern").unwrap_or(first);
    text.get(name.byte_range()).filter(|_| name.kind() == "identifier")
}

#[cfg(test)]
mod tests {
    use super::super::{Language, Want, parse_with};
    use super::*;

    fn find_in(language: Language, src: &str) -> TestItems {
        parse_with(language, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// `(name, whether it is a suite, first line, last line, parent)` of each item, the same in the three languages.
    fn rows(src: &str) -> Vec<(String, bool, u32, u32, Option<u32>)> {
        let all: Vec<Vec<_>> = [Language::JavaScript, Language::TypeScript, Language::Tsx].into_iter().map(|l| {
            let found = find_in(l, src);
            assert!(!found.syntax_errors, "{l:?}: {src}");
            found.items.into_iter().map(|t| { assert_eq!(t.style, TestStyle::Script); (t.name, t.kind == TestKind::Group, t.first_line, t.last_line, t.parent) }).collect()
        }).collect();
        assert!(all.windows(2).all(|w| w[0] == w[1]), "{all:#?}");
        all.into_iter().next().unwrap()
    }

    fn names(src: &str) -> Vec<String> {
        rows(src).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn suites_and_tests_are_found_in_javascript_and_typescript() {
        let src = "import { test } from 'vitest';\n\ndescribe('Cart', () => {\n  beforeEach(() => {});\n  it('adds prices', async () => {\n    expect(test.name).toBe(1);\n  });\n  describe.skip(\"when empty\", function () {\n    test.only('is 0', () => {});\n  });\n});\n\ntest('alone', () => {});\n";
        let row = |name: &str, suite, first, last, parent| (name.to_owned(), suite, first, last, parent);
        assert_eq!(rows(src), [row("Cart", true, 2, 10, None), row("Cart › adds prices", false, 4, 6, Some(0)), row("Cart › when empty", true, 7, 9, Some(0)), row("Cart › when empty › is 0", false, 8, 8, Some(2)), row("alone", false, 12, 12, None)]);
    }

    #[test]
    fn a_test_stands_where_the_runners_say_it_does() {
        // The line of the call that has the title, below a table or a modifier of its own line.
        let src = "test.each([\n  [1],\n  [2],\n])('price %i', (n) => {\n});\ntest\n  .skip('later', () => {});\ntest.each`\n  a | b\n  ${1} | ${2}\n`('$a and $b', () => {});\n";
        assert_eq!(rows(src).into_iter().map(|r| (r.0, r.2, r.3)).collect::<Vec<_>>(), [("price %i".into(), 3, 4), ("later".into(), 6, 6), ("$a and $b".into(), 10, 10)]);
    }

    #[test]
    fn every_way_to_write_a_test_is_known() {
        assert_eq!(names("suite('a', () => { fit('b', () => {}); xit('c', () => {}); xtest('d', () => {}); });\nfdescribe('e', () => {});\nxdescribe('f', () => {});\n"), ["a", "a › b", "a › c", "a › d", "e", "f"]);
        assert_eq!(names("test.concurrent.each([1])('a', () => {});\ntest.skipIf(x)('b', () => {});\ndescribe.runIf(x)('c', () => {});\ntest.for([1])('d', () => {});\ntest.failing('e', () => {});\ntest.fails('f', () => {});\ndescribe.sequential('g', () => {});\ntest.todo('h');\n"), ["a", "b", "c", "d", "e", "f", "g", "h"]);
        assert_eq!(names("test('a', { timeout: 5 }, () => {});\ntest('b', () => {}, 1000);\ntest('c', wrapped(() => {}));\n"), ["a", "b", "c"]);
        // In a loop, a condition, or a callback of any other function.
        assert_eq!(names("for (const n of [1, 2]) test(`n is ${n}`, () => {});\nif (x) { test('b', () => {}); } else { test('c', () => {}); }\n[1].forEach((n) => { it('d ' + n, () => {}); });\nconst a = () => { };\n"), ["n is ${n}", "b", "c", "${'d ' + n}"]);
    }

    #[test]
    fn a_title_is_what_the_runner_shows() {
        assert_eq!(names(r#"test('it\'s "free"', () => {}); test("a\tb \u00e9 \u{1F600} \x41 \\d", () => {}); test(`\`x\` ${a.b} \${no}`, () => {});"#), ["it's \"free\"", "a\tb é 😀 A \\d", "`x` ${a.b} ${no}"]);
        assert_eq!(names("describe(Cart, () => {}); describe(Cart.name, () => {}); describe(name, () => {}); test(names[0], () => {});"), ["Cart", "Cart", "${name}", "${names[0]}"]);
        // A constant's name is not its value.
        assert_eq!(names("describe(SUITE, () => {}); describe(CART_2, () => {}); describe(HTMLCart, () => {});"), ["${SUITE}", "${CART_2}", "HTMLCart"]);
        assert_eq!(names(&format!("test({}, () => {{}}); test(a ?\n b : c, () => {{}});", "x".repeat(81))), ["${…}", "${…}"]);
        // One too long for a runner's option is left out, with what is in it.
        assert_eq!(names(&format!("describe('{}', () => {{ test('b', () => {{}}) }});\ntest('c', () => {{}});", "x".repeat(600))), ["c"]);
    }

    #[test]
    fn a_test_of_nodes_makes_others_with_its_context() {
        let src = "test('outer', async (t) => {\n  await t.test('inner', async (t2) => { await t2.test('deep', () => {}); });\n  other.test('no', () => {});\n  test('no', () => {});\n});\n";
        assert_eq!(names(src), ["outer", "outer › inner", "outer › inner › deep"]);
        assert_eq!(names("test('outer', async t => { await t.test('inner', () => {}); });"), ["outer", "outer › inner"]);
        let typed = find_in(Language::TypeScript, "test('outer', async (t: TestContext) => { await t.test('inner', () => {}); });");
        assert_eq!(typed.items.len(), 2);
    }

    #[test]
    fn other_calls_are_no_tests() {
        assert_eq!(names("/a/.test(x, y);\nCart.test('a', () => {});\ntest(x);\ntest.each([1]);\ntest.describe('p', () => {});\ntest.beforeEach('q', () => {});\nconst test = 1;\ntest.extend({ a: 1 });\ntest(() => {}, 1);\nit;\n"), [""; 0]);
    }

    #[test]
    fn a_file_being_typed_lists_what_stands_before_the_break() {
        let found = find_in(Language::TypeScript, "test('a', () => {});\ndescribe('b', () => {\n  test('c', () => {});\n  test('d', () => {\n");
        assert!(found.syntax_errors);
        assert_eq!(found.items.first().map(|t| t.name.as_str()), Some("a"));
    }

    #[test]
    fn a_file_of_very_many_tests_is_listed_up_to_the_limit() {
        let src: String = (0..MAX_ITEMS + 5).map(|n| format!("test('t{n}', () => {{}});\n")).collect();
        let found = find_in(Language::JavaScript, &src);
        assert!(found.limited && found.items.len() == MAX_ITEMS);
    }
}
