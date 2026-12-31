//! Ruby tests found in a parse's tree, for the editor's run controls: RSpec-style `describe` / `it` blocks (RSpec,
//! and Minitest's spec syntax) and Minitest classes with `def test_*` methods or Rails' `test "name" do` blocks.
//! This reads syntax only, as RubyMine's gutter does before it resolves anything: a class counts as a test case by
//! its superclass's or its own name, and which framework runs a spec-style file is decided by its caller.

use tree_sitter::{Node, Tree};

/// Items found in one file at most; past it [`TestItems::limited`] is set and the rest are not listed.
pub(super) const MAX_ITEMS: usize = 10_000;
/// The longest name kept, in bytes; longer names are cut at a character boundary and end with `…`.
pub(super) const MAX_NAME: usize = 512;
/// Nodes visited between checks that the work is still wanted.
pub(super) const CHECK_EVERY: usize = 1024;

/// How a test is written, which decides how a runner names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TestStyle {
    /// `describe` / `context` / `it` blocks: RSpec, or Minitest's spec syntax.
    Spec,
    /// A test-case class and its `def test_*` methods or Rails `test "…" do` blocks.
    Unit,
    /// A Go test function (`TestTotal`), or a subtest under it (`TestTotal/two_prices`).
    Go,
    /// A Python test function or class as pytest names it in its file (`TestCart::test_total`).
    Python,
    /// A Java or Kotlin test method or class, from the outermost class on (`CartTest.Empty.costsNothing`).
    Java,
    /// A JavaScript or TypeScript test or suite by its titles, joined by [`super::JS_APART`] (`Cart › adds prices`).
    Script,
    /// A Bats test by its name (`adds two prices`).
    Bats,
    /// A Rust test function or a module of them, from its file on (`tests::adds`).
    Rust,
    /// A GoogleTest test by its suite and name (`CartTest.Total`).
    GoogleTest,
    /// A Catch2 test case by its title.
    Catch2,
    /// Blood's `test "adds"` or `prop`, after its namespace (`shop.cart.adds`).
    Blood,
    /// A Rattle test function, as [`Self::Rust`] names it.
    Rattle,
    /// What dbt runs of a project: a model or snapshot by its name, and the tests that YAML gives it after that
    /// (`orders › not_null_orders_id`).
    Dbt,
}

/// Whether an item holds other tests or is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TestKind {
    /// A `describe` / `context` block or a test-case class: running it runs everything inside.
    Group,
    /// One `it` block, `def test_*` method or `test "…"` block.
    Example,
}

/// One runnable test or group of tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestItem {
    pub style: TestStyle,
    pub kind: TestKind,
    /// The lines it spans, 0-based and inclusive; `first_line` is where its run control goes.
    pub first_line: u32,
    pub last_line: u32,
    /// Its full name, as the framework reports it: nested descriptions joined (`Foo#bar works`), or
    /// `FooTest#test_bar`.
    pub name: String,
    /// A unit test's method name, for runners that select tests by name (`test "a b"` is `test_a_b`); `None` for
    /// groups, spec-style examples, and `test` blocks named with interpolation. A Rust test's function, unless it runs once
    /// for each of several values; so for GoogleTest's. None for a Catch2 test that runs only when it is asked for. How the compiled name of a Kotlin `internal` function begins (`hidden$`).
    pub method: Option<String>,
    /// The innermost enclosing group's index in [`TestItems::items`].
    pub parent: Option<u32>,
}

/// A file's tests in source order (a group before what it holds).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestItems {
    pub items: Vec<TestItem>,
    /// Not every test is listed: the file holds more than this reads, or its parse stopped at the time limit.
    pub limited: bool,
    /// The file does not parse (typically mid-edit: a `do` without its `end`). Complete blocks before the error
    /// are still listed, but a test the error swallowed is missing, so a caller may keep its previous list.
    pub syntax_errors: bool,
    /// The line of a Rust file's first test module, with tests or without.
    pub module: Option<u32>,
}

