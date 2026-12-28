//! Rust tests found in a parse's tree, for the editor's run controls: the functions under `#[test]` or an attribute like it
//! (`#[tokio::test]`, `#[rstest]`), and the modules they stand in, named as `cargo test` names them within their file. A
//! test that a macro writes has its name only in the results.

use tree_sitter::{Node, Tree};

use super::ruby_tests::{CHECK_EVERY, MAX_ITEMS, MAX_NAME, TestItem, TestItems, TestKind, TestStyle};

/// The tests in `tree`, a parse of Rust `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let root = tree.root_node();
    let mut visited = 0usize;
    let mut walk = Walk { text, out: TestItems { syntax_errors: root.has_error(), ..TestItems::default() } };
    // The modules being read, each with what of it is left and its place in the list.
    let mut open: Vec<(std::vec::IntoIter<Node>, Option<u32>)> = vec![(children(root), None)];
    let mut before = Attributes::default();
    while let Some((left, module)) = open.last_mut() {
        let module = *module;
        let Some(node) = left.next() else {
            open.pop();
            // A module without a test is none to run.
            if module.is_some_and(|m| m as usize + 1 == walk.out.items.len()) { walk.out.items.pop(); }
            before = Attributes::default();
            continue;
        };
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None }
        match node.kind() {
            "attribute_item" => { before.add(node, text); continue }
            "line_comment" | "block_comment" => continue,
            "mod_item" => {
                if module.is_none() && walk.out.module.is_none() && (before.cfg_test || walk.name(node) == Some("tests")) { walk.out.module = Some(node.start_position().row as u32) }
                if let Some(body) = node.child_by_field_name("body") && let Some(place) = walk.push(node, TestKind::Group, module, false) { open.push((children(body), Some(place))) }
            }
            "function_item" if before.test => {
                let text = node.child_by_field_name("parameters").and_then(|p| text.get(p.byte_range())).unwrap_or_default();
                let cases = before.cases || ["#[case", "#[values", "#[files"].iter().any(|a| text.contains(a));
                walk.push(node, TestKind::Example, module, !cases);
            }
            _ => {}
        }
        if walk.out.limited { break }
        before = Attributes::default();
    }
    let mut out = walk.out;
    debug_assert!(out.items.windows(2).all(|w| w[0].first_line <= w[1].first_line));
    out.items.shrink_to_fit();
    Some(out)
}

fn children(node: Node<'_>) -> std::vec::IntoIter<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect::<Vec<_>>().into_iter()
}

struct Walk<'a> {
    text: &'a str,
    out: TestItems,
}

impl<'a> Walk<'a> {
    fn name(&self, node: Node) -> Option<&'a str> {
        self.text.get(node.child_by_field_name("name")?.byte_range())
    }

    /// Lists the module or function at `node` and returns its place in the list; `None` when the list is full or its name too long.
    fn push(&mut self, node: Node, kind: TestKind, parent: Option<u32>, alone: bool) -> Option<u32> {
        if self.out.items.len() >= MAX_ITEMS { self.out.limited = true; return None }
        let own = self.name(node)?;
        let name = match parent.and_then(|p| self.out.items.get(p as usize)) { Some(module) => format!("{}::{own}", module.name), None => own.to_owned() };
        // A name cut short is none that a test program knows.
        if name.len() > MAX_NAME { return None }
        // The control goes beside the name: the attributes stand above it.
        let (first_line, last_line) = super::lines_of(node);
        self.out.items.push(TestItem { style: TestStyle::Rust, kind, first_line, last_line, method: alone.then(|| own.to_owned()), name, parent });
        Some(self.out.items.len() as u32 - 1)
    }
}

/// What the attributes above an item say of it.
#[derive(Default)]
struct Attributes {
    test: bool,
    /// It is run once for each of several values, each with a name of its own.
    cases: bool,
    cfg_test: bool,
}

impl Attributes {
    fn add(&mut self, node: Node, text: &str) {
        let Some(attribute) = node.named_child(0).and_then(|a| text.get(a.byte_range())) else { return };
        let end = attribute.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).unwrap_or(attribute.len());
        let (path, rest) = attribute.split_at(end);
        self.test |= is_test_attribute(path);
        self.cases |= path == "test_case" || path.ends_with("::test_case") || path == "case" || path.starts_with("case::");
        self.cfg_test |= path == "cfg" && rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == "test");
    }
}

