//! What a symbol's references do, read from syntax: which are calls and with what arguments, which assign it, and
//! the parameters its declaration takes. An agent's `call_sites` and `write_sites` tools build on it, for one symbol
//! at a time, on demand (`lenz_code_core::agent`). Parsed on the syntax pool inside its arena, like the other
//! analyses here.
//!
//! Not detected, per language (these references read as [`Use::Read`]):
//! - every language: a function passed as a value and called elsewhere; calls through a variable, a function
//!   pointer, `apply`/`call`/`send`/reflection; writes through an alias, a setter method called as a method
//!   (`set_total(3)`), or a destructuring default.
//! - Ruby: a method called without arguments or parentheses reads like a local variable (`total`).
//! - Python: writes by `global`/`nonlocal` declarations alone, `with … as x`, `del`.
//! - Rust: macro arguments (`println!`, `vec!`), writes through `&mut` borrows, struct literal fields.
//! - JavaScript/TypeScript: `for (x of …)` targets, writes in object-pattern destructuring with renames, tagged
//!   templates, JSX props.
//! - Java: constructor parameters for `new T(…)` (the declaration is the class), method references (`A::f`).
//! - Kotlin: primary-constructor parameters, infix and operator calls (`a plus b`, `a + b`), named lambda labels.
//! - Bash: arguments built by expansion (`"${args[@]}"` is one argument), writes by `eval`, `printf -v`, `declare -n`.
use std::ops::Range;
use std::sync::Arc;

use tree_sitter::{Node, ParseOptions, Parser};

use super::{Language, PARSE_LIMIT, config, on_worker, within};

/// The longest argument or default text kept, in characters. Two texts that differ only after it read as one.
const MAX_TEXT: usize = 400;

/// What to read in one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    /// The references, each the byte range of the symbol's name.
    pub uses: Vec<Range<usize>>,
    /// The declaration's name, when it is in this file: its parameters are read too.
    pub declaration: Option<Range<usize>>,
}

/// One file's answers: a [`Use`] per asked reference, in order, and the declaration's parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sites {
    pub uses: Vec<Use>,
    /// `None` when no declaration was asked or it is not a function here.
    pub parameters: Option<Vec<Parameter>>,
}

/// What a reference does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Use {
    /// It is called with these arguments (none: called without any).
    Call(Vec<Argument>),
    Write(Write),
    /// Anything else: a read, a value passed on, or what this module does not detect.
    Read,
}

/// How a reference writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// `x = …`
    Assign,
    /// `x += …`, `x ||= …`, `x++`: reads and writes; the operator.
    Update(String),
    /// `let x = …`, `val x = …`, `local x=…`: declared with a value.
    Declare,
    /// `x[i] = …`: an element of it.
    Element,
    /// Bash `read x`: read from input.
    Input,
}