/// RSpec's (and Minitest spec's) group methods; `x` and `f` prefixes skip and focus.
const GROUPS: &[&str] = &["describe", "context", "feature", "example_group", "xdescribe", "xcontext", "xfeature", "fdescribe", "fcontext", "ffeature"];
/// Example methods.
const EXAMPLES: &[&str] = &["it", "specify", "example", "scenario", "its", "focus", "xit", "xspecify", "xexample", "xscenario", "fit", "fspecify", "fexample", "fscenario"];
/// Blocks whose examples run only where they are included, so none of them is runnable where it is written.
const SHARED: &[&str] = &["shared_examples", "shared_examples_for", "shared_context"];
/// Nodes that cannot hold a test statement; their subtrees are not walked.
const SKIP: &[&str] = &["comment", "string", "heredoc_body", "regex", "array", "hash", "argument_list", "symbol_array", "string_array", "singleton_method", "lambda"];

/// How the walk treats a node kind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Other,
    Skip,
    Call,
    Class,
    /// `module` and `class << self`: not a test case's body.
    Namespace,
    Method,
}

/// The Ruby grammar's ids for what the walk reads, found once: comparing numbers per node instead of names.
struct Grammar {
    roles: Vec<Role>,
    string: u16,
    string_content: u16,
    method: u16,
    receiver: u16,
    block: u16,
    arguments: u16,
    body: u16,
    name: u16,
    superclass: u16,
}

fn grammar(language: &tree_sitter::Language) -> &'static Grammar {
    static GRAMMAR: std::sync::OnceLock<Grammar> = std::sync::OnceLock::new();
    GRAMMAR.get_or_init(|| {
        let roles = (0..language.node_kind_count() as u16).map(|id| match language.node_kind_for_id(id).unwrap_or_default() {
            k if SKIP.contains(&k) => Role::Skip,
            "call" => Role::Call,
            "class" => Role::Class,
            "module" | "singleton_class" => Role::Namespace,
            "method" => Role::Method,
            _ => Role::Other,
        }).collect();
        let field = |name: &str| language.field_id_for_name(name).map_or(0, |f| f.get());
        Grammar {
            roles,
            string: language.id_for_node_kind("string", true),
            string_content: language.id_for_node_kind("string_content", true),
            method: field("method"),
            receiver: field("receiver"),
            block: field("block"),
            arguments: field("arguments"),
            body: field("body"),
            name: field("name"),
            superclass: field("superclass"),
        }
    })
}

/// What encloses a node while walking.
#[derive(Clone, Copy)]
struct Scope {
    /// The innermost group's index.
    group: Option<u32>,
    /// The enclosing test-case class's index, while directly inside its body (not inside a nested class or block).
    unit: Option<u32>,
    /// Inside a spec-style group, where examples are runnable.
    in_spec: bool,
}

/// The tests in `tree`, a parse of Ruby `text`; `None` once `current` says the work is obsolete.
pub(super) fn find(text: &str, tree: &Tree, current: &dyn Fn() -> bool) -> Option<TestItems> {
    let src = text.as_bytes();
    let g = grammar(&tree.language());
    let mut out = TestItems { syntax_errors: tree.root_node().has_error(), ..TestItems::default() };
    let mut stack: Vec<(Node, Scope)> = vec![(tree.root_node(), Scope { group: None, unit: None, in_spec: false })];
    let mut visited = 0usize;
    while let Some((node, scope)) = stack.pop() {
        visited += 1;
        if visited.is_multiple_of(CHECK_EVERY) && !current() { return None; }
        if out.items.len() >= MAX_ITEMS { out.limited = true; break; }
        let mut inner = scope;
        match g.roles.get(node.kind_id() as usize).copied().unwrap_or(Role::Other) {
            Role::Skip => continue,
            Role::Call => match call(g, node, src, scope, &out) {
                Visit::Shared => continue,
                Visit::Item(item, body) => {
                    let index = out.items.len() as u32;
                    let group = item.kind == TestKind::Group;
                    out.items.push(item);
                    // An example's block holds no tests; a group's holds spec-style ones. Neither is a class body.
                    if !group { continue; }
                    inner = Scope { group: Some(index), unit: None, in_spec: true };
                    if let Some(body) = body { push_children(&mut stack, body, inner); }
                    continue;
                }
                // Only its block can hold tests (`[…].each do |x| it … end`), never its receiver or arguments.
                Visit::Plain => {
                    if let Some(block) = node.child_by_field_id(g.block) { stack.push((block, Scope { unit: None, ..scope })); }
                    continue;
                }
            },
            Role::Class => {
                inner = Scope { group: scope.group, unit: None, in_spec: false };
                if let Some(item) = unit_class(g, node, src, scope) {
                    inner.group = Some(out.items.len() as u32);
                    inner.unit = inner.group;
                    out.items.push(item);
                }
            }
            Role::Namespace => inner.unit = None,
            Role::Method => {
                if let Some(item) = test_method(g, node, src, scope, &out) { out.items.push(item); }
                continue;
            }
            // Statement lists and conditionals keep the scope: `if ENV[…]` around a `describe` or a `def test_`.
            Role::Other => {}
        }
        push_children(&mut stack, node, inner);
    }
    // Children are pushed reversed, so items come off the stack in preorder: source order, a group before what it
    // holds, as `starting` and `at` need.
    debug_assert!(out.items.windows(2).all(|w| w[0].first_line <= w[1].first_line));
    out.items.shrink_to_fit();
    Some(out)
}

