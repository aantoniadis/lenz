//! Blood tests found in a parse's tree, for the editor's run controls: `test "adds" { … }` and `prop`, which stand anywhere in
//! a file, named as `blood test` names them: after the namespace above them.

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// The tests in `tree`, a parse of Blood `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let root = tree.root_node();
    let mut out = TestItems { syntax_errors: root.has_error(), ..TestItems::default() };
    let mut space = "";
    let mut cursor = root.walk();
    for (seen, node) in root.named_children(&mut cursor).enumerate() {
        if seen.is_multiple_of(CHECK_EVERY) && !current() { return None }
        match node.kind() {
            "namespace_item" => space = text.get(node.byte_range()).and_then(namespace).unwrap_or_default(),
            "test_item" => {
                if out.items.len() >= MAX_ITEMS { out.limited = true; break }
                let Some((name, title)) = title(node, text) else { continue };
                let full = if space.is_empty() { title } else { format!("{space}.{title}") };
                // A name cut short is none that `blood test` knows.
                if full.len() > MAX_NAME { continue }
                // The control goes beside the name: the attributes stand above it.
                let first_line = name.start_position().row as u32;
                out.items.push(TestItem { style: TestStyle::Blood, kind: TestKind::Example, first_line, last_line: (node.end_position().row as u32).max(first_line), name: full, method: None, parent: None });
            }
            _ => {}
        }
    }
    out.items.shrink_to_fit();
    Some(out)
}

/// The namespace that a line of Blood begins, if it does.
pub fn namespace(line: &str) -> Option<&str> {
    let name = line.strip_prefix("namespace")?.strip_prefix([' ', '\t'])?.split("//").next()?.trim();
    (!name.is_empty()).then_some(name)
}

fn title<'t>(test: Node<'t>, text: &str) -> Option<(Node<'t>, String)> {
    let name = test.child_by_field_name("name")?;
    let title = text.get(name.byte_range())?.strip_prefix('"')?.strip_suffix('"')?;
    Some((name, super::js_tests::unescaped(title).replace("$$", "$")))
}

#[cfg(test)]
mod tests {
    use super::super::{Language, TestItems, TestStyle, Want, parse_with};
    use super::MAX_ITEMS;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Blood, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    #[test]
    fn tests_are_found_in_blood() {
        let src = "\
test \"before any\" {}
namespace shop.cart // the cart

// test \"no\" {}
pub fn total() -> u64 { 1 }

test \"adds prices\" {
  assert total() == 1
}

@tag(\"slow\")
@timeout(secs: 5)
test \"says \\\"tea\\\" for $$5\" (seed: u64) {
  let text = \"test \\\"nor this\\\" {}\"
}

namespace shop.other
prop \"holds\" (a: u64) { assert a == a }
";
        let found = find_in(src);
        let rows: Vec<_> = found.items.iter().map(|t| { assert_eq!((t.style, t.parent), (TestStyle::Blood, None)); (t.name.as_str(), t.first_line, t.last_line) }).collect();
        assert_eq!(rows, [("before any", 0, 0), ("shop.cart.adds prices", 6, 8), ("shop.cart.says \"tea\" for $5", 12, 14), ("shop.other.holds", 17, 17)]);
        assert_eq!((found.limited, found.syntax_errors), (false, false));
    }

    #[test]
    fn a_file_being_typed_keeps_the_tests_before_the_break() {
        let found = find_in("namespace a\ntest \"one\" {}\n\ntest \"two\" { let x = \n");
        assert!(found.syntax_errors);
        assert_eq!(found.items[0].name, "a.one");
        let many = find_in(&"test \"a\" {}\n".repeat(MAX_ITEMS + 1));
        assert_eq!((many.items.len(), many.limited), (MAX_ITEMS, true));
    }
}