impl Write {
    /// A few words for a tool's answer.
    pub fn label(&self) -> String {
        match self {
            Write::Assign => "assigns".into(),
            Write::Update(op) => format!("updates ({op})"),
            Write::Declare => "declares with a value".into(),
            Write::Element => "assigns an element".into(),
            Write::Input => "reads input into it".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argument {
    /// The keyword or parameter name a named argument gives.
    pub name: Option<String>,
    /// Its text, on one line and shortened.
    pub text: String,
    pub kind: ArgumentKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgumentKind {
    Positional,
    Named,
    /// `*xs`, `...xs`: any number of positional arguments.
    Spread,
    /// `**opts`: any number of named arguments.
    NamedSpread,
    /// A block or trailing lambda.
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    /// The default value's text.
    pub default: Option<String>,
    pub kind: ParameterKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterKind {
    /// Passed by position (and, where the language allows, by name).
    Positional,
    /// Passed by name only.
    Keyword,
    /// `*rest`, `...rest`, `vararg`.
    Rest,
    /// `**opts`.
    KeywordRest,
    /// `&block`.
    Block,
}

/// Whether [`sites_while`] reads `lang`.
pub fn has_sites(lang: Language) -> bool {
    use Language::*;
    matches!(lang, Ruby | Python | Rust | JavaScript | TypeScript | Tsx | Java | Kotlin | Bash)
}

/// Reads `ask` in `text`; `None` when `lang` is not read ([`has_sites`]), or once `current` says the work is obsolete.
pub fn sites_while(lang: Language, text: Arc<str>, ask: Ask, current: impl Fn() -> bool + Send + 'static) -> Option<Sites> {
    if !has_sites(lang) { return None; }
    on_worker(move || sites_now(lang, &text, &ask, &within(PARSE_LIMIT, &current)))
}

fn sites_now(lang: Language, text: &str, ask: &Ask, current: &dyn Fn() -> bool) -> Option<Sites> {
    let language = &config(lang)?.language;
    if !current() { return None; }
    let _arena = crate::syntax_arena::Scope::begin(text.len());
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    let mut progress = |_: &tree_sitter::ParseState| if current() { std::ops::ControlFlow::Continue(()) } else { std::ops::ControlFlow::Break(()) };
    let tree = parser.parse_with_options(&mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(), None, Some(ParseOptions::new().progress_callback(&mut progress)))?;
    let read = Reader { lang, text };
    let root = tree.root_node();
    let at = |range: &Range<usize>| root.named_descendant_for_byte_range(range.start, range.end.max(range.start));
    let uses = ask.uses.iter().map(|range| at(range).map_or(Use::Read, |node| read.use_of(node))).collect();
    let parameters = ask.declaration.as_ref().and_then(|range| read.parameters(at(range)?));
    current().then_some(Sites { uses, parameters })
}

/// Arguments bound to parameters: what each parameter receives at one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bound {
    /// The parameter's name, or `#2` (Bash: `$2`) for an argument no known parameter takes.
    pub parameter: String,
    pub text: String,
    /// Not passed: the parameter's default.
    pub default: bool,
}

/// Binds a call's `arguments` to `parameters` the way most languages do: positional ones in order, named ones by
/// name, a spread to the rest parameter, a block to the block parameter (Kotlin: to the last parameter), then each
/// parameter not passed takes its default. Without parameters (Bash, or a declaration Lenz did not find) arguments
/// are numbered.
pub fn bind(lang: Language, parameters: &[Parameter], arguments: &[Argument]) -> Vec<Bound> {
    let mut taken = vec![false; parameters.len()];
    let mut out = Vec::new();
    let numbered = |n: usize| if lang == Language::Bash { format!("${n}") } else { format!("#{n}") };
    let mut position = 0;
    let take = |taken: &mut Vec<bool>, at: Option<usize>| at.inspect(|&i| { if let Some(t) = taken.get_mut(i) { *t = true; } }).and_then(|i| parameters.get(i)).map(|p| p.name.clone());
    for argument in arguments {
        let free = |kind: ParameterKind, taken: &[bool]| parameters.iter().enumerate().position(|(i, p)| p.kind == kind && !taken[i]);
        let parameter = match argument.kind {
            ArgumentKind::Positional => {
                position += 1;
                let at = free(ParameterKind::Positional, &taken);
                take(&mut taken, at).or_else(|| parameters.iter().find(|p| p.kind == ParameterKind::Rest).map(|p| p.name.clone()))
                    .unwrap_or_else(|| numbered(position))
            }
            ArgumentKind::Named => {
                let name = argument.name.clone().unwrap_or_default();
                let at = parameters.iter().position(|p| p.name == name && matches!(p.kind, ParameterKind::Positional | ParameterKind::Keyword));
                take(&mut taken, at).or_else(|| parameters.iter().find(|p| p.kind == ParameterKind::KeywordRest).map(|p| format!("{}[{name}]", p.name)))
                    .unwrap_or(name)
            }
            ArgumentKind::Spread => parameters.iter().find(|p| p.kind == ParameterKind::Rest).map_or_else(|| "…".to_owned(), |p| p.name.clone()),
            ArgumentKind::NamedSpread => parameters.iter().find(|p| p.kind == ParameterKind::KeywordRest).map_or_else(|| "…".to_owned(), |p| p.name.clone()),
            ArgumentKind::Block => {
                let block = parameters.iter().position(|p| p.kind == ParameterKind::Block)
                    .or_else(|| (lang == Language::Kotlin).then(|| parameters.len().checked_sub(1)).flatten().filter(|&i| !taken[i]));
                take(&mut taken, block).unwrap_or_else(|| "block".to_owned())
            }
        };
        out.push(Bound { parameter, text: argument.text.clone(), default: false });
    }
    for (i, p) in parameters.iter().enumerate() {
        if let (false, Some(default)) = (taken[i], &p.default) && !out.iter().any(|b| b.parameter == p.name) {
            out.push(Bound { parameter: p.name.clone(), text: default.clone(), default: true });
        }
    }
    out
}

struct Reader<'a> {
    lang: Language,
    text: &'a str,
}

/// Whether `node` is `parent`'s `field`.
fn is_field(parent: Node, field: &str, node: Node) -> bool { parent.child_by_field_name(field).is_some_and(|f| f.id() == node.id()) }

fn named_children(node: Node) -> Vec<Node> {
    let mut walk = node.walk();
    node.named_children(&mut walk).filter(|c| !c.kind().contains("comment")).collect()
}

fn last_named(node: Node) -> Option<Node> { named_children(node).last().copied() }

fn children(node: Node) -> Vec<Node> {
    let mut walk = node.walk();
    node.children(&mut walk).collect()
}

impl Reader<'_> {
    /// `node`'s text on one line, shortened to [`MAX_TEXT`] characters.
    fn snippet(&self, node: Node) -> String {
        let raw = self.text.get(node.byte_range()).unwrap_or_default();
        let one: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if one.chars().count() <= MAX_TEXT { return one; }
        format!("{}…", one.chars().take(MAX_TEXT - 1).collect::<String>())
    }

    fn name(&self, node: Node) -> String { self.text.get(node.byte_range()).unwrap_or_default().to_owned() }

    fn use_of(&self, node: Node) -> Use {
        if let Some(call) = self.call_of(node) { return Use::Call(self.arguments(call)); }
        self.write_of(node).map_or(Use::Read, Use::Write)
    }

    /// The call `node` names as its callee.
    fn call_of<'t>(&self, node: Node<'t>) -> Option<Node<'t>> {
        use Language::*;
        let parent = node.parent()?;
        let callee_of = |call: Node<'t>, field: &str, callee: Node<'t>| (call.kind() == "call_expression" && is_field(call, field, callee)).then_some(call);
        match self.lang {
            Ruby => (parent.kind() == "call" && is_field(parent, "method", node) && !self.is_setter(parent)).then_some(parent),
            Python => match parent.kind() {
                "call" if is_field(parent, "function", node) => Some(parent),
                "attribute" if is_field(parent, "attribute", node) => parent.parent().filter(|c| c.kind() == "call" && is_field(*c, "function", parent)),
                _ => None,
            },
            Rust => match parent.kind() {
                "call_expression" if is_field(parent, "function", node) => Some(parent),
                "field_expression" if is_field(parent, "field", node) => callee_of(parent.parent()?, "function", parent),
                "scoped_identifier" if is_field(parent, "name", node) => callee_of(parent.parent()?, "function", parent),
                "generic_function" if is_field(parent, "function", node) => callee_of(parent.parent()?, "function", parent),
                _ => None,
            },
            JavaScript | TypeScript | Tsx => match parent.kind() {
                "call_expression" if is_field(parent, "function", node) => Some(parent),
                "new_expression" if is_field(parent, "constructor", node) => Some(parent),
                "member_expression" if is_field(parent, "property", node) => callee_of(parent.parent()?, "function", parent),
                _ => None,
            },
            Java => match parent.kind() {
                "method_invocation" if is_field(parent, "name", node) => Some(parent),
                "object_creation_expression" if is_field(parent, "type", node) => Some(parent),
                _ => None,
            },
            Kotlin => {
                let first = |call: Node<'t>, callee: Node<'t>| (call.kind() == "call_expression" && call.named_child(0).is_some_and(|c| c.id() == callee.id())).then_some(call);
                match parent.kind() {
                    "call_expression" => first(parent, node),
                    // `cart.cost(a)`: the name is the last suffix of the navigation the call starts with.
                    "navigation_suffix" => {
                        let navigation = parent.parent().filter(|n| n.kind() == "navigation_expression" && last_named(*n).is_some_and(|s| s.id() == parent.id()))?;
                        first(navigation.parent()?, navigation)
                    }
                    _ => None,
                }
            }
            Bash => {
                let command = parent.parent().filter(|c| parent.kind() == "command_name" && c.kind() == "command")?;
                Some(command)
            }
            _ => None,
        }
    }