/// Pushes `node`'s named children so the first is visited first.
fn push_children<'t>(stack: &mut Vec<(Node<'t>, Scope)>, node: Node<'t>, scope: Scope) {
    let n = stack.len();
    let mut cursor = node.walk();
    stack.extend(node.named_children(&mut cursor).map(|c| (c, scope)));
    stack[n..].reverse();
}

enum Visit<'t> {
    /// A test or group, and the block body holding its contents.
    Item(TestItem, Option<Node<'t>>),
    /// A shared example group: nothing inside is runnable here.
    Shared,
    /// Any other call.
    Plain,
}

fn call<'t>(g: &Grammar, node: Node<'t>, src: &[u8], scope: Scope, out: &TestItems) -> Visit<'t> {
    let Some(method) = node.child_by_field_id(g.method).and_then(|m| m.utf8_text(src).ok()) else { return Visit::Plain };
    // Most calls (`expect`, `let`, `get`) are none of these: decided on the name alone.
    if !(GROUPS.contains(&method) || EXAMPLES.contains(&method) || SHARED.contains(&method) || method == "test") { return Visit::Plain; }
    let receiver = node.child_by_field_id(g.receiver);
    // Only `RSpec.describe` (or `::RSpec`) has a receiver among the forms read here.
    let rspec_receiver = receiver.is_some_and(|r| r.utf8_text(src).is_ok_and(|t| t == "RSpec" || t == "::RSpec"));
    if receiver.is_some() && !rspec_receiver { return Visit::Plain; }
    let block = node.child_by_field_id(g.block);
    let body = block.and_then(|b| b.child_by_field_id(g.body));
    let first_arg = node.child_by_field_id(g.arguments).and_then(|a| a.named_child(0));
    if SHARED.contains(&method) { return if block.is_some() { Visit::Shared } else { Visit::Plain }; }
    let (first_line, last_line) = super::lines_of(node);
    if GROUPS.contains(&method) && block.is_some() {
        let own = first_arg.map(|a| description(a, src)).unwrap_or_default();
        let name = joined(scope.group.map(|g| out.items[g as usize].name.as_str()), &own);
        return Visit::Item(TestItem { style: TestStyle::Spec, kind: TestKind::Group, first_line, last_line, name, method: None, parent: scope.group }, body);
    }
    if receiver.is_some() { return Visit::Plain; }
    if scope.in_spec && EXAMPLES.contains(&method) && (block.is_some() || first_arg.is_some()) {
        let own = first_arg.map(|a| description(a, src)).unwrap_or_default();
        let name = joined(scope.group.map(|g| out.items[g as usize].name.as_str()), &own);
        return Visit::Item(TestItem { style: TestStyle::Spec, kind: TestKind::Example, first_line, last_line, name, method: None, parent: scope.group }, body);
    }
    // Rails' `test "name" do … end` in a test-case class.
    if method == "test" && block.is_some() && let Some(unit) = scope.unit && let Some(arg) = first_arg.filter(|a| a.kind_id() == g.string) {
        let literal = plain_string(g, arg, src);
        let shown = literal.clone().unwrap_or_else(|| description(arg, src));
        let method = literal.map(|s| bounded(format!("test_{}", s.split_whitespace().collect::<Vec<_>>().join("_"))));
        let name = bounded(format!("{}#{}", out.items[unit as usize].name, method.as_deref().unwrap_or(&shown)));
        return Visit::Item(TestItem { style: TestStyle::Unit, kind: TestKind::Example, first_line, last_line, name, method, parent: Some(unit) }, body);
    }
    Visit::Plain
}

