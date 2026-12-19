//! What a Sketch's Cases read from syntax (`lenz_code_core::agent::sketch`): a function's parameters with their
//! declared types, the variants of the enum (or union of literals) a type names, and the branches inside the function
//! that test one subject (`if speed == Speed.PICKUP`, `match speed`, `case "$1" in`), so Lenz can propose Cases and
//! prove which lines cannot run for one. Parsed on the syntax pool inside its arena, like the other analyses here.
//!
//! A class is read the same way for a Sketch of the class in one state ([`class_while`]): its fields with their
//! declared types, every method's branches, and the constants its code assigns to its fields (`@status = :paid`,
//! `self.status = Status.PAID`). A Bash file is read as its own module, its variables as the fields. Not read: fields
//! set through setters or reflection, a Rust struct's fields in another file.
//!
//! A branch is read when its test compares a subject with values (`==`, `!=`, `is`, `in`, `||` of those), or tests
//! it alone (`if fast`, `unless fast`, `!fast`). Not read, per language (the test reads as [`Test::Other`], which
//! proves nothing):
//! - every language: tests through calls (`speed.express?`, `isFast(speed)`), ranges, type tests (`is`, `instanceof`),
//!   pattern guards, and a subject assigned before the branch (Lenz does not follow the subject's value).
//! - Ruby: modifier `if`/`unless` (the body shares the condition's line), `when` with ranges or classes.
//! - Python: `match` patterns other than values, `_` and captures (classes, mappings, sequences).
//! - Rust: `if let`, patterns with fields or bindings inside (`Some(x)`).
//! - Kotlin: `when` without a subject, `in`/`is` conditions.
//! - Bash: `case` patterns with globs other than a lone `*`, tests other than `=`, `==` and `!=`.
use std::sync::Arc;

use tree_sitter::{Node, ParseOptions, Parser, Tree};

use super::{Language, PARSE_LIMIT, config, on_worker, within};

/// The longest type or value text kept, in characters. Two values that differ only after it read as one.
const MAX_TEXT: usize = 400;
/// Branches a unit reports, at most.
const MAX_BRANCHES: usize = 200;

/// A parameter and what its declaration says about the values it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    pub name: String,
    /// The type's name, for finding its variants: `Speed` for `&mut Speed`, `Speed?` or `Option[Speed]`'s inner
    /// type is not followed.
    pub ty: Option<String>,
    /// Values the declaration itself lists: `true`/`false` for a boolean, the literals of `'a' | 'b'` or
    /// `Literal["a", "b"]`.
    pub choices: Vec<String>,
}

/// A value a branch compares its subject with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub text: String,
    /// A literal or a named constant (`"a"`, `3`, `:fast`, `Speed.EXPRESS`, `PICKUP`), never a variable: two different
    /// constants are different values.
    pub constant: bool,
}

/// What selects an arm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Test {
    /// The subject equals one of these.
    Is(Vec<Value>),
    /// The subject equals none of these.
    IsNot(Vec<Value>),
    /// The subject is truthy.
    Truthy,
    /// The subject is falsy.
    Falsy,
    /// `else`, `default`, `_`, `*`: whatever no earlier arm took.
    Otherwise,
    /// A test Lenz does not read: it may or may not select the arm.
    Other,
}

/// One arm of a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arm {
    pub test: Test,
    /// The body's lines (0-based, inclusive) below the test's line; `None` when the body shares that line.
    pub lines: Option<(u32, u32)>,
    /// The body ends with `break`, `return`, `throw`, `continue` (or a Bash `;;`): it does not fall through.
    pub jumps: bool,
}

/// A branch that tests one subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// The subject as tested, without `self.`, `this.`, `@`, `$`, braces or quotes: `speed`, `1` for `"$1"`.
    pub subject: String,
    /// The branch's first line (0-based).
    pub line: u32,
    pub arms: Vec<Arm>,
    /// A C-style `switch`: an arm that does not jump runs on into the next.
    pub falls_through: bool,
}

/// A function's parameters and the branches in its body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub parameters: Vec<Typed>,
    pub branches: Vec<Branch>,
}

/// Whether [`unit_while`] and [`variants_while`] read `lang`.
pub fn has_cases(lang: Language) -> bool { super::sites::has_sites(lang) }

/// A function found by a line it holds ([`function_at_while`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// `None` for a function expression: a route's handler, a callback.
    pub name: Option<String>,
    /// What to call it: its name, what it is assigned to, or the call it is passed to (`router.get('/users')`).
    pub label: String,
    /// Its lines (0-based, inclusive).
    pub lines: (u32, u32),
}

/// Whether [`function_at_while`] reads `lang`: where functions are commonly passed without a name.
pub fn has_nameless_functions(lang: Language) -> bool { matches!(lang, Language::JavaScript | Language::TypeScript | Language::Tsx) }

/// The outermost function of `text` that holds `line` (0-based), named or not; `None` outside every function, when
/// `lang` is not read ([`has_nameless_functions`]), or once `current` says the work is obsolete.
pub fn function_at_while(lang: Language, text: Arc<str>, line: u32, current: impl Fn() -> bool + Send + 'static) -> Option<Function> {
    if !has_nameless_functions(lang) { return None; }
    on_worker(move || {
        let current = within(PARSE_LIMIT, &current);
        let language = &config(lang)?.language;
        let _arena = crate::syntax_arena::Scope::begin(text.len());
        let tree = parse(language, &text, &current)?;
        let read = Reader { lang, text: &text };
        let found = read.outermost_function(tree.root_node(), line)?;
        let name = read.function_name(found).map(|n| read.raw(n).to_owned());
        let lines = (found.start_position().row as u32, last_line(found));
        Some(Function { label: name.clone().or_else(|| read.function_label(found)).unwrap_or_else(|| format!("function on line {}", lines.0 + 1)), name, lines })
    })
}

/// The function named `name` declared on lines `lines` (0-based, inclusive) of `text`, or without a name the one
/// [`function_at_while`] finds on the first of them; `None` when it is not found, `lang` is not read ([`has_cases`]),
/// or once `current` says the work is obsolete.
pub fn unit_while(lang: Language, text: Arc<str>, lines: (u32, u32), name: Option<String>, current: impl Fn() -> bool + Send + 'static) -> Option<Unit> {
    if !has_cases(lang) { return None; }
    on_worker(move || {
        let current = within(PARSE_LIMIT, &current);
        // The compiled grammar persists: it is loaded before the parse's arena, which goes away with the parse.
        let language = &config(lang)?.language;
        let _arena = crate::syntax_arena::Scope::begin(text.len());
        let tree = parse(language, &text, &current)?;
        let read = Reader { lang, text: &text };
        let function = match &name {
            Some(name) => read.function(tree.root_node(), lines, name)?,
            None => read.outermost_function(tree.root_node(), lines.0).filter(|_| has_nameless_functions(lang))?,
        };
        let parameters = read.parameter_list(function).map(|list| read.typed(list)).unwrap_or_default();
        let branches = read.body(function).map(|body| read.branches(body)).unwrap_or_default();
        current().then_some(Unit { parameters, branches })
    })
}