    /// Ruby: `self.total = 3` is a call of `total=`, a write, not a call of `total`.
    fn is_setter(&self, call: Node) -> bool {
        call.parent().is_some_and(|p| matches!(p.kind(), "assignment" | "operator_assignment") && is_field(p, "left", call))
    }

    fn arguments(&self, call: Node) -> Vec<Argument> {
        use Language::*;
        let argument = |node: Node, kind: ArgumentKind| Argument { name: None, text: self.snippet(node), kind };
        let mut out = Vec::new();
        match self.lang {
            Ruby => {
                for a in call.child_by_field_name("arguments").map(named_children).unwrap_or_default() {
                    out.push(match a.kind() {
                        "pair" if a.child_by_field_name("key").is_some_and(|k| k.kind() == "hash_key_symbol") => Argument {
                            name: a.child_by_field_name("key").map(|k| self.name(k)),
                            text: a.child_by_field_name("value").map(|v| self.snippet(v)).unwrap_or_default(),
                            kind: ArgumentKind::Named,
                        },
                        "splat_argument" => argument(a, ArgumentKind::Spread),
                        "hash_splat_argument" => argument(a, ArgumentKind::NamedSpread),
                        "block_argument" => argument(a, ArgumentKind::Block),
                        _ => argument(a, ArgumentKind::Positional),
                    });
                }
                if let Some(block) = call.child_by_field_name("block") { out.push(argument(block, ArgumentKind::Block)); }
            }
            Python => {
                for a in call.child_by_field_name("arguments").map(named_children).unwrap_or_default() {
                    out.push(match a.kind() {
                        "keyword_argument" => Argument {
                            name: a.child_by_field_name("name").map(|n| self.name(n)),
                            text: a.child_by_field_name("value").map(|v| self.snippet(v)).unwrap_or_default(),
                            kind: ArgumentKind::Named,
                        },
                        "list_splat" => argument(a, ArgumentKind::Spread),
                        "dictionary_splat" => argument(a, ArgumentKind::NamedSpread),
                        _ => argument(a, ArgumentKind::Positional),
                    });
                }
            }
            Rust | Java => {
                for a in call.child_by_field_name("arguments").map(named_children).unwrap_or_default() { out.push(argument(a, ArgumentKind::Positional)); }
            }
            JavaScript | TypeScript | Tsx => {
                for a in call.child_by_field_name("arguments").map(named_children).unwrap_or_default() {
                    out.push(argument(a, if a.kind() == "spread_element" { ArgumentKind::Spread } else { ArgumentKind::Positional }));
                }
            }
            Kotlin => {
                let suffix = named_children(call).into_iter().find(|c| c.kind() == "call_suffix");
                for part in suffix.map(named_children).unwrap_or_default() {
                    match part.kind() {
                        "value_arguments" => for a in named_children(part).into_iter().filter(|a| a.kind() == "value_argument") {
                            let all = children(a);
                            let value = named_children(a).last().copied().unwrap_or(a);
                            out.push(if all.get(1).is_some_and(|c| c.kind() == "=") {
                                Argument { name: all.first().map(|n| self.name(*n)), text: self.snippet(value), kind: ArgumentKind::Named }
                            } else if all.first().is_some_and(|c| c.kind() == "*") {
                                argument(a, ArgumentKind::Spread)
                            } else {
                                argument(value, ArgumentKind::Positional)
                            });
                        },
                        "annotated_lambda" => out.push(argument(part, ArgumentKind::Block)),
                        _ => {}
                    }
                }
            }
            Bash => {
                let mut walk = call.walk();
                for a in call.children_by_field_name("argument", &mut walk) { out.push(argument(a, ArgumentKind::Positional)); }
            }
            _ => {}
        }
        out
    }

