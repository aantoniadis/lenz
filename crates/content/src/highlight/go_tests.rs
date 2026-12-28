//! Go tests found in a parse's tree, for the editor's run controls: the functions `go test` runs, and the subtests whose
//! names are written out (`t.Run("empty cart", …)`), named as Go reports them. One made in a loop has its name only in
//! the results.

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// The Go grammar's ids for what the walk reads, found once: comparing numbers per node instead of names.
struct Grammar {
    function: u16,
    call: u16,
    selector: u16,
    literal: u16,
    identifier: u16,
    string: u16,
    raw_string: u16,
    name: u16,
    parameters: u16,
    result: u16,
    body: u16,
    function_of: u16,
    arguments: u16,
    operand: u16,
    field: u16,
}

fn grammar(language: &tree_sitter::Language) -> &'static Grammar {
    static GRAMMAR: std::sync::OnceLock<Grammar> = std::sync::OnceLock::new();
    GRAMMAR.get_or_init(|| {
        let kind = |name: &str| language.id_for_node_kind(name, true);
        let field = |name: &str| language.field_id_for_name(name).map_or(0, |f| f.get());
        Grammar {
            function: kind("function_declaration"),
            call: kind("call_expression"),
            selector: kind("selector_expression"),
            literal: kind("func_literal"),
            identifier: kind("identifier"),
            string: kind("interpreted_string_literal"),
            raw_string: kind("raw_string_literal"),
            name: field("name"),
            parameters: field("parameters"),
            result: field("result"),
            body: field("body"),
            function_of: field("function"),
            arguments: field("arguments"),
            operand: field("operand"),
            field: field("field"),
        }
    })
}

/// The tests in `tree`, a parse of Go `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let g = grammar(&tree.language());
    let root = tree.root_node();
    let mut out = TestItems { syntax_errors: root.has_error(), ..TestItems::default() };
    let mut visited = 0usize;
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
        if node.kind_id() != g.function { continue }
        let Some((name, subtests)) = test_function(g, node, text) else { continue };
        if !push(&mut out, node, name.to_owned(), None) { break }
        // Only a test's own body has subtests to run by name: a fuzz test's are its inputs'.
        if !subtests { continue }
        let mut stack: Vec<(Node, u32, &str)> = body(g, node, text, &out).into_iter().collect();
        while let Some((node, parent, own)) = stack.pop() {
            visited += 1;
            if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
            match subtest(g, node, text, own) {
                Subtest::Named(name, function) => {
                    let name = format!("{}/{name}", out.items.get(parent as usize).map_or("", |t| t.name.as_str()));
                    // A name cut short is none that Go knows.
                    if name.len() > MAX_NAME { continue }
                    if !push(&mut out, node, name, Some(parent)) { break }
                    stack.extend(function.and_then(|f| body(g, f, text, &out)));
                }
                Subtest::Unnamed => {}
                Subtest::No => {
                    let n = stack.len();
                    let mut cursor = node.walk();
                    stack.extend(node.named_children(&mut cursor).map(|c| (c, parent, own)));
                    if let Some(added) = stack.get_mut(n..) { added.reverse() }
                }
            }
        }
        if out.limited { break }
    }
    debug_assert!(out.items.windows(2).all(|w| w[0].first_line <= w[1].first_line));
    out.items.shrink_to_fit();
    Some(out)
}

/// Lists the test at `node`; `false` once the list is full.
fn push(out: &mut TestItems, node: Node, name: String, parent: Option<u32>) -> bool {
    if out.items.len() >= MAX_ITEMS { out.limited = true; return false }
    let (first_line, last_line) = super::lines_of(node);
    out.items.push(TestItem { style: TestStyle::Go, kind: TestKind::Example, first_line, last_line, name, method: None, parent });
    true
}

/// The name of function `node` when `go test` runs it, and whether its subtests are listed.
fn test_function<'s>(g: &Grammar, node: Node, text: &'s str) -> Option<(&'s str, bool)> {
    let name = text.get(node.child_by_field_id(g.name)?.byte_range())?;
    let prefix = test_prefix(name)?;
    let parameters = node.child_by_field_id(g.parameters).map_or(0, |p| p.named_child_count());
    if node.child_by_field_id(g.result).is_some() || parameters != usize::from(prefix != "Example") { return None }
    // Without the output to compare with, Go compiles an example and does not run it.
    if prefix == "Example" && !has_output(text.get(node.child_by_field_id(g.body)?.byte_range())?) { return None }
    Some((name, prefix == "Test"))
}