/// A class's state, for a Sketch of the class for one state: the fields it declares with a type, the branches in its
/// methods (each method's own, as [`unit_while`] reads them) and the constants its code assigns to its fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Class {
    /// The fields declared with a type (a Rust impl's struct's fields, from the same file).
    pub fields: Vec<Typed>,
    pub branches: Vec<Branch>,
    /// Each constant assigned to a field, in order: the field (as a branch names its subject) and the value.
    pub writes: Vec<(String, Value)>,
    /// The methods: name and lines (0-based, inclusive).
    pub methods: Vec<(String, (u32, u32))>,
    /// The lines (0-based, inclusive) the class covers: a Rust type's struct and every impl of it in the file.
    pub lines: (u32, u32),
}

/// The class, module, object, Rust type (its struct and every impl of it in the file) or (Bash) the whole file named
/// `name` declared on lines `lines` (0-based, inclusive) of `text`; `None` when it is not found, `lang` is not read ([`has_cases`]), or once `current` says the
/// work is obsolete.
pub fn class_while(lang: Language, text: Arc<str>, lines: (u32, u32), name: String, current: impl Fn() -> bool + Send + 'static) -> Option<Class> {
    if !has_cases(lang) { return None; }
    on_worker(move || {
        let current = within(PARSE_LIMIT, &current);
        // The compiled grammar persists: it is loaded before the parse's arena, which goes away with the parse.
        let language = &config(lang)?.language;
        let _arena = crate::syntax_arena::Scope::begin(text.len());
        let tree = parse(language, &text, &current)?;
        let read = Reader { lang, text: &text };
        let root = tree.root_node();
        let found = match lang {
            Language::Bash => Class { lines: (0, last_line(root)), ..read.class_state(root) },
            // A Rust type's state: its struct's fields and every impl of it within the lines.
            Language::Rust => {
                let wanted = name.rsplit([':', ' ']).next().unwrap_or(&name);
                let declared = read.struct_item(root, wanted);
                let impls = read.classes(root, (0, u32::MAX), &name);
                if declared.is_none() && impls.is_empty() { return None; }
                let fields = declared.and_then(|s| s.child_by_field_name("body")).map(named_children).unwrap_or_default();
                let mut class = Class { fields: fields.into_iter().filter_map(|f| read.field(f)).collect(), lines, ..Class::default() };
                for one in declared.iter().chain(&impls) {
                    class.lines = (class.lines.0.min(one.start_position().row as u32), class.lines.1.max(last_line(*one)));
                }
                for one in impls {
                    let more = read.class_state(one);
                    class.branches.extend(more.branches);
                    class.writes.extend(more.writes);
                    class.methods.extend(more.methods);
                }
                class.branches.truncate(MAX_BRANCHES);
                class
            }
            _ => {
                let class = read.classes(root, lines, &name).into_iter().next()?;
                Class { lines: (class.start_position().row as u32, last_line(class)), ..read.class_state(class) }
            }
        };
        current().then_some(found)
    })
}

/// The values of the enum, or the literals of the union type, named `name` in `text`, as code writes them
/// (`Speed::Pickup`, `Speed.PICKUP`, `'a'`); `None` when `text` declares no such type.
pub fn variants_while(lang: Language, text: Arc<str>, name: String, current: impl Fn() -> bool + Send + 'static) -> Option<Vec<String>> {
    if !has_cases(lang) { return None; }
    on_worker(move || {
        let current = within(PARSE_LIMIT, &current);
        // The compiled grammar persists: it is loaded before the parse's arena, which goes away with the parse.
        let language = &config(lang)?.language;
        let _arena = crate::syntax_arena::Scope::begin(text.len());
        let tree = parse(language, &text, &current)?;
        let found = Reader { lang, text: &text }.variants(tree.root_node(), &name);
        if current() { found } else { None }
    })
}

fn parse(language: &tree_sitter::Language, text: &str, current: &dyn Fn() -> bool) -> Option<Tree> {
    if !current() { return None; }
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    let mut progress = |_: &tree_sitter::ParseState| if current() { std::ops::ControlFlow::Continue(()) } else { std::ops::ControlFlow::Break(()) };
    parser.parse_with_options(&mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(), None, Some(ParseOptions::new().progress_callback(&mut progress)))
}

fn named_children(node: Node) -> Vec<Node> {
    let mut walk = node.walk();
    node.named_children(&mut walk).filter(|c| !c.kind().contains("comment")).collect()
}

fn children(node: Node) -> Vec<Node> {
    let mut walk = node.walk();
    node.children(&mut walk).collect()
}

fn field<'t>(node: Node<'t>, name: &str) -> Vec<Node<'t>> {
    let mut walk = node.walk();
    node.children_by_field_name(name, &mut walk).collect()
}

/// A node's last line; an end at a line's start belongs to the line before.
fn last_line(node: Node) -> u32 {
    let (start, end) = (node.start_position(), node.end_position());
    (if end.column == 0 && end.row > start.row { end.row - 1 } else { end.row }) as u32
}

/// Nodes whose named children are a body's statements.
fn is_block(kind: &str) -> bool {
    matches!(kind, "block" | "statement_block" | "then" | "else" | "body_statement" | "control_structure_body" | "statements" | "compound_statement" | "do_group"
        | "constructor_body" | "switch_block_statement_group")
}

fn is_jump(kind: &str) -> bool {
    matches!(kind, "break_statement" | "return_statement" | "throw_statement" | "continue_statement" | "return_expression" | "break_expression"
        | "continue_expression" | "jump_expression" | "return" | "break" | "next" | "raise_statement")
}

/// Whether a function declaration ends here (a nested one's branches test its own names).
fn is_function(kind: &str) -> bool {
    matches!(kind, "function_definition" | "function_item" | "method" | "singleton_method" | "method_declaration" | "constructor_declaration"
        | "function_declaration" | "method_definition" | "arrow_function" | "function_expression" | "lambda" | "closure_expression" | "lambda_literal"
        | "anonymous_function" | "class_definition" | "class_declaration" | "impl_item")
}

/// An if-chain's arm as read: its subject and test (`None`: the `else`), its test's last line and its body.
type ChainArm<'t> = (Option<(String, Test)>, u32, Vec<Node<'t>>);

struct Reader<'a> {
    lang: Language,
    text: &'a str,
}