    /// How `node` is written, when it is the target of an assignment, an update or a declaration.
    fn write_of(&self, node: Node) -> Option<Write> {
        use Language::*;
        // Climb from the name to the whole target: `self.total`, `a.b.c`, `(a, b)`, `a[i]` (an element).
        let mut target = node;
        let mut element = false;
        while let Some(parent) = target.parent() {
            let climb = match parent.kind() {
                "attribute" => is_field(parent, "attribute", target),
                "member_expression" => is_field(parent, "property", target),
                "field_expression" | "field_access" => is_field(parent, "field", target),
                "call" if self.lang == Ruby => is_field(parent, "method", target),
                "scoped_identifier" => is_field(parent, "name", target),
                "navigation_suffix" | "directly_assignable_expression" => true,
                "navigation_expression" => last_named(parent).is_some_and(|s| s.id() == target.id()),
                "pattern_list" | "tuple_pattern" | "list_pattern" | "array_pattern" | "left_assignment_list" | "destructured_left_assignment"
                | "shorthand_property_identifier_pattern" | "object_pattern" | "pair_pattern" | "parenthesized_expression" => true,
                "subscript" | "subscript_expression" | "element_reference" | "array_access" | "index_expression" => {
                    let base = parent.child_by_field_name("value").or_else(|| parent.child_by_field_name("object"))
                        .or_else(|| parent.child_by_field_name("array")).or_else(|| parent.named_child(0));
                    let is_base = base.is_some_and(|b| b.id() == target.id());
                    element |= is_base;
                    is_base
                }
                _ => false,
            };
            if !climb { break; }
            target = parent;
        }
        let parent = target.parent()?;
        let plain = |write: Write| if element && write == Write::Assign { Write::Element } else { write };
        let operator = |node: Node| children(node).into_iter().find(|c| !c.is_named() && c.kind().ends_with('=')).map(|c| c.kind().to_owned());
        let update = |node: Node| children(node).into_iter().find(|c| matches!(c.kind(), "++" | "--")).map(|c| Write::Update(c.kind().to_owned()));
        match (self.lang, parent.kind()) {
            (Ruby, "assignment") | (Python, "assignment") | (Rust, "assignment_expression") | (JavaScript | TypeScript | Tsx, "assignment_expression")
                if is_field(parent, "left", target) => Some(plain(Write::Assign)),
            (Python, "for_statement") if is_field(parent, "left", target) => Some(Write::Assign),
            (Python, "named_expression") if is_field(parent, "name", target) => Some(Write::Assign),
            (Ruby, "operator_assignment") | (Python, "augmented_assignment") | (Rust, "compound_assignment_expr") | (JavaScript | TypeScript | Tsx, "augmented_assignment_expression")
                if is_field(parent, "left", target) => Some(Write::Update(parent.child_by_field_name("operator").map_or_else(|| "=".into(), |o| self.name(o)))),
            (Java, "assignment_expression") if is_field(parent, "left", target) => {
                let op = parent.child_by_field_name("operator").map(|o| self.name(o)).unwrap_or_default();
                Some(if op == "=" { plain(Write::Assign) } else { Write::Update(op) })
            }
            (Kotlin, "assignment") if parent.named_child(0).is_some_and(|c| c.id() == target.id()) => {
                let op = operator(parent).unwrap_or_default();
                Some(if op == "=" { plain(Write::Assign) } else { Write::Update(op) })
            }
            (JavaScript | TypeScript | Tsx, "update_expression") | (Java, "update_expression") | (Kotlin, "postfix_expression" | "prefix_expression") => update(parent),
            (Rust, "let_declaration") if is_field(parent, "pattern", target) => parent.child_by_field_name("value").map(|_| Write::Declare),
            (JavaScript | TypeScript | Tsx | Java, "variable_declarator") if is_field(parent, "name", target) => parent.child_by_field_name("value").map(|_| Write::Declare),
            (Kotlin, "variable_declaration") => {
                let declaration = parent.parent().filter(|p| p.kind() == "property_declaration")?;
                children(declaration).into_iter().any(|c| c.kind() == "=").then_some(Write::Declare)
            }
            (Bash, "variable_assignment") if is_field(parent, "name", target) => {
                let declared = parent.parent().is_some_and(|p| p.kind() == "declaration_command");
                let op = operator(parent).unwrap_or_default();
                Some(if op == "+=" { Write::Update(op) } else if declared { Write::Declare } else { Write::Assign })
            }
            (Bash, "command") if parent.child_by_field_name("argument").is_some() => {
                let name = parent.child_by_field_name("name").map(|n| self.name(n)).unwrap_or_default();
                (matches!(name.as_str(), "read" | "mapfile" | "readarray") && !self.name(target).starts_with('-')).then_some(Write::Input)
            }
            (Bash, "for_statement") if is_field(parent, "variable", target) => Some(Write::Assign),
            _ => None,
        }
    }