/// Which kind of test a function called `name` is by Go's rule: what follows the kind does not begin with a small letter.
pub fn test_prefix(name: &str) -> Option<&'static str> {
    if name == "TestMain" { return None }
    ["Test", "Fuzz", "Example"].into_iter().find(|p| name.strip_prefix(p).is_some_and(|rest| !rest.starts_with(char::is_lowercase)))
}

/// Whether the last comment in an example's `body` gives its output.
fn has_output(body: &str) -> bool {
    let comment = |l: &&str| l.trim_start().starts_with("//");
    let last = body.lines().rev().skip_while(|l| !comment(l)).take_while(comment).last().unwrap_or_default();
    let text = last.trim_start().trim_start_matches('/').trim_start().to_ascii_lowercase();
    text.strip_prefix("unordered ").map_or(text.as_str(), str::trim_start).starts_with("output:")
}

/// What to look for the subtests of `function` in, the test last listed: its body, that test's place in the list, and the
/// name of its first parameter (the `t` they are run with).
fn body<'t, 's>(g: &Grammar, function: Node<'t>, text: &'s str, out: &TestItems) -> Option<(Node<'t>, u32, &'s str)> {
    let own = function.child_by_field_id(g.parameters).and_then(|p| p.named_child(0)).and_then(|p| p.child_by_field_id(g.name));
    let own = own.and_then(|n| text.get(n.byte_range())).unwrap_or_default();
    Some((function.child_by_field_id(g.body)?, (out.items.len() as u32).checked_sub(1)?, own))
}

enum Subtest<'t> {
    /// `t.Run("name", function)`, with the function when it is written there.
    Named(String, Option<Node<'t>>),
    /// `t.Run(tt.name, …)`: neither its name nor those of the subtests in it can be read here.
    Unnamed,
    No,
}

/// Whether `node` runs a subtest, in a function whose own parameter is `own`.
fn subtest<'t>(g: &Grammar, node: Node<'t>, text: &str, own: &str) -> Subtest<'t> {
    if node.kind_id() != g.call { return Subtest::No }
    let source = |n: Node| text.get(n.byte_range()).unwrap_or_default();
    let run = || {
        let called = node.child_by_field_id(g.function_of).filter(|f| f.kind_id() == g.selector)?;
        let receiver = called.child_by_field_id(g.operand).filter(|o| o.kind_id() == g.identifier)?;
        if source(called.child_by_field_id(g.field)?) != "Run" { return None }
        let arguments = node.child_by_field_id(g.arguments).filter(|a| a.named_child_count() == 2)?;
        let (name, function) = (arguments.named_child(0)?, arguments.named_child(1)?);
        let written = function.kind_id() == g.literal;
        // `cmd.Run("ls", args)` is no subtest.
        (written || source(receiver) == own).then_some((name, written.then_some(function)))
    };
    let Some((name, function)) = run() else { return Subtest::No };
    let literal = match name.kind_id() {
        k if k == g.string => source(name).strip_prefix('"').and_then(|s| s.strip_suffix('"')).map(unescaped),
        // Go drops carriage returns from these.
        k if k == g.raw_string => source(name).strip_prefix('`').and_then(|s| s.strip_suffix('`')).map(|s| s.replace('\r', "")),
        _ => None,
    };
    literal.map_or(Subtest::Unnamed, |name| Subtest::Named(reported(&name), function))
}

/// The value of a string written between quotes.
fn unescaped(text: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        out.extend(before.as_bytes());
        let mut chars = after.chars();
        let escape = chars.next().unwrap_or('\\');
        rest = chars.as_str();
        let (digits, radix) = match escape { 'x' => (2, 16), 'u' => (4, 16), 'U' => (8, 16), '0'..='7' => (2, 8), _ => (0, 10) };
        if digits > 0 {
            let (code, after) = rest.split_at_checked(digits).unwrap_or((rest, ""));
            let value = u32::from_str_radix(code, radix).unwrap_or(0) + if radix == 8 { escape.to_digit(8).unwrap_or(0) * 64 } else { 0 };
            rest = after;
            // `\x` and octal give one byte, `\u` a character.
            if digits == 2 { out.push(value as u8) } else { out.extend(char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER).to_string().as_bytes()) }
            continue;
        }
        out.extend(match escape { 'a' => '\x07', 'b' => '\x08', 'f' => '\x0c', 'n' => '\n', 'r' => '\r', 't' => '\t', 'v' => '\x0b', c => c }.to_string().as_bytes());
    }
    out.extend(rest.as_bytes());
    String::from_utf8_lossy(&out).into_owned()
}