/// A test-case class: its superclass's last name ends `Test`, `TestCase` or `Spec` (`Minitest::Test`,
/// `ActiveSupport::TestCase`, `ActionDispatch::IntegrationTest`, `Minitest::Spec`), or it has a superclass and its
/// own name ends `Test` (`class FooTest < BaseCase`).
fn unit_class(g: &Grammar, node: Node, src: &[u8], scope: Scope) -> Option<TestItem> {
    let name = node.child_by_field_id(g.name)?.utf8_text(src).ok()?;
    let superclass = node.child_by_field_id(g.superclass)?.named_child(0)?.utf8_text(src).ok()?;
    let base = superclass.rsplit("::").next().unwrap_or(superclass);
    let own = name.rsplit("::").next().unwrap_or(name);
    let is_case = ["Test", "TestCase", "Spec"].iter().any(|s| base.ends_with(s)) || own.ends_with("Test");
    if !is_case { return None; }
    let (first_line, last_line) = super::lines_of(node);
    Some(TestItem { style: TestStyle::Unit, kind: TestKind::Group, first_line, last_line, name: bounded(name.to_owned()), method: None, parent: scope.group })
}

/// A `def test_*` directly in a test-case class's body.
fn test_method(g: &Grammar, node: Node, src: &[u8], scope: Scope, out: &TestItems) -> Option<TestItem> {
    let unit = scope.unit?;
    let method = node.child_by_field_id(g.name)?.utf8_text(src).ok()?;
    if !method.starts_with("test_") { return None; }
    let (first_line, last_line) = super::lines_of(node);
    let name = bounded(format!("{}#{method}", out.items[unit as usize].name));
    Some(TestItem { style: TestStyle::Unit, kind: TestKind::Example, first_line, last_line, name, method: Some(method.to_owned()), parent: Some(unit) })
}

/// How a group or example argument reads in a test's name: a string's text without its quotes (interpolation
/// kept as written), a symbol without its colon, anything else (`Foo::Bar`, `described_class`) as written.
fn description(arg: Node, src: &[u8]) -> String {
    let text = arg.utf8_text(src).unwrap_or_default();
    let shown = match arg.kind() {
        "string" => string_inside(arg, src).unwrap_or(text),
        "simple_symbol" => text.strip_prefix(':').unwrap_or(text),
        "delimited_symbol" => text.strip_prefix(":\"").and_then(|t| t.strip_suffix('"')).unwrap_or(text),
        _ => text,
    };
    // Runs of whitespace (a wrapped description) read as one space; most descriptions have none to fold.
    let folded = shown.bytes().zip(shown.bytes().skip(1)).any(|(a, b)| a.is_ascii_whitespace() && b.is_ascii_whitespace())
        || shown.starts_with(|c: char| c.is_whitespace()) || shown.ends_with(|c: char| c.is_whitespace()) || shown.contains(['\n', '\t', '\r']);
    bounded(if folded { shown.split_whitespace().collect::<Vec<_>>().join(" ") } else { shown.to_owned() })
}

/// The source between a string literal's delimiters.
fn string_inside<'s>(arg: Node, src: &'s [u8]) -> Option<&'s str> {
    let first = arg.child(0)?;
    let last = arg.child(arg.child_count().checked_sub(1)?)?;
    if first.id() == last.id() { return None; }
    std::str::from_utf8(src.get(first.end_byte()..last.start_byte())?).ok()
}