/// Whether a function under an attribute of this name is a test.
pub fn is_test_attribute(path: &str) -> bool {
    matches!(path.rsplit("::").next(), Some("test" | "rstest" | "test_case"))
}

#[cfg(test)]
mod tests {
    use super::super::{Language, TestItems, TestKind, TestStyle, Want, parse_with};
    use super::MAX_ITEMS;

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Rust, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// Each item: its name, whether it holds others (`g`), is one test (`t`) or several (`s`), its lines and its parent.
    fn rows(items: &TestItems) -> Vec<(String, char, u32, u32, Option<u32>)> {
        items.items.iter().map(|t| {
            assert_eq!(t.style, TestStyle::Rust);
            (t.name.clone(), match (t.kind, &t.method) { (TestKind::Group, _) => 'g', (_, Some(_)) => 't', _ => 's' }, t.first_line, t.last_line, t.parent)
        }).collect()
    }

    #[test]
    fn tests_are_found_in_rust() {
        let src = "\
//! #[test] fn no() {}
#[test]
fn top() {}
mod cart;
#[cfg(test)]
fn helper() {}
/* #[test] */ fn also_none() {}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;

    #[test]
    #[ignore = \"slow\"]
    // why
    #[should_panic(expected = \"no\")]
    fn adds() {
        fn inner() {}
    }

    #[tokio::test(flavor = \"multi_thread\")]
    async fn waits() {}

    mod deep {
        mod empty { fn x() {} }
        #[test_log::test]
        fn logs() -> Result<(), String> { Ok(()) }
    }

    #[rstest]
    fn fixture(cart: Cart) {}
    #[rstest]
    #[case(1)]
    #[case::two(2)]
    fn cases(#[case] n: u8) {}
    #[rstest]
    fn values(#[values(1, 2)] n: u8) {}
    #[test_case(1; \"one\")]
    #[test_case(2)]
    fn more(n: u8) {}
    fn not() {}
    #[latest]
    fn nor() {}
}

mod other { struct S; }
";
        let found = find_in(src);
        let expected = [("top", 't', 2, 2, None), ("tests", 'g', 9, 43, None), ("tests::adds", 't', 16, 18, Some(1)), ("tests::waits", 't', 21, 21, Some(1)), ("tests::deep", 'g', 23, 27, Some(1)),
            ("tests::deep::logs", 't', 26, 26, Some(4)), ("tests::fixture", 't', 30, 30, Some(1)), ("tests::cases", 's', 34, 34, Some(1)), ("tests::values", 's', 36, 36, Some(1)), ("tests::more", 's', 39, 39, Some(1))];
        assert_eq!(rows(&found), expected.map(|(n, k, a, b, p)| (n.to_owned(), k, a, b, p)));
        assert_eq!((found.module, found.limited, found.syntax_errors), (Some(9), false, false));
    }

    #[test]
    fn the_test_module_is_found_without_a_test() {
        for (src, module) in [("fn x() {}\n#[cfg(test)]\nmod checks {}\n", Some(2)), ("#[cfg(test)]\nmod tests;\n", Some(1)), ("mod tests {}\n", Some(0)), ("#[cfg(feature = \"latest\")]\nmod a {}\n", None), ("mod a { #[cfg(test)] mod tests {} }\n", None), ("", None)] {
            assert_eq!(find_in(src).module, module, "{src}");
        }
    }

    #[test]
    fn a_file_being_typed_keeps_the_tests_before_the_break() {
        let found = find_in("#[test]\nfn one() {}\n\n#[test]\nfn two() { let x = ;\n");
        assert!(found.syntax_errors);
        assert_eq!(found.items[0].name, "one");
        // Deeper than any that people write, and more of them.
        let deep = format!("{}#[test] fn x() {{}}{}", "mod a { ".repeat(400), " }".repeat(400));
        assert!(find_in(&deep).items.len() < 400);
        let many = find_in(&"#[test] fn a() {}\n".repeat(MAX_ITEMS + 1));
        assert_eq!((many.items.len(), many.limited), (MAX_ITEMS, true));
    }
}