/// A subtest's name as Go reports it and `-run` finds it.
/// shortcut: only control characters are taken for unprintable, Go also escapes those without a shape (U+200B); once one is
/// met in a test's name.
fn reported(name: &str) -> String {
    if name.is_empty() { return "#00".into() }
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            c if c.is_whitespace() => out.push('_'),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            c if c.is_ascii_control() => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Language, TestItems, TestStyle, Want, parse_with};
    use super::*;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Go, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// `(name, first line, last line, parent)` of each item.
    fn rows(items: &TestItems) -> Vec<(&str, u32, u32, Option<u32>)> {
        assert!(items.items.iter().all(|t| t.style == TestStyle::Go && t.kind == TestKind::Example && t.method.is_none()));
        items.items.iter().map(|t| (t.name.as_str(), t.first_line, t.last_line, t.parent)).collect()
    }

    #[test]
    fn go_tests_are_found_with_their_literal_subtests() {
        let src = "\
package store

func TestTotal(t *testing.T) {
	t.Run(\"two prices\", func(t *testing.T) {
		t.Run(`raw \"one\"`, func(tt *testing.T) {
			tt.Run(\"deep/er\", check)
		})
	})
	if true {
		t.Run(\"a\\tb\\\"c\\x01\", func(t *testing.T) {})
	}
	for _, tt := range cases {
		t.Run(tt.name, func(t *testing.T) { t.Run(\"inside\", func(t *testing.T) {}) })
	}
	cmd.Run(\"ls\", args)
	suite.Run(t, new(Suite))
	t.Run(\"\", func(t *testing.T) {})
}

func TestMain(m *testing.M) {}
func Testify(t *testing.T) {}
func Test(t *testing.T) {}
func Test_lower(t *testing.T) {}
func TestÉtat(t *testing.T) {}
func TestTwo(t *testing.T, x int) {}
func (s *Suite) TestMethod() {}
func BenchmarkTotal(b *testing.B) { b.Run(\"x\", func(b *testing.B) {}) }
func FuzzTotal(f *testing.F) {
	f.Fuzz(func(t *testing.T, s string) { t.Run(\"seed\", func(t *testing.T) {}) })
}
func ExampleTotal() {
	fmt.Println(1)
	// Output: 1
}
func Example_unordered() {
	// Unordered output:
	// 1
}
func ExampleSilent() {
	// Output: is not its last comment
	fmt.Println(1)
	// done
}
";
        let items = find_in(src);
        assert_eq!(rows(&items), [
            ("TestTotal", 2, 17, None),
            ("TestTotal/two_prices", 3, 7, Some(0)),
            ("TestTotal/two_prices/raw_\"one\"", 4, 6, Some(1)),
            ("TestTotal/two_prices/raw_\"one\"/deep/er", 5, 5, Some(2)),
            ("TestTotal/a_b\"c\\x01", 9, 9, Some(0)),
            ("TestTotal/#00", 16, 16, Some(0)),
            ("Test", 21, 21, None),
            ("Test_lower", 22, 22, None),
            ("TestÉtat", 23, 23, None),
            ("FuzzTotal", 27, 29, None),
            ("ExampleTotal", 30, 33, None),
            ("Example_unordered", 34, 37, None),
        ]);
        assert!(!items.limited && !items.syntax_errors);
    }

    #[test]
    fn a_file_of_too_many_go_tests_or_too_long_names_is_cut() {
        let many: String = (0..MAX_ITEMS + 1).map(|i| format!("func Test{i}(t *testing.T) {{}}\n")).collect();
        let items = find_in(&format!("package x\n{many}"));
        assert_eq!((items.items.len(), items.limited), (MAX_ITEMS, true));
        // A name Lenz would cut is none that `-run` finds.
        let long = "x".repeat(MAX_NAME);
        assert_eq!(rows(&find_in(&format!("package x\nfunc TestA(t *testing.T) {{ t.Run(\"{long}\", nil) }}\n"))), [("TestA", 1, 1, None)]);
        // A test the editor is still writing keeps those before it.
        let items = find_in("package x\nfunc TestA(t *testing.T) {}\nfunc TestB(t *testing.T) {\n");
        assert!(items.syntax_errors && items.items[0].name == "TestA");
    }
}