    /// The parameters of the function `name` declares.
    fn parameters(&self, name: Node) -> Option<Vec<Parameter>> {
        use Language::*;
        let parent = name.parent()?;
        let list = match (self.lang, parent.kind()) {
            (Ruby, "method" | "singleton_method") if is_field(parent, "name", name) => parent.child_by_field_name("parameters"),
            (Python, "function_definition") | (Rust, "function_item" | "function_signature_item") | (Java, "method_declaration" | "constructor_declaration")
            | (JavaScript | TypeScript | Tsx, "function_declaration" | "generator_function_declaration" | "method_definition" | "method_signature" | "abstract_method_signature" | "function_signature")
                if is_field(parent, "name", name) => parent.child_by_field_name("parameters"),
            (JavaScript | TypeScript | Tsx, "variable_declarator") if is_field(parent, "name", name) => {
                parent.child_by_field_name("value").filter(|v| matches!(v.kind(), "arrow_function" | "function_expression" | "function"))?.child_by_field_name("parameters")
            }
            (Kotlin, "function_declaration") => named_children(parent).into_iter().find(|c| c.kind() == "function_value_parameters"),
            (Bash, "function_definition") if is_field(parent, "name", name) => return Some(Vec::new()),
            _ => return None,
        };
        // A Ruby method without parameters has no list; so does a Python lambda-less stub.
        let Some(list) = list else { return Some(Vec::new()) };
        Some(self.parameter_list(list))
    }