impl Reader<'_> {
    fn raw(&self, node: Node) -> &str { self.text.get(node.byte_range()).unwrap_or_default() }

    /// `node`'s text on one line, shortened to [`MAX_TEXT`] characters.
    fn snippet(&self, node: Node) -> String {
        let one = self.raw(node).split_whitespace().collect::<Vec<_>>().join(" ");
        if one.chars().count() <= MAX_TEXT { return one; }
        format!("{}…", one.chars().take(MAX_TEXT - 1).collect::<String>())
    }

    /// The function's name node, when `node` declares a function.
    fn function_name<'t>(&self, node: Node<'t>) -> Option<Node<'t>> {
        use Language::*;
        match (self.lang, node.kind()) {
            (Ruby, "method" | "singleton_method") | (Python, "function_definition") | (Rust, "function_item") | (Java, "method_declaration" | "constructor_declaration")
            | (JavaScript | TypeScript | Tsx, "function_declaration" | "generator_function_declaration" | "method_definition") | (Bash, "function_definition") => {
                node.child_by_field_name("name")
            }
            (JavaScript | TypeScript | Tsx, "variable_declarator") => {
                node.child_by_field_name("value").filter(|v| matches!(v.kind(), "arrow_function" | "function_expression" | "function"))?;
                node.child_by_field_name("name")
            }
            (Kotlin, "function_declaration") => named_children(node).into_iter().find(|c| c.kind() == "simple_identifier"),
            _ => None,
        }
    }

    /// The function named `name` whose name is on lines `lines`.
    fn function<'t>(&self, root: Node<'t>, lines: (u32, u32), name: &str) -> Option<Node<'t>> {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if (node.end_position().row as u32) < lines.0 || node.start_position().row as u32 > lines.1 { continue; }
            if let Some(found) = self.function_name(node)
                && self.raw(found) == name && (lines.0..=lines.1).contains(&(found.start_position().row as u32)) { return Some(node); }
            let mut kids = children(node);
            kids.reverse();
            stack.extend(kids);
        }
        None
    }

    /// The function on `line` that no other function holds; of two that share the line, the longer.
    fn outermost_function<'t>(&self, root: Node<'t>, line: u32) -> Option<Node<'t>> {
        let (mut stack, mut found) = (vec![root], None::<Node>);
        while let Some(node) = stack.pop() {
            if last_line(node) < line || node.start_position().row as u32 > line { continue; }
            if node.is_named() && matches!(node.kind(), "arrow_function" | "function_expression" | "generator_function" | "function_declaration"
                | "generator_function_declaration" | "method_definition") {
                if found.is_none_or(|f| last_line(node) - node.start_position().row as u32 > last_line(f) - f.start_position().row as u32) { found = Some(node); }
                continue;
            }
            let mut kids = children(node);
            kids.reverse();
            stack.extend(kids);
        }
        found
    }

    /// What a function without a name is known by: what it (or the call around it) is assigned to, else that call with
    /// its first text argument.
    fn function_label(&self, function: Node) -> Option<String> {
        let (mut node, mut call) = (function.parent()?, None);
        while matches!(node.kind(), "arguments" | "call_expression" | "as_expression" | "satisfies_expression" | "parenthesized_expression") {
            if node.kind() == "call_expression" && call.is_none() { call = Some(node); }
            node = node.parent()?;
        }
        let assigned = match node.kind() {
            "variable_declarator" | "public_field_definition" => node.child_by_field_name("name"),
            "field_definition" => node.child_by_field_name("property"),
            "pair" => node.child_by_field_name("key"),
            "assignment_expression" => node.child_by_field_name("left"),
            _ => None,
        };
        if let Some(name) = assigned { return Some(self.snippet(name)); }
        let call = call?;
        let callee = self.snippet(call.child_by_field_name("function")?);
        let first = call.child_by_field_name("arguments").and_then(|a| a.named_child(0)).filter(|a| matches!(a.kind(), "string" | "template_string"));
        Some(first.map_or_else(|| callee.clone(), |a| format!("{callee}({})", self.snippet(a))))
    }

    /// The node an arrow function assigned to a variable keeps its parts in.
    fn function_node<'t>(&self, function: Node<'t>) -> Node<'t> {
        if function.kind() == "variable_declarator" { function.child_by_field_name("value").unwrap_or(function) } else { function }
    }

    fn parameter_list<'t>(&self, function: Node<'t>) -> Option<Node<'t>> {
        let function = self.function_node(function);
        if self.lang == Language::Kotlin { return named_children(function).into_iter().find(|c| c.kind() == "function_value_parameters"); }
        function.child_by_field_name("parameters")
    }

    fn body<'t>(&self, function: Node<'t>) -> Option<Node<'t>> {
        let function = self.function_node(function);
        if self.lang == Language::Kotlin { return named_children(function).into_iter().find(|c| c.kind() == "function_body"); }
        function.child_by_field_name("body")
    }

    fn typed(&self, list: Node) -> Vec<Typed> {
        use Language::*;
        let text = |node: Option<Node>| node.map(|n| self.raw(n).to_owned()).unwrap_or_default();
        let mut out: Vec<Typed> = Vec::new();
        for item in named_children(list) {
            let f = |name: &str| item.child_by_field_name(name);
            let (name, ty, default) = match (self.lang, item.kind()) {
                (Ruby | Python | JavaScript | TypeScript | Tsx, "identifier") => (self.raw(item).to_owned(), None, None),
                (Ruby, "optional_parameter" | "keyword_parameter") => (text(f("name")), None, f("value")),
                (Python, "typed_parameter") => (text(item.named_child(0).filter(|n| n.kind() == "identifier")), f("type"), None),
                (Python, "default_parameter" | "typed_default_parameter") => (text(f("name")), f("type"), f("value")),
                (Rust, "parameter") => (text(f("pattern")).trim_start_matches("mut ").to_owned(), f("type"), None),
                (Java, "formal_parameter") => (text(f("name")), f("type"), None),
                (JavaScript | TypeScript | Tsx, "assignment_pattern") => (text(f("left")), None, f("right")),
                (TypeScript | Tsx, "required_parameter" | "optional_parameter") => {
                    let pattern = f("pattern").filter(|p| p.kind() == "identifier");
                    (text(pattern), f("type").and_then(|t| t.named_child(0)), f("value"))
                }
                (Kotlin, "parameter") => {
                    let kids = named_children(item);
                    (text(kids.first().copied()), kids.get(1).copied(), None)
                }
                // Kotlin writes a default after its parameter: `parameter = value`.
                (Kotlin, _) if item.prev_sibling().is_some_and(|s| s.kind() == "=") => {
                    if let Some(last) = out.last_mut() && last.choices.is_empty() { last.choices = self.boolean(self.raw(item)); }
                    continue;
                }
                _ => continue,
            };
            if name.is_empty() || name == "this" || name == "self" { continue; }
            let mut choices = ty.map(|t| self.choices(t)).unwrap_or_default();
            if choices.is_empty() && let Some(default) = default { choices = self.boolean(self.raw(default)); }
            out.push(Typed { name, ty: ty.and_then(|t| self.type_name(t)), choices });
        }
        out
    }

    /// `true` and `false` as the language writes them, when `literal` is one.
    fn boolean(&self, literal: &str) -> Vec<String> {
        let python = self.lang == Language::Python;
        match literal.trim() {
            "true" | "false" if !python => vec!["true".into(), "false".into()],
            "True" | "False" if python => vec!["True".into(), "False".into()],
            _ => Vec::new(),
        }
    }

    /// The values a type node lists itself.
    fn choices(&self, ty: Node) -> Vec<String> {
        let raw = self.raw(ty).trim().trim_end_matches('?');
        if matches!(raw, "bool" | "boolean" | "Boolean" | "Bool") {
            return if self.lang == Language::Python { vec!["True".into(), "False".into()] } else { vec!["true".into(), "false".into()] };
        }
        let mut literals = Vec::new();
        let mut stack = vec![ty];
        while let Some(node) = stack.pop() {
            match node.kind() {
                "literal_type" => literals.push(self.snippet(node)),
                "string" if self.lang == Language::Python => literals.push(self.snippet(node)),
                "union_type" | "generic_type" | "type_parameter" | "type" | "parenthesized_type" => {
                    let mut kids = named_children(node);
                    kids.reverse();
                    stack.extend(kids);
                }
                _ => {}
            }
        }
        // Python: only `Literal[...]` lists values; other generics name types.
        if self.lang == Language::Python && !raw.starts_with("Literal[") && !raw.starts_with("typing.Literal[") { return Vec::new(); }
        literals
    }

    /// A type's name, for its variants: `Speed` for `&mut Speed`, `Speed?`, `crate::Speed` or `Speed[]`'s element.
    fn type_name(&self, ty: Node) -> Option<String> {
        let raw = self.raw(ty).trim().trim_start_matches('&').trim_start_matches("mut ").trim_start_matches("'_ ").trim_end_matches('?');
        let base = raw.split(['<', '[', '(']).next().unwrap_or(raw).trim();
        let last = base.rsplit(['.', ':']).next().unwrap_or(base).trim();
        let name = last.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && last.chars().all(|c| c.is_alphanumeric() || c == '_');
        name.then(|| last.to_owned())
    }

    /// The enum or union named `name` among `root`'s declarations.
    fn variants(&self, root: Node, name: &str) -> Option<Vec<String>> {
        use Language::*;
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            let named = |n: Option<Node>| n.is_some_and(|n| self.raw(n) == name);
            let found = match (self.lang, node.kind()) {
                (Rust, "enum_item") if named(node.child_by_field_name("name")) => {
                    let list = node.child_by_field_name("body").map(named_children).unwrap_or_default();
                    Some(list.into_iter().filter(|v| v.kind() == "enum_variant").filter_map(|v| v.child_by_field_name("name")).map(|v| format!("{name}::{}", self.raw(v))).collect())
                }
                (Java, "enum_declaration") if named(node.child_by_field_name("name")) => {
                    let list = node.child_by_field_name("body").map(named_children).unwrap_or_default();
                    Some(list.into_iter().filter(|v| v.kind() == "enum_constant").filter_map(|v| v.child_by_field_name("name")).map(|v| format!("{name}.{}", self.raw(v))).collect())
                }
                (Kotlin, "class_declaration") if children(node).iter().any(|c| c.kind() == "enum")
                    && named(named_children(node).into_iter().find(|c| c.kind() == "type_identifier")) => {
                    let body = named_children(node).into_iter().find(|c| c.kind() == "enum_class_body");
                    let entries = body.map(named_children).unwrap_or_default().into_iter().filter(|e| e.kind() == "enum_entry");
                    Some(entries.filter_map(|e| e.named_child(0)).map(|e| format!("{name}.{}", self.raw(e))).collect())
                }
                (TypeScript | Tsx, "enum_declaration") if named(node.child_by_field_name("name")) => {
                    let members = node.child_by_field_name("body").map(named_children).unwrap_or_default();
                    Some(members.into_iter().filter_map(|m| if m.kind() == "enum_assignment" { m.child_by_field_name("name") } else { Some(m) })
                        .map(|m| format!("{name}.{}", self.raw(m))).collect())
                }
                (TypeScript | Tsx, "type_alias_declaration") if named(node.child_by_field_name("name")) => {
                    node.child_by_field_name("value").map(|v| self.choices(v)).filter(|c| !c.is_empty())
                }
                (Python, "class_definition") if named(node.child_by_field_name("name"))
                    && node.child_by_field_name("superclasses").is_some_and(|s| self.raw(s).contains("Enum") || self.raw(s).contains("Flag")) => {
                    let body = node.child_by_field_name("body").map(named_children).unwrap_or_default();
                    let assigned = body.into_iter().filter_map(|s| s.named_child(0).filter(|a| a.kind() == "assignment")).filter_map(|a| a.child_by_field_name("left"))
                        .filter(|l| l.kind() == "identifier" && !self.raw(*l).starts_with('_'));
                    Some(assigned.map(|l| format!("{name}.{}", self.raw(l))).collect())
                }
                _ => None,
            };
            if let Some(found) = found.filter(|f: &Vec<String>| !f.is_empty()) { return Some(found); }
            let mut kids = named_children(node);
            kids.reverse();
            stack.extend(kids);
        }
        None
    }

    /// The subject a node names: `speed`, `self.speed`, `@speed`, `this.speed`, `$speed`, `"${speed}"`, `$1`.
    fn subject(&self, node: Node) -> Option<String> {
        let raw = self.raw(node).trim();
        let mut s = raw.trim_matches('"');
        for prefix in ["self.", "this.", "@", "$"] { s = s.strip_prefix(prefix).unwrap_or(s); }
        let s = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(s);
        let plain = !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        let kind_ok = matches!(node.kind(), "identifier" | "simple_identifier" | "attribute" | "member_expression" | "field_expression" | "field_access"
            | "instance_variable" | "simple_expansion" | "expansion" | "string" | "word" | "navigation_expression" | "self");
        // A Bash expansion is a variable whatever its case (`$STATE`); elsewhere a capital names a constant.
        let expanded = self.lang == Language::Bash && raw.trim_matches('"').starts_with('$');
        (plain && kind_ok && (expanded || !s.chars().next().is_some_and(|c| c.is_uppercase()))).then(|| s.to_owned())
    }

    /// A literal, a named constant, a Bash word: never a variable.
    fn constant(&self, node: Node) -> bool {
        let raw = self.raw(node);
        match node.kind() {
            "string" | "string_literal" | "raw_string_literal" | "character_literal" | "integer" | "float" | "integer_literal" | "float_literal" | "number"
            | "decimal_integer_literal" | "hex_integer_literal" | "true" | "false" | "boolean_literal" | "nil" | "none" | "null" | "null_literal"
            | "undefined" | "simple_symbol" | "delimited_symbol" | "literal_type" | "template_string" | "line_string_literal" | "concatenation" => !raw.contains('$') || self.lang != Language::Bash,
            "scoped_identifier" | "field_access" | "member_expression" | "attribute" | "navigation_expression" | "dotted_name" | "scope_resolution"
            | "constant" => true,
            "word" | "extglob_pattern" => self.lang == Language::Bash && !raw.contains(['*', '?', '[', '$']),
            "identifier" | "simple_identifier" => raw.chars().next().is_some_and(|c| c.is_uppercase()),
            _ => false,
        }
    }

    fn value(&self, node: Node) -> Value { Value { text: self.snippet(node), constant: self.constant(node) } }

    /// A condition's subject and test: `speed == Speed.A`, `speed in (A, B)`, `a == X || a == Y`, `!fast`, `fast`.
    fn test(&self, condition: Node) -> Option<(String, Test)> {
        let kids = named_children(condition);
        match condition.kind() {
            "parenthesized_expression" | "test_command" | "condition" if kids.len() == 1 => return self.test(kids[0]),
            "not_operator" | "unary_expression" | "prefix_expression" | "unary" => {
                let operator = children(condition).into_iter().find(|c| !c.is_named()).map(|c| c.kind().to_owned()).unwrap_or_default();
                if operator != "!" && operator != "not" { return None; }
                let (subject, test) = self.test(*kids.last()?)?;
                return Some((subject, match test {
                    Test::Is(values) => Test::IsNot(values),
                    Test::IsNot(values) => Test::Is(values),
                    Test::Truthy => Test::Falsy,
                    Test::Falsy => Test::Truthy,
                    _ => return None,
                }));
            }
            _ => {}
        }
        if let Some(subject) = self.subject(condition) && self.lang != Language::Bash { return Some((subject, Test::Truthy)); }
        // A binary test: its operands and operator, by field where the grammar names them.
        let (left, right) = match (condition.child_by_field_name("left"), condition.child_by_field_name("right")) {
            (Some(l), Some(r)) => (l, r),
            _ if kids.len() == 2 => (kids[0], kids[1]),
            _ => return None,
        };
        let operator: Vec<String> = children(condition).into_iter().filter(|c| !c.is_named() && c.start_byte() >= left.end_byte() && c.end_byte() <= right.start_byte())
            .map(|c| self.raw(c).to_owned()).collect();
        let operator = operator.join(" ");
        if matches!(operator.as_str(), "||" | "or") {
            let (a, Test::Is(mut x)) = self.test(left)? else { return None };
            let (b, Test::Is(y)) = self.test(right)? else { return None };
            if a != b { return None; }
            x.extend(y);
            return Some((a, Test::Is(x)));
        }
        let listed = |node: Node| if matches!(node.kind(), "tuple" | "list" | "set" | "array") { named_children(node).into_iter().map(|n| self.value(n)).collect() } else { vec![self.value(node)] };
        let (subject, other) = match (self.subject(left), self.subject(right)) {
            (Some(s), _) => (s, right),
            (None, Some(s)) if operator != "in" && operator != "not in" => (s, left),
            _ => return None,
        };
        Some((subject, match operator.as_str() {
            "==" | "===" | "=" | "is" | "-eq" => Test::Is(vec![self.value(other)]),
            "!=" | "!==" | "is not" | "-ne" => Test::IsNot(vec![self.value(other)]),
            "in" => Test::Is(listed(other)),
            "not in" => Test::IsNot(listed(other)),
            _ => return None,
        }))
    }

    /// The class's name node, when `node` declares a class (a Rust impl: its type).
    fn class_name<'t>(&self, node: Node<'t>) -> Option<Node<'t>> {
        use Language::*;
        match (self.lang, node.kind()) {
            (Ruby, "class" | "module") | (Python, "class_definition") | (Java, "class_declaration" | "record_declaration" | "enum_declaration")
            | (JavaScript | TypeScript | Tsx, "class_declaration" | "abstract_class_declaration" | "class") => node.child_by_field_name("name"),
            (Kotlin, "class_declaration" | "object_declaration") => named_children(node).into_iter().find(|c| c.kind() == "type_identifier"),
            (Rust, "impl_item") => {
                let ty = node.child_by_field_name("type")?;
                if ty.kind() == "generic_type" { ty.child_by_field_name("type") } else { Some(ty) }
            }
            _ => None,
        }
    }

    /// The classes named `name` (its last segment: `Shop::Order` is `Order`) whose names are on lines `lines`,
    /// outermost first, in order.
    fn classes<'t>(&self, root: Node<'t>, lines: (u32, u32), name: &str) -> Vec<Node<'t>> {
        let wanted = name.rsplit([':', '.', ' ']).next().unwrap_or(name);
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if (node.end_position().row as u32) < lines.0 || node.start_position().row as u32 > lines.1 { continue; }
            if let Some(found) = self.class_name(node) {
                let raw = self.raw(found);
                let last = raw.rsplit([':', '.']).next().unwrap_or(raw);
                if last == wanted && (lines.0..=lines.1).contains(&(found.start_position().row as u32)) {
                    out.push(node);
                    continue;
                }
            }
            let mut kids = children(node);
            kids.reverse();
            stack.extend(kids);
        }
        out
    }

    /// The Rust struct named `name`, when the file declares it.
    fn struct_item<'t>(&self, root: Node<'t>, name: &str) -> Option<Node<'t>> {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if node.kind() == "struct_item" && node.child_by_field_name("name").is_some_and(|n| self.raw(n) == name) { return Some(node); }
            stack.extend(named_children(node));
        }
        None
    }

    /// What [`Class`] holds for `class`: its fields, its methods' branches, what it assigns its fields (a nested
    /// class is its own).
    fn class_state(&self, class: Node) -> Class {
        let mut out = Class::default();
        let mut stack = vec![class];
        while let Some(node) = stack.pop() {
            if node.id() != class.id() && self.class_name(node).is_some() { continue; }
            if let Some(found) = self.function_name(node) {
                out.methods.push((self.raw(found).to_owned(), (node.start_position().row as u32, last_line(node))));
                if let Some(body) = self.body(node) { out.branches.extend(self.branches(body)); }
            }
            if let Some(write) = self.write(node) { out.writes.push(write); }
            if let Some(field) = self.field(node) { out.fields.push(field); }
            let mut kids = named_children(node);
            kids.reverse();
            stack.extend(kids);
        }
        out.branches.truncate(MAX_BRANCHES);
        out
    }

    /// A constant assigned to a field: `@status = :paid`, `self.status = Status.PAID`, `this.status = 'paid'`,
    /// a field declared with one (`private Status status = Status.NEW;`), a Bash `STATE=ready`.
    fn write(&self, node: Node) -> Option<(String, Value)> {
        use Language::*;
        let (left, right) = match (self.lang, node.kind()) {
            (Ruby | Python, "assignment") | (Java | JavaScript | TypeScript | Tsx | Rust, "assignment_expression") => {
                (node.child_by_field_name("left")?, node.child_by_field_name("right")?)
            }
            (Kotlin, "assignment") => {
                let kids = named_children(node);
                (*kids.first()?, *kids.last()?)
            }
            (Kotlin, "property_declaration") => {
                let kids = named_children(node);
                let declared = kids.iter().find(|c| c.kind() == "variable_declaration")?;
                (named_children(*declared).into_iter().next()?, *kids.last().filter(|k| k.id() != declared.id())?)
            }
            (Kotlin, "class_parameter") => {
                let kids = named_children(node);
                let name = *kids.iter().find(|c| c.kind() == "simple_identifier")?;
                let last = *kids.last()?;
                if last.id() == name.id() || last.kind().ends_with("type") || last.kind() == "user_type" { return None; }
                (name, last)
            }
            (Java, "variable_declarator") if node.parent().is_some_and(|p| p.kind() == "field_declaration") => {
                (node.child_by_field_name("name")?, node.child_by_field_name("value")?)
            }
            (JavaScript | TypeScript | Tsx, "field_definition" | "public_field_definition") => {
                let name = node.child_by_field_name("property").or_else(|| node.child_by_field_name("name"))?;
                (name, node.child_by_field_name("value")?)
            }
            (Rust, "field_initializer") => (node.child_by_field_name("field")?, node.child_by_field_name("value")?),
            (Bash, "variable_assignment") => (node.child_by_field_name("name")?, node.child_by_field_name("value")?),
            _ => return None,
        };
        // A Python, JavaScript or Kotlin local (`status = 1` inside a method) is not the object's.
        let local = match self.lang {
            Python => left.kind() == "identifier" && self.in_function(node),
            JavaScript | TypeScript | Tsx => left.kind() == "identifier",
            Ruby => left.kind() == "identifier",
            _ => false,
        };
        if local { return None; }
        let subject = self.field_subject(left)?;
        let value = self.value(right);
        value.constant.then_some((subject, value))
    }

    /// Whether `node` sits inside a function (not directly in a class body).
    fn in_function(&self, node: Node) -> bool {
        let mut at = node.parent();
        while let Some(parent) = at {
            if self.function_name(parent).is_some() { return true; }
            if self.class_name(parent).is_some() { return false; }
            at = parent.parent();
        }
        false
    }

    /// The field an assignment's left side names, as a branch names its subject.
    fn field_subject(&self, left: Node) -> Option<String> {
        if let Some(subject) = self.subject(left) { return Some(subject); }
        // Kotlin: `this.status` or `status` as a directly assignable expression; Java/TS: a property name.
        let raw = self.raw(left).trim();
        let s = raw.strip_prefix("this.").or_else(|| raw.strip_prefix("self.")).unwrap_or(raw);
        let plain = !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        let kinds = matches!(left.kind(), "directly_assignable_expression" | "property_identifier" | "field_identifier" | "simple_identifier" | "variable_name" | "identifier");
        (plain && kinds && (self.lang == Language::Bash || !s.chars().next().is_some_and(|c| c.is_uppercase()))).then(|| s.to_owned())
    }

    /// A field declared with a type: `private Status status;`, `var status: Status`, `status: Status`, Rust's
    /// `status: Status`, Python's `status: Status` in a class body.
    fn field(&self, node: Node) -> Option<Typed> {
        use Language::*;
        let (name, ty) = match (self.lang, node.kind()) {
            (Java, "field_declaration") => {
                let declarator = node.child_by_field_name("declarator")?;
                (declarator.child_by_field_name("name")?, node.child_by_field_name("type")?)
            }
            (Kotlin, "property_declaration") => {
                let declared = named_children(node).into_iter().find(|c| c.kind() == "variable_declaration")?;
                let kids = named_children(declared);
                (*kids.first()?, *kids.get(1)?)
            }
            (Kotlin, "class_parameter") => {
                let kids = named_children(node);
                let name = kids.iter().find(|c| c.kind() == "simple_identifier")?;
                (*name, *kids.iter().find(|c| c.kind().ends_with("type") || c.kind() == "user_type")?)
            }
            (TypeScript | Tsx, "public_field_definition") => (node.child_by_field_name("name")?, node.child_by_field_name("type")?.named_child(0)?),
            (Rust, "field_declaration") => (node.child_by_field_name("name")?, node.child_by_field_name("type")?),
            (Python, "assignment") if node.child_by_field_name("type").is_some() => {
                let left = node.child_by_field_name("left")?;
                if left.kind() == "identifier" && self.in_function(node) { return None; }
                (left, node.child_by_field_name("type")?)
            }
            _ => return None,
        };
        let name = self.field_subject(name)?;
        Some(Typed { name, ty: self.type_name(ty), choices: self.choices(ty) })
    }

    /// A body's statements: a block's named children, else the node itself.
    fn statements<'t>(&self, nodes: &[Node<'t>]) -> Vec<Node<'t>> {
        // Kotlin nests its blocks: a control structure body holds a block, which holds statements.
        nodes.iter().flat_map(|n| if is_block(n.kind()) { self.statements(&named_children(*n)) } else { vec![*n] }).collect()
    }

    /// An arm whose test ends on line `header` and whose body is `body`.
    fn arm(&self, test: Test, header: u32, body: &[Node]) -> Arm {
        let statements = self.statements(body);
        let first = statements.iter().map(|n| n.start_position().row as u32).min();
        let last = statements.iter().map(|n| last_line(*n)).max();
        let lines = first.zip(last).map(|(first, last)| (first.max(header + 1), last)).filter(|(first, last)| first <= last);
        let jumps = statements.last().is_some_and(|n| is_jump(n.kind()) || named_children(*n).first().is_some_and(|c| is_jump(c.kind()) && n.kind() == "expression_statement"));
        Arm { test, lines, jumps }
    }

    /// The branches in `body`, outermost first, not looking into nested functions.
    fn branches(&self, body: Node) -> Vec<Branch> {
        let mut out = Vec::new();
        let mut links = std::collections::HashSet::new();
        let mut stack = vec![body];
        while let Some(node) = stack.pop() {
            if out.len() >= MAX_BRANCHES { break; }
            if node.id() != body.id() && is_function(node.kind()) { continue; }
            if !links.contains(&node.id()) && let Some(branch) = self.branch(node, &mut links) { out.push(branch); }
            let mut kids = named_children(node);
            kids.reverse();
            stack.extend(kids);
        }
        out
    }

    /// The branch `node` starts; the `else if` links of its chain go into `links`, so they are not read again.
    fn branch(&self, node: Node, links: &mut std::collections::HashSet<usize>) -> Option<Branch> {
        use Language::*;
        let line = node.start_position().row as u32;
        match (self.lang, node.kind()) {
            // if / else if / else chains
            (Python | Rust | Java | JavaScript | TypeScript | Tsx | Kotlin | Ruby, "if_statement" | "if_expression" | "if" | "unless") => {
                let mut arms = Vec::new();
                let mut at = Some(node);
                while let Some(link) = at.take() {
                    links.insert(link.id());
                    let condition = link.child_by_field_name("condition")?;
                    let mut found = self.test(condition);
                    if link.kind() == "unless" { found = found.and_then(|(s, t)| Some((s, negate(t)?))); }
                    let body: Vec<Node> = field(link, "consequence");
                    arms.push((found.or_else(|| Some((String::new(), Test::Other))), last_line(condition), body));
                    // Python's elif and else are alternatives; the others have one alternative.
                    for alternative in field(link, "alternative") {
                        let inner = match alternative.kind() {
                            "else_clause" | "else" => {
                                let rest = named_children(alternative);
                                if let [only] = rest.as_slice() && matches!(only.kind(), "if_statement" | "if_expression") { Some(*only) } else {
                                    let body = alternative.child_by_field_name("body").map(|b| vec![b]).unwrap_or(rest);
                                    arms.push((None, alternative.start_position().row as u32, body));
                                    None
                                }
                            }
                            "elif_clause" | "elsif" => Some(alternative),
                            "control_structure_body" => {
                                let rest = named_children(alternative);
                                if let [only] = rest.as_slice() && only.kind() == "if_expression" { Some(*only) } else {
                                    let header = children(link).into_iter().find(|c| c.kind() == "else").map_or(alternative.start_position().row, |e| e.start_position().row) as u32;
                                    arms.push((None, header, vec![alternative]));
                                    None
                                }
                            }
                            _ => {
                                // Java: `else` followed by a statement or an `if`.
                                if matches!(alternative.kind(), "if_statement") { Some(alternative) } else {
                                    let header = children(link).into_iter().find(|c| c.kind() == "else").map_or(alternative.start_position().row, |e| e.start_position().row) as u32;
                                    arms.push((None, header, vec![alternative]));
                                    None
                                }
                            }
                        };
                        // Python lists every elif and the else on the first if; Ruby's elsif carries the rest itself.
                        if let Some(inner) = inner {
                            if alternative.kind() == "elif_clause" {
                                links.insert(inner.id());
                                let condition = inner.child_by_field_name("condition")?;
                                arms.push((self.test(condition).or_else(|| Some((String::new(), Test::Other))), last_line(condition), field(inner, "consequence")));
                            } else { at = Some(inner); }
                        }
                    }
                }
                self.chain(line, arms)
            }
            (Bash, "if_statement") => {
                let mut arms = Vec::new();
                let mut parts = vec![node];
                parts.extend(named_children(node).into_iter().filter(|c| matches!(c.kind(), "elif_clause" | "else_clause")));
                for part in parts {
                    let kids = named_children(part);
                    let (test, header, body): (Option<(String, Test)>, u32, Vec<Node>) = match part.kind() {
                        "else_clause" => (None, part.start_position().row as u32, kids),
                        _ => {
                            let condition = if part.kind() == "if_statement" { field(part, "condition").into_iter().find(|c| c.is_named()) } else { kids.first().copied() };
                            let condition = condition?;
                            let body = kids.into_iter().filter(|c| c.id() != condition.id() && !matches!(c.kind(), "elif_clause" | "else_clause")).collect();
                            (Some(self.test(condition).unwrap_or((String::new(), Test::Other))), last_line(condition), body)
                        }
                    };
                    arms.push((test, header, body));
                }
                self.chain(line, arms)
            }
            // switches
            (Python, "match_statement") => {
                let subject = self.subject(node.child_by_field_name("subject")?)?;
                let clauses = node.child_by_field_name("body").map(|b| field(b, "alternative")).unwrap_or_default();
                let arms = clauses.into_iter().map(|clause| {
                    let patterns: Vec<Node> = named_children(clause).into_iter().filter(|c| c.kind() == "case_pattern").collect();
                    let guarded = clause.child_by_field_name("guard").is_some();
                    // `case A, B:` is a sequence pattern, not two choices.
                    let test = if guarded || patterns.len() != 1 { Test::Other } else { self.patterns(&patterns) };
                    let header = patterns.iter().map(|p| last_line(*p)).max().unwrap_or(clause.start_position().row as u32);
                    self.arm(test, header, &field(clause, "consequence"))
                }).collect();
                Some(Branch { subject, line, arms, falls_through: false })
            }
            (Ruby, "case") => {
                let subject = self.subject(node.child_by_field_name("value")?)?;
                let arms = named_children(node).into_iter().filter_map(|part| match part.kind() {
                    "when" => {
                        let patterns: Vec<Node> = field(part, "pattern").into_iter().filter_map(|p| p.named_child(0)).collect();
                        let header = patterns.iter().map(|p| last_line(*p)).max().unwrap_or(part.start_position().row as u32);
                        Some(self.arm(self.patterns(&patterns), header, &field(part, "body")))
                    }
                    "else" => Some(self.arm(Test::Otherwise, part.start_position().row as u32, &named_children(part))),
                    _ => None,
                }).collect();
                Some(Branch { subject, line, arms, falls_through: false })
            }
            (Rust, "match_expression") => {
                let subject = self.subject(node.child_by_field_name("value")?)?;
                let arms = node.child_by_field_name("body").map(named_children).unwrap_or_default().into_iter().filter(|a| a.kind() == "match_arm").map(|arm| {
                    let pattern = arm.child_by_field_name("pattern");
                    let guarded = pattern.is_some_and(|p| p.child_by_field_name("condition").is_some());
                    let parts: Vec<Node> = pattern.and_then(|p| p.named_child(0)).map(|p| if p.kind() == "or_pattern" { named_children(p) } else { vec![p] })
                        .unwrap_or_else(|| pattern.into_iter().collect());
                    let wildcard = pattern.is_some_and(|p| p.named_child_count() == 0 && self.raw(p) == "_");
                    let test = if guarded { Test::Other } else if wildcard { Test::Otherwise } else { self.patterns(&parts) };
                    let header = pattern.map_or(arm.start_position().row as u32, last_line);
                    self.arm(test, header, &field(arm, "value"))
                }).collect();
                Some(Branch { subject, line, arms, falls_through: false })
            }
            (Java, "switch_expression" | "switch_statement") => {
                let subject = self.subject(node.child_by_field_name("condition")?.named_child(0)?)?;
                let groups = node.child_by_field_name("body").map(named_children).unwrap_or_default();
                let mut falls_through = false;
                let arms = groups.into_iter().filter_map(|group| {
                    let kids = named_children(group);
                    let labels: Vec<Node> = kids.iter().copied().filter(|k| k.kind() == "switch_label").collect();
                    let body: Vec<Node> = kids.iter().copied().filter(|k| k.kind() != "switch_label").collect();
                    let test = self.labels(&labels);
                    let header = labels.iter().map(|l| last_line(*l)).max().unwrap_or(group.start_position().row as u32);
                    match group.kind() {
                        "switch_block_statement_group" => { falls_through = true; Some(self.arm(test, header, &body)) }
                        "switch_rule" => Some(self.arm(test, header, &body)),
                        _ => None,
                    }
                }).collect();
                Some(Branch { subject, line, arms, falls_through })
            }
            (JavaScript | TypeScript | Tsx, "switch_statement") => {
                let subject = self.subject(node.child_by_field_name("value")?.named_child(0)?)?;
                let cases = node.child_by_field_name("body").map(named_children).unwrap_or_default();
                let arms = cases.into_iter().filter_map(|case| {
                    let body = field(case, "body");
                    match case.kind() {
                        "switch_case" => {
                            let value = case.child_by_field_name("value")?;
                            Some(self.arm(self.patterns(&[value]), last_line(value), &body))
                        }
                        "switch_default" => Some(self.arm(Test::Otherwise, case.start_position().row as u32, &body)),
                        _ => None,
                    }
                }).collect();
                Some(Branch { subject, line, arms, falls_through: true })
            }
            (Kotlin, "when_expression") => {
                let subject = named_children(node).into_iter().find(|c| c.kind() == "when_subject").and_then(|s| s.named_child(0)).and_then(|s| self.subject(s))?;
                let entries = named_children(node).into_iter().filter(|e| e.kind() == "when_entry");
                let arms = entries.map(|entry| {
                    let kids = named_children(entry);
                    let conditions: Vec<Node> = kids.iter().copied().filter(|k| k.kind() == "when_condition").collect();
                    let body: Vec<Node> = kids.iter().copied().filter(|k| k.kind() == "control_structure_body").collect();
                    let test = if conditions.is_empty() { Test::Otherwise } else {
                        let values: Vec<Node> = conditions.iter().filter_map(|c| c.named_child(0)).collect();
                        if values.len() == conditions.len() && conditions.iter().all(|c| c.named_child_count() == 1) { self.patterns(&values) } else { Test::Other }
                    };
                    let header = conditions.iter().map(|c| last_line(*c)).max().unwrap_or(entry.start_position().row as u32);
                    self.arm(test, header, &body)
                }).collect();
                Some(Branch { subject, line, arms, falls_through: false })
            }
            (Bash, "case_statement") => {
                let subject = self.subject(node.child_by_field_name("value")?)?;
                let items = named_children(node).into_iter().filter(|i| i.kind() == "case_item");
                let arms = items.map(|item| {
                    let values = field(item, "value");
                    let body: Vec<Node> = named_children(item).into_iter().filter(|c| !values.iter().any(|v| v.id() == c.id())).collect();
                    let test = if values.iter().any(|v| self.raw(*v) == "*") { Test::Otherwise } else { self.patterns(&values) };
                    let header = values.iter().map(|v| last_line(*v)).max().unwrap_or(item.start_position().row as u32);
                    let mut arm = self.arm(test, header, &body);
                    // `;;` ends the item; `;&` and `;;&` run on into the next.
                    arm.jumps = children(item).iter().any(|c| c.kind() == ";;");
                    arm
                }).collect();
                Some(Branch { subject, line, arms, falls_through: true })
            }
            _ => None,
        }
    }

    /// An if-chain's arms (`None`: the `else`), each with its test's last line and its body; the first arm names the
    /// subject, and an arm testing anything else is [`Test::Other`].
    fn chain(&self, line: u32, arms: Vec<ChainArm<'_>>) -> Option<Branch> {
        let subject = match arms.first()? { (Some((s, _)), _, _) if !s.is_empty() => s.clone(), _ => return None };
        let arms = arms.into_iter().map(|(found, header, body)| {
            let test = match found { None => Test::Otherwise, Some((s, t)) if s == subject => t, Some(_) => Test::Other };
            self.arm(test, header, &body)
        }).collect();
        Some(Branch { subject, line, arms, falls_through: false })
    }

    /// A switch arm's patterns: values the subject may equal, `_` or a capture (anything), else unknown.
    fn patterns(&self, patterns: &[Node]) -> Test {
        let mut values = Vec::new();
        for pattern in patterns {
            let mut parts = vec![*pattern];
            while let [only] = parts[..] && matches!(only.kind(), "case_pattern" | "union_pattern" | "or_pattern" | "pattern" | "match_pattern") {
                parts = named_children(only);
                if parts.is_empty() { return if self.raw(only).trim() == "_" { Test::Otherwise } else { Test::Other }; }
            }
            for part in parts {
                let raw = self.raw(part).trim();
                if raw == "_" { return Test::Otherwise; }
                // Rust binds a lowercase name; Python binds any bare name (`case PICKUP:` too).
                let capture = (part.kind() == "identifier" && !self.constant(part) && self.lang == Language::Rust)
                    || (self.lang == Language::Python && part.kind() == "dotted_name" && part.named_child_count() == 1);
                if capture { return Test::Otherwise; }
                if !self.constant(part) { return Test::Other; }
                values.push(self.value(part));
            }
        }
        if values.is_empty() { Test::Other } else { Test::Is(values) }
    }

    /// Java's `case A, B:` and `default:` labels.
    fn labels(&self, labels: &[Node]) -> Test {
        if labels.iter().any(|l| children(*l).iter().any(|c| c.kind() == "default")) { return Test::Otherwise; }
        let values: Vec<Node> = labels.iter().flat_map(|l| named_children(*l)).collect();
        if values.is_empty() { Test::Other } else { self.patterns(&values) }
    }
}

fn negate(test: Test) -> Option<Test> {
    Some(match test {
        Test::Is(v) => Test::IsNot(v),
        Test::IsNot(v) => Test::Is(v),
        Test::Truthy => Test::Falsy,
        Test::Falsy => Test::Truthy,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