/// A string literal's value when it has no interpolation and no escapes; else `None`.
fn plain_string(g: &Grammar, arg: Node, src: &[u8]) -> Option<String> {
    let mut cursor = arg.walk();
    let only_content = arg.named_children(&mut cursor).all(|c| c.kind_id() == g.string_content);
    only_content.then(|| string_inside(arg, src).map(str::to_owned)).flatten()
}

/// RSpec's full description: the parent's and this one's, with a space unless this one starts `#`, `.` or `::`.
fn joined(parent: Option<&str>, own: &str) -> String {
    match parent {
        Some(p) if own.is_empty() => p.to_owned(),
        Some("") => own.to_owned(),
        Some(p) => {
            let mut name = String::with_capacity(p.len() + 1 + own.len());
            name.push_str(p);
            if !(own.starts_with(['#', '.']) || own.starts_with("::")) { name.push(' '); }
            name.push_str(own);
            bounded(name)
        }
        None => own.to_owned(),
    }
}

fn bounded(mut s: String) -> String {
    if s.len() > MAX_NAME {
        let mut cut = MAX_NAME;
        while !s.is_char_boundary(cut) { cut -= 1; }
        s.truncate(cut);
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::{Language, Want, parse_with};

    fn find_in(src: &str) -> TestItems {
        parse_with(Language::Ruby, src.into(), Want { tests: true, ..Want::default() }, || true).unwrap().tests.unwrap()
    }

    /// `(kind, first, last, name, method, parent)`: one item, for compact assertions.
    type Row<'a> = (char, u32, u32, &'a str, Option<&'a str>, Option<u32>);

    fn summary(items: &TestItems) -> Vec<Row<'_>> {
        items.items.iter().map(|t| {
            let k = match (t.style, t.kind) { (TestStyle::Go, _) => 'G', (TestStyle::Python, _) => 'P', (TestStyle::Java, _) => 'J', (TestStyle::Script, _) => 'S', (TestStyle::Rust, _) => 'R', (TestStyle::Blood, _) => 'B', (TestStyle::Rattle, _) => 'A', (TestStyle::Bats, _) => 'b', (TestStyle::Spec, TestKind::Group) => 'g', (TestStyle::Spec, TestKind::Example) => 'e', (TestStyle::Unit, TestKind::Group) => 'C', (TestStyle::Unit, TestKind::Example) => 'T', _ => '?' };
            (k, t.first_line, t.last_line, t.name.as_str(), t.method.as_deref(), t.parent)
        }).collect()
    }

    #[test]
    fn nested_rspec_groups_and_examples_have_full_names_in_source_order() {
        let src = "\
require 'rails_helper'

RSpec.describe Api::UsersController, type: :request do
  let(:user) { create(:user) }

  describe '#show' do
    context 'when signed in' do
      it 'returns the user as JSON' do
        expect(response.parsed_body).to eq('id' => 1)
      end
      it { is_expected.to be_ok }
      specify \"with  spaces\" do; end
    end
    it 'is pending'
  end

  describe '.index' do
    xit 'skipped' do
    end
  end
end
";
        let items = find_in(src);
        assert!(!items.limited);
        assert_eq!(summary(&items), vec![
            ('g', 2, 20, "Api::UsersController", None, None),
            ('g', 5, 14, "Api::UsersController#show", None, Some(0)),
            ('g', 6, 12, "Api::UsersController#show when signed in", None, Some(1)),
            ('e', 7, 9, "Api::UsersController#show when signed in returns the user as JSON", None, Some(2)),
            ('e', 10, 10, "Api::UsersController#show when signed in", None, Some(2)),
            ('e', 11, 11, "Api::UsersController#show when signed in with spaces", None, Some(2)),
            ('e', 13, 13, "Api::UsersController#show is pending", None, Some(1)),
            ('g', 16, 19, "Api::UsersController.index", None, Some(0)),
            ('e', 17, 18, "Api::UsersController.index skipped", None, Some(7)),
        ]);
    }

    #[test]
    fn rails_and_plain_minitest_cases_name_their_methods() {
        let src = "\
require \"test_helper\"

class UsersControllerTest < ActionDispatch::IntegrationTest
  setup do
    @user = users(:one)
  end

  test \"should get   index\" do
    get users_url
  end

  test \"shows #{kind}\" do
  end

  def test_plain
  end

  def helper_method; end

  private def test_private_still_counts; end
end

module Billing
  class InvoiceTest < Minitest::Test
    def test_total; end
  end
end
";
        let items = find_in(src);
        assert_eq!(summary(&items), vec![
            ('C', 2, 20, "UsersControllerTest", None, None),
            ('T', 7, 9, "UsersControllerTest#test_should_get_index", Some("test_should_get_index"), Some(0)),
            ('T', 11, 12, "UsersControllerTest#shows #{kind}", None, Some(0)),
            ('T', 14, 15, "UsersControllerTest#test_plain", Some("test_plain"), Some(0)),
            ('C', 23, 25, "InvoiceTest", None, None),
            ('T', 24, 24, "InvoiceTest#test_total", Some("test_total"), Some(4)),
        ]);
    }

    #[test]
    fn shared_examples_and_non_test_code_have_no_controls() {
        let src = "\
RSpec.shared_examples 'a resource' do
  it 'responds' do; end
end
shared_context 'signed in' do
  it 'x' do; end
end
it 'outside any group' do; end
describe 'no block'
foo.describe 'not rspec' do; end
class Helper < Base
  def test_not_in_a_test_case; end
end
class Widget
  def test_no_superclass; end
end
";
        assert_eq!(summary(&find_in(src)), vec![]);
    }

    #[test]
    fn minitest_spec_style_and_nested_classes_keep_their_scope() {
        let src = "\
describe Calculator do
  it :adds do; end
  class InnerTest < Minitest::Test
    def test_inner; end
  end
end
class OuterTest < Minitest::Test
  class Nested
    def test_not_outer; end
  end
  describe 'within' do
    it 'works' do; end
  end
end
";
        assert_eq!(summary(&find_in(src)), vec![
            ('g', 0, 5, "Calculator", None, None),
            ('e', 1, 1, "Calculator adds", None, Some(0)),
            ('C', 2, 4, "InnerTest", None, Some(0)),
            ('T', 3, 3, "InnerTest#test_inner", Some("test_inner"), Some(2)),
            ('C', 6, 13, "OuterTest", None, None),
            ('g', 10, 12, "OuterTest within", None, Some(4)),
            ('e', 11, 11, "OuterTest within works", None, Some(5)),
        ]);
    }

    #[test]
    fn crlf_and_multibyte_names_keep_their_lines() {
        let src = "describe 'Ünïcode — names' do\r\n  it 'häppens' do\r\n  end\r\nend\r\n";
        let items = find_in(src);
        assert!(!items.syntax_errors);
        assert_eq!(summary(&items), vec![('g', 0, 3, "Ünïcode — names", None, None), ('e', 1, 2, "Ünïcode — names häppens", None, Some(0))]);
    }

    #[test]
    fn a_file_that_does_not_parse_says_so_and_keeps_its_complete_blocks() {
        let src = "describe 'a' do\n  it 'b' do\n  end\nend\n\ndescribe 'z' do\n  it 'y' do\n    foo(\n  end\nend\n";
        let items = find_in(src);
        assert!(items.syntax_errors);
        assert_eq!(summary(&items), vec![('g', 0, 3, "a", None, None), ('e', 1, 2, "a b", None, Some(0))]);
        assert!(!find_in("describe 'a' do\nend\n").syntax_errors);
    }

    #[test]
    fn long_names_are_cut_at_a_character_boundary() {
        let src = format!("describe '{}' do\n  it 'x' do; end\nend\n", "é".repeat(400));
        let items = find_in(&src);
        assert!(items.items.iter().all(|t| t.name.len() <= MAX_NAME + '…'.len_utf8() && t.name.ends_with('…')));
    }

    #[test]
    fn the_item_limit_is_reported() {
        let mut src = String::from("describe 'many' do\n");
        for i in 0..MAX_ITEMS + 5 { src.push_str(&format!("  it '{i}' do; end\n")); }
        src.push_str("end\n");
        let items = find_in(&src);
        assert!(items.limited);
        assert_eq!(items.items.len(), MAX_ITEMS);
    }

    #[test]
    fn tests_are_only_found_when_asked_and_not_in_every_language() {
        let ruby = "describe 'a' do\n  it 'b' do; end\nend\n";
        let off = parse_with(Language::Ruby, ruby.into(), Want { folds: true, ..Want::default() }, || true).unwrap();
        assert!(off.tests.is_none());
        let script = parse_with(Language::C, "void test_a(void) {}\n".into(), Want { tests: true, ..Want::default() }, || true).unwrap();
        assert!(script.tests.is_none());
    }

    #[test]
    fn a_parse_stopped_at_its_time_limit_lists_no_tests_and_says_so() {
        let src = "describe 'a' do\n  it 'b' do; end\nend\n";
        let limited = crate::highlight::parse_within(Language::Ruby, src, &|| true, Want { tests: true, ..Want::default() }, std::time::Duration::ZERO).unwrap();
        assert_eq!(limited.tests, Some(TestItems { limited: true, ..TestItems::default() }));
    }

    #[test]
    fn obsolete_work_stops() {
        let mut src = String::from("describe 'many' do\n");
        for i in 0..5000 { src.push_str(&format!("  it '{i}' do; end\n")); }
        src.push_str("end\n");
        let lang = &crate::highlight::config(Language::Ruby).unwrap().language;
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(lang).unwrap();
        let tree = parser.parse(&src, None).unwrap();
        assert!(find(&src, &tree, &|| false).is_none());
        assert_eq!(find(&src, &tree, &|| true).unwrap().items.len(), 5001);
    }

    /// Component timing of test detection: `cargo test --release -p lenz-content --lib -- --ignored --nocapture
    /// ruby_test_detection_cost`. The same parse with and without [`Want::tests`], alternating each trial so machine
    /// noise falls on both, over RSpec files of 56 KiB and 1 MiB.
    #[test]
    #[ignore = "timing: run in release, alone"]
    fn ruby_test_detection_cost() {
        let unit = "  describe '#call' do\n    context 'with a user' do\n      let(:user) { create(:user, name: 'x') }\n\n      it 'returns the user as JSON' do\n        get \"/users/#{user.id}\"\n        expect(response.parsed_body).to eq('id' => user.id, 'name' => 'x')\n      end\n    end\n  end\n\n";
        for (name, copies) in [("spec-56k", 180), ("spec-1mib", 3300)] {
            let src: std::sync::Arc<str> = format!("RSpec.describe Api::Users do\n{}end\n", unit.repeat(copies)).into();
            let (mut off, mut on) = (Vec::new(), Vec::new());
            let mut found = 0;
            for trial in 0..61 {
                for tests in [trial % 2 == 0, trial % 2 == 1] {
                    let started = std::time::Instant::now();
                    let syntax = parse_with(Language::Ruby, src.clone(), Want { folds: true, tests, ..Want::default() }, || true).unwrap();
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    if let Some(t) = &syntax.tests { found = t.items.len(); }
                    if trial > 0 { if tests { on.push(ms) } else { off.push(ms) } }
                }
            }
            let median = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); v[v.len() / 2] };
            let (a, b) = (median(&mut off), median(&mut on));
            eprintln!("READER_PERF {{\"name\":\"content/ruby-tests-{name}-off\",\"unit\":\"ms\",\"samples\":{off:?}}}");
            eprintln!("READER_PERF {{\"name\":\"content/ruby-tests-{name}-on\",\"unit\":\"ms\",\"samples\":{on:?}}}");
            eprintln!("{name}: {} bytes, {found} tests; parse+folds median {a:.3} ms, with tests {b:.3} ms ({:+.1}%), release={}", src.len(), (b / a - 1.0) * 100.0, !cfg!(debug_assertions));
        }
    }
}