    fn parameter_list(&self, list: Node) -> Vec<Parameter> {
        use Language::*;
        let field = |node: Node, field: &str| node.child_by_field_name(field).map(|n| self.name(n)).unwrap_or_default();
        let default = |node: Node, field: &str| node.child_by_field_name(field).map(|n| self.snippet(n));
        let p = |name: String, default: Option<String>, kind: ParameterKind| Parameter { name, default, kind };
        let mut out = Vec::new();
        // Python: after a bare `*`, parameters are keyword-only.
        let mut keyword_only = false;
        for item in named_children(list) {
            let first_named = item.named_child(0).map(|n| self.name(n)).unwrap_or_default();
            let parameter = match (self.lang, item.kind()) {
                (Ruby, "identifier") | (Python, "identifier") | (JavaScript | TypeScript | Tsx, "identifier") => {
                    Some(p(self.name(item), None, if keyword_only { ParameterKind::Keyword } else { ParameterKind::Positional }))
                }
                (Ruby, "optional_parameter") => Some(p(field(item, "name"), default(item, "value"), ParameterKind::Positional)),
                (Ruby, "keyword_parameter") => Some(p(field(item, "name"), default(item, "value"), ParameterKind::Keyword)),
                (Ruby, "splat_parameter") => Some(p(field(item, "name"), None, ParameterKind::Rest)),
                (Ruby, "hash_splat_parameter") => Some(p(field(item, "name"), None, ParameterKind::KeywordRest)),
                (Ruby, "block_parameter") => Some(p(field(item, "name"), None, ParameterKind::Block)),
                (Python, "typed_parameter") => Some(p(first_named, None, if keyword_only { ParameterKind::Keyword } else { ParameterKind::Positional })),
                (Python, "default_parameter" | "typed_default_parameter") => {
                    Some(p(field(item, "name"), default(item, "value"), if keyword_only { ParameterKind::Keyword } else { ParameterKind::Positional }))
                }
                (Python, "list_splat_pattern") => { keyword_only = true; Some(p(first_named, None, ParameterKind::Rest)) }
                (Python, "keyword_separator") => { keyword_only = true; None }
                (Python, "dictionary_splat_pattern") => Some(p(first_named, None, ParameterKind::KeywordRest)),
                (Rust, "parameter") => Some(p(field(item, "pattern"), None, ParameterKind::Positional)),
                (JavaScript | TypeScript | Tsx, "assignment_pattern") => Some(p(field(item, "left"), default(item, "right"), ParameterKind::Positional)),
                (JavaScript | TypeScript | Tsx, "rest_pattern") => Some(p(first_named, None, ParameterKind::Rest)),
                (JavaScript | TypeScript | Tsx, "object_pattern" | "array_pattern") => Some(p(self.snippet(item), None, ParameterKind::Positional)),
                (TypeScript | Tsx, "required_parameter" | "optional_parameter") => {
                    let pattern = item.child_by_field_name("pattern");
                    let rest = pattern.is_some_and(|n| n.kind() == "rest_pattern");
                    let name = pattern.map(|n| if rest { n.named_child(0).map(|c| self.name(c)).unwrap_or_default() } else { self.name(n) }).unwrap_or_default();
                    (name != "this").then(|| p(name, default(item, "value"), if rest { ParameterKind::Rest } else { ParameterKind::Positional }))
                }
                (Java, "formal_parameter") => Some(p(field(item, "name"), None, ParameterKind::Positional)),
                (Java, "spread_parameter") => {
                    let declarator = named_children(item).into_iter().find(|c| c.kind() == "variable_declarator");
                    Some(p(declarator.map(|d| field(d, "name")).unwrap_or_default(), None, ParameterKind::Rest))
                }
                (Kotlin, "parameter") => {
                    let vararg = item.prev_named_sibling().is_some_and(|m| m.kind() == "parameter_modifiers" && self.name(m).contains("vararg"));
                    Some(p(first_named, None, if vararg { ParameterKind::Rest } else { ParameterKind::Positional }))
                }
                _ => None,
            };
            if let Some(parameter) = parameter { out.push(parameter); }
            // Kotlin writes a default after its parameter: `parameter = value`.
            if self.lang == Kotlin && item.kind() != "parameter" && item.kind() != "parameter_modifiers"
                && item.prev_sibling().is_some_and(|s| s.kind() == "=") && let Some(last) = out.last_mut() {
                last.default = Some(self.snippet(item));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
