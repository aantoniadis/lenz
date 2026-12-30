//! Syntax highlighting: tree-sitter parses a document in the background, then its compact highlight
//! spans are kept instead of the much larger syntax tree. Painting only copies visible spans.
//! gpui-free and synchronous; mapping a [`Capture`] to a colour is the UI's job.
//!
//! Bundled grammars — all MIT, every crate depends only on `tree-sitter-language` so they share
//! the one `tree-sitter` 0.27 runtime. Each grammar's own highlight query is used, combined in the
//! order its upstream `tree-sitter.json` lists them (later patterns win on the same node).
//!
//! | Language | Crate | Licence | Query |
//! |---|---|---|---|
//! | Rust | [tree-sitter-rust 0.24.2](https://github.com/tree-sitter/tree-sitter-rust) | MIT | bundled + `@number` patch |
//! | C | [tree-sitter-c 0.24.2](https://github.com/tree-sitter/tree-sitter-c) | MIT | bundled |
//! | C++ | [tree-sitter-cpp 0.23.4](https://github.com/tree-sitter/tree-sitter-cpp) | MIT | C + C++ |
//! | Go | [tree-sitter-go 0.25.0](https://github.com/tree-sitter/tree-sitter-go) | MIT | bundled |
//! | Zig | [tree-sitter-zig 1.1.2](https://github.com/tree-sitter-grammars/tree-sitter-zig) | MIT | bundled |
//! | Blood | [tree-sitter-blood 5386830](https://github.com/anomalyco/tree-sitter-blood), in `vendor/` | MIT | upstream's |
//! | Rattle | Rust's, on a copy without what Rust does not have ([`rattle`]) | | Rust's |
//! | AnTT | [Rattle's own 3237c14](https://github.com/anthropics/rattle), in `vendor/` | Apache-2.0 | upstream's |
//! | Java | [tree-sitter-java 0.23.5](https://github.com/tree-sitter/tree-sitter-java) | MIT | bundled |
//! | Kotlin | [tree-sitter-kotlin-sg 0.4.1](https://github.com/ast-grep/tree-sitter-kotlin) | MIT | bundled |
//! | C# | [tree-sitter-c-sharp 0.23.5](https://github.com/tree-sitter/tree-sitter-c-sharp) | MIT | bundled |
//! | Python | [tree-sitter-python 0.25.0](https://github.com/tree-sitter/tree-sitter-python) | MIT | bundled |
//! | Ruby | [tree-sitter-ruby 0.23.1 + upstream ad907a6](https://github.com/tree-sitter/tree-sitter-ruby) | MIT | bundled; heredoc scanner fix from upstream |
//! | PHP | [tree-sitter-php 0.24.2](https://github.com/tree-sitter/tree-sitter-php) | MIT | bundled |
//! | Lua | [tree-sitter-lua 0.5.0](https://github.com/tree-sitter-grammars/tree-sitter-lua) | MIT | bundled |
//! | Bash | [tree-sitter-bash 0.25.1](https://github.com/tree-sitter/tree-sitter-bash) | MIT | bundled |
//! | JavaScript/JSX | [tree-sitter-javascript 0.25.0](https://github.com/tree-sitter/tree-sitter-javascript) | MIT | JS + JSX |
//! | TypeScript/TSX | [tree-sitter-typescript 0.23.2](https://github.com/tree-sitter/tree-sitter-typescript) | MIT | TS (+ JSX) + JS |
//! | HTML | [tree-sitter-html 0.23.2](https://github.com/tree-sitter/tree-sitter-html) | MIT | bundled |
//! | CSS | [tree-sitter-css 0.25.0](https://github.com/tree-sitter/tree-sitter-css) | MIT | bundled |
//! | JSON | [tree-sitter-json 0.24.8](https://github.com/tree-sitter/tree-sitter-json) | MIT | bundled |
//! | YAML | [tree-sitter-yaml 0.7.2](https://github.com/tree-sitter-grammars/tree-sitter-yaml) | MIT | bundled |
//! | TOML | [tree-sitter-toml-ng 0.7.0](https://github.com/tree-sitter-grammars/tree-sitter-toml) | MIT | bundled |
//! | SQL | [tree-sitter-sequel 0.3.13](https://github.com/derekstride/tree-sitter-sql) | MIT | bundled |
//! | Markdown | [tree-sitter-md 0.5.3](https://github.com/tree-sitter-grammars/tree-sitter-markdown) | MIT | blocks + paragraph inline offsets |
//! | Dockerfile | [tree-sitter-containerfile 0.9.2](https://github.com/wharflab/tree-sitter-containerfile) | MIT | bundled |
//! | Makefile | [tree-sitter-make 1.1.1](https://github.com/tree-sitter-grammars/tree-sitter-make) | MIT | bundled |
//! | XML | `xml-rs 0.8.29` validator and [`xml`] lexer | MIT | local |
//! | Jinja in SQL (dbt) | none: [`crate::jinja`]'s lexer | — | — |
//! | Environment files | none: [`env`]'s line lexer | — | — |
//!
//! Kotlin uses ast-grep's maintained fork of fwcd's grammar because `tree-sitter-kotlin` (0.3.8)
//! pins `tree-sitter < 0.23` and `tree-sitter-kotlin-ng` ships no highlight query.
//! Dockerfile uses wharflab's maintained fork of camdencheek's grammar (`tree-sitter-dockerfile`
//! 0.2.0 pins `tree-sitter 0.20`).
//!
//! Not done yet: injections (HTML/JS/CSS inside PHP, HTML `<script>`/`<style>`, code in Markdown
//! fences), and `locals` queries.

use std::{cmp::Reverse, ops::{ControlFlow, Range}, path::Path, sync::{mpsc, Arc, OnceLock}, time::{Duration, Instant}};

use tree_sitter::{ParseOptions, Parser, Query, QueryCursor, QueryCursorOptions, StreamingIterator, Tree};

mod blood_tests;
mod env;
mod jinja;
mod markdown;
mod json;
mod xml;
mod yaml_erb;
mod cpp_tests;
mod bats_tests;
mod go_tests;
mod java_tests;
mod kotlin_tests;
mod js_tests;
mod python_tests;
mod rattle;
mod ruby_tests;
mod rust_tests;

pub use go_tests::test_prefix as go_test_prefix;
pub use js_tests::APART as JS_APART;
pub use ruby_tests::{TestItem, TestItems, TestKind, TestStyle};
pub use blood_tests::namespace as blood_namespace;
pub use rust_tests::is_test_attribute as is_rust_test_attribute;

/// YAML holding ERB tags (Rails' `config/*.yml`) as a YAML language server should read it: the same text with each
/// tag masked so it parses as YAML, every offset and character position unchanged; `None` without tags.
pub fn yaml_erb_masked(text: &str) -> Option<String> { yaml_erb::masked(text) }

/// The byte ranges of the ERB tags in YAML text (see [`yaml_erb_masked`]).
pub fn yaml_erb_tags(text: &str) -> Vec<Range<usize>> {
    if !text.contains("<%") { return Vec::new(); }
    yaml_erb::tags(text).into_iter().map(|t| t.range).collect()
}

const HIGHLIGHT_CHUNK: usize = 256;

/// Check that `text` is well-formed XML with the bounded validator highlighting uses (no external entities are
/// resolved). `None` when `current` says the work is no longer wanted; the first problem otherwise.
pub fn check_xml(text: &str, current: &dyn Fn() -> bool) -> Option<Result<(), SyntaxError>> {
    xml::check(text, current)
}

/// How long one parse and its queries may hold a syntax worker. A 1.8 MB Rust file parses and highlights in about
/// 0.3 s; a document still unfinished after this is shown as plain text, with a limited syntax note.
const PARSE_LIMIT: Duration = Duration::from_secs(10);

/// In-progress matches a query cursor keeps; past it the earliest are dropped instead of growing without bound.
const MATCH_LIMIT: u32 = 1024;

/// `current`, until `limit` from now.
fn within(limit: Duration, current: &dyn Fn() -> bool) -> impl Fn() -> bool + '_ {
    let deadline = Instant::now() + limit;
    move || current() && Instant::now() < deadline
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    C,
    Cpp,
    Go,
    Zig,
    Blood,
    Rattle,
    /// The language of Rattle's contracts and proofs.
    Antt,
    Java,
    Kotlin,
    CSharp,
    Python,
    Ruby,
    Php,
    Lua,
    Bash,
    /// JavaScript including JSX.
    JavaScript,
    TypeScript,
    Tsx,
    Html,
    Xml,
    Css,
    Json,
    Yaml,
    Toml,
    Sql,
    Markdown,
    Dockerfile,
    Makefile,
    /// Dotenv-style `KEY=value` files (`.env`, `.env.local`, `app.env`…), highlighted by [`env`]'s lexer, not a grammar.
    Env,
}

impl Language {
    pub const ALL: [Language; 30] = [
        Self::Rust,
        Self::C,
        Self::Cpp,
        Self::Go,
        Self::Zig,
        Self::Blood,
        Self::Rattle,
        Self::Antt,
        Self::Java,
        Self::Kotlin,
        Self::CSharp,
        Self::Python,
        Self::Ruby,
        Self::Php,
        Self::Lua,
        Self::Bash,
        Self::JavaScript,
        Self::TypeScript,
        Self::Tsx,
        Self::Html,
        Self::Xml,
        Self::Css,
        Self::Json,
        Self::Yaml,
        Self::Toml,
        Self::Sql,
        Self::Markdown,
        Self::Dockerfile,
        Self::Makefile,
        Self::Env,
    ];
}

/// The semantic class of a highlighted span, mapped from the grammar's capture names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capture {
    Keyword,
    String,
    /// An escape sequence inside a string.
    Escape,
    Comment,
    DocComment,
    Number,
    Constant,
    /// `true`, `false`, `null`, `nil`, `None`…
    ConstantBuiltin,
    /// A function's declaration, or a built-in function.
    Function,
    /// A call: themes draw it apart from declarations, plain by default as in IntelliJ.
    FunctionCall,
    /// Rust `println!`, C macros.
    Macro,
    Type,
    /// Primitive types (`i32`, `int`, `string`).
    TypeBuiltin,
    Variable,
    /// `self`, `this`, `super`…
    VariableBuiltin,
    Parameter,
    Property,
    Operator,
    Punctuation,
    Tag,
    Attribute,
    Label,
    Module,
    Heading,
    Link,
    Strong,
    Emphasis,
}

/// What a document stopped at [`PARSE_LIMIT`] says, the same in every view that shows it.
pub const LIMIT_NOTE: &str = "Syntax limit: this file took too long to parse and is shown without highlighting";

/// One document's highlights. No syntax tree or duplicate source text survives the background job.
pub struct Parsed {
    offsets: Vec<usize>,
    spans: Vec<Span>,
    limited: bool,
}

struct Span {
    start: u32,
    end: u32,
    capture: Capture,
}

/// Only lives while a document's highlights are being built.
/// One line's highlighted byte ranges.
type LineSpans = Vec<(Range<usize>, Capture)>;

struct SyntaxTree<'a> {
    lang: Language,
    text: &'a str,
    /// [`crate::lines::line_starts`] of `text`.
    line_starts: Vec<usize>,
    tree: Tree,
    markdown: Vec<markdown::Inline>,
}

/// A file's language: by its name, else by its shebang. An extension that names a language wins over an environment
/// file's name, so `.env.sh` is Bash and `.env.json` JSON; any other `.env.*` name (`.env.local`, `.env.example`,
/// `.env.production.local`), `.env` itself, `*.env` and `.flaskenv` are environment files.
pub fn detect(path: &Path, first_line: &str) -> Option<Language> {
    by_name(&path.file_name()?.to_string_lossy()).or_else(|| by_shebang(first_line))
}

fn by_name(name: &str) -> Option<Language> {
    use Language::*;
    let name = name.to_ascii_lowercase();
    Some(match name.as_str() {
        "dockerfile" | "containerfile" => Dockerfile,
        "makefile" | "gnumakefile" | "bsdmakefile" => Makefile,
        // `*.lock` is not one format: only the TOML / JSON ones, by name.
        "cargo.lock" | "poetry.lock" | "uv.lock" | "pipfile" => Toml,
        "composer.lock" | "flake.lock" | "pipfile.lock" => Json,
        "gemfile" | "rakefile" | "guardfile" | "podfile" | "vagrantfile" | "brewfile" => Ruby,
        "pkgbuild" | "apkbuild" | ".bashrc" | ".bash_profile" | ".bash_aliases" | ".bash_logout" | ".profile"
        | ".zshrc" | ".zshenv" | ".zprofile" => Bash,
        ".flaskenv" => Env,
        _ if name.starts_with("dockerfile.") || name.starts_with("containerfile.") => Dockerfile,
        // `.env.local`, `.env.example`…: an environment file unless its last extension names a language.
        _ if name.starts_with(".env.") => return by_extension(&name).or(Some(Env)),
        _ => return by_extension(&name),
    })
}

/// The language a file name's last extension names (`env` included: `.env`, `app.env`).
fn by_extension(name: &str) -> Option<Language> {
    use Language::*;
    Some(match name.rsplit_once('.')?.1 {
        "rs" => Rust,
        "c" => C,
        // `.h` as C++: its grammar parses C headers too, C's can't parse C++ ones.
        "h" | "cc" | "cpp" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" | "ipp" | "inl" | "tpp" => Cpp,
        "go" => Go,
        "zig" | "zon" => Zig,
        "blood" => Blood,
        "rt" => Rattle,
        "antt" => Antt,
        "java" => Java,
        "kt" | "kts" => Kotlin,
        "cs" | "csx" => CSharp,
        "py" | "pyi" | "pyw" => Python,
        "rb" | "rake" | "gemspec" | "ru" => Ruby,
        "php" | "phtml" => Php,
        "lua" => Lua,
        "sh" | "bash" | "zsh" | "ksh" | "bats" => Bash,
        "js" | "mjs" | "cjs" | "jsx" => JavaScript,
        "ts" | "mts" | "cts" => TypeScript,
        "tsx" => Tsx,
        "html" | "htm" => Html,
        "xml" | "xhtml" | "xsd" | "xsl" | "xslt" | "xaml" | "config" | "plist" | "props" | "targets" | "resx" | "csproj" | "fsproj" | "vbproj" => Xml,
        "css" => Css,
        "json" | "jsonc" | "geojson" | "webmanifest" => Json,
        "yaml" | "yml" => Yaml,
        "toml" => Toml,
        "sql" => Sql,
        "md" | "markdown" | "mdown" | "mkd" => Markdown,
        "dockerfile" | "containerfile" => Dockerfile,
        "mk" | "mak" | "make" => Makefile,
        "env" => Env,
        _ => return None,
    })
}

/// `#!/bin/bash`, `#!/usr/bin/env -S python3 -u`, `#!/usr/bin/python3.12`…
fn by_shebang(first_line: &str) -> Option<Language> {
    use Language::*;
    let mut words = first_line.strip_prefix("#!")?.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|w| !w.starts_with('-') && !w.contains('='))?;
    }
    Some(match program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.') {
        "python" | "pypy" => Python,
        "bash" | "sh" | "zsh" | "ksh" | "dash" | "ash" | "bats" => Bash,
        "node" | "nodejs" => JavaScript,
        "ruby" => Ruby,
        "php" => Php,
        "lua" | "luajit" => Lua,
        "make" | "gmake" => Makefile,
        "blood" => Blood,
        _ => return None,
    })
}

struct Config {
    language: tree_sitter::Language,
    query: Query,
    /// Per capture index: `None` ignores it, `Some(None)` clears (`@none`), `Some(Some(c))` paints `c`.
    captures: Vec<Option<Option<Capture>>>,
}

/// Each grammar's call patterns again with `@function.call`, so a call draws apart from a declaration. They capture
/// the node the upstream pattern does, and come after it (the later pattern wins), but before built-in patterns that
/// should keep the function colour.
mod calls {
    pub const RUST: &str = "
(call_expression function: (identifier) @function.call)
(call_expression function: (field_expression field: (field_identifier) @function.call))
(call_expression function: (scoped_identifier \"::\" name: (identifier) @function.call))
(generic_function function: (identifier) @function.call)
(generic_function function: (scoped_identifier name: (identifier) @function.call))
(generic_function function: (field_expression field: (field_identifier) @function.call))";
    pub const C: &str = "
(call_expression function: (identifier) @function.call)
(call_expression function: (field_expression field: (field_identifier) @function.call))";
    pub const CPP: &str = "
(call_expression function: (qualified_identifier name: (identifier) @function.call))
(call_expression function: (template_function name: (identifier) @function.call))
(call_expression function: (qualified_identifier name: (template_function name: (identifier) @function.call)))
(call_expression function: (field_expression field: (template_method name: (field_identifier) @function.call)))";
    // Go's catch-all `(identifier) @variable` follows its function patterns, so declarations and built-ins are
    // repeated here, after it.
    /// Upstream paints a called member as a property.
    pub const BLOOD: &str = "
(call_expr function: (member_expr property: (identifier) @function.call))
(generic_call_expr function: (member_expr property: (identifier) @function.call))";
    pub const GO: &str = "
(function_declaration name: (identifier) @function)
(method_declaration name: (field_identifier) @function)
(call_expression function: (identifier) @function.call)
(call_expression function: (selector_expression field: (field_identifier) @function.call))
(call_expression
  function: (identifier) @function.builtin
  (#match? @function.builtin \"^(append|cap|close|complex|copy|delete|imag|len|make|new|panic|print|println|real|recover)$\"))";
    pub const JAVA: &str = "(method_invocation name: (identifier) @function.call)";
    pub const KOTLIN: &str = "
(call_expression . (simple_identifier) @function.call)
(call_expression (navigation_expression (navigation_suffix (simple_identifier) @function.call) . ))
";
    pub const C_SHARP: &str = "(invocation_expression (member_access_expression name: (identifier) @function.call))";
    pub const PYTHON: &str = "
(call function: (identifier) @function.call)
";
    // After the upstream `(attribute attribute: …) @property`, which would otherwise paint `a.meth()` a property; a
    // decorator's call keeps the decorator's colour.
    pub const PYTHON_METHODS: &str = "
(call function: (attribute attribute: (identifier) @function.call))
(decorator (call function: (identifier) @function))
(decorator (call function: (attribute attribute: (identifier) @function)))";
    pub const RUBY: &str = "
(call method: [(identifier) (constant)] @function.call)
";
    pub const PHP: &str = "
(function_call_expression function: [(qualified_name (name)) (relative_name (name)) (name)] @function.call)
(scoped_call_expression name: (name) @function.call)
(member_call_expression name: (name) @function.call)";
    const JAVASCRIPT: &str = "
(call_expression function: (identifier) @function.call)
(call_expression function: (member_expression property: (property_identifier) @function.call))
";

    /// `query` with `patch` inserted before `marker`, so the built-in patterns from there on still win.
    pub fn before(query: &'static str, marker: &str, patch: &'static str) -> Vec<&'static str> {
        match query.find(marker).and_then(|at| query.split_at_checked(at)) {
            Some((head, tail)) => vec![head, patch, tail],
            // A grammar update moved the marker: calls still draw apart, built-ins lose their colour (tests catch it).
            None => vec![query, patch],
        }
    }

    pub fn javascript() -> Vec<&'static str> {
        before(tree_sitter_javascript::HIGHLIGHT_QUERY, "; Special identifiers", JAVASCRIPT)
    }
}

/// The grammar and its compiled highlight query, built once per language (tens of ms); `None` for a language
/// without a grammar (environment and XML files, lexed locally).
fn config(lang: Language) -> Option<&'static Config> {
    use Language::*;
    static CONFIGS: [OnceLock<Option<Config>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    crate::syntax_arena::install();
    CONFIGS[lang as usize].get_or_init(|| {
        let (language, queries): (tree_sitter::Language, Vec<&str>) = match lang {
            // Patch: the bundled query captures numbers as `@constant.builtin` (like `true`).
            Rust | Rattle => (
                tree_sitter_rust::LANGUAGE.into(),
                vec![tree_sitter_rust::HIGHLIGHTS_QUERY, "[(integer_literal) (float_literal)] @number", calls::RUST],
            ),
            C => (tree_sitter_c::LANGUAGE.into(), vec![tree_sitter_c::HIGHLIGHT_QUERY, calls::C]),
            Cpp => (
                tree_sitter_cpp::LANGUAGE.into(),
                vec![tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY, calls::C, calls::CPP],
            ),
            Go => (tree_sitter_go::LANGUAGE.into(), vec![tree_sitter_go::HIGHLIGHTS_QUERY, calls::GO]),
            Zig => (tree_sitter_zig::LANGUAGE.into(), vec![tree_sitter_zig::HIGHLIGHTS_QUERY]),
            Blood => (tree_sitter_blood::LANGUAGE.into(), vec![tree_sitter_blood::HIGHLIGHTS_QUERY, calls::BLOOD]),
            Antt => (tree_sitter_antt::LANGUAGE.into(), vec![tree_sitter_antt::HIGHLIGHTS_QUERY]),
            Java => (tree_sitter_java::LANGUAGE.into(), vec![tree_sitter_java::HIGHLIGHTS_QUERY, calls::JAVA]),
            Kotlin => (
                tree_sitter_kotlin_sg::LANGUAGE.into(),
                calls::before(tree_sitter_kotlin_sg::HIGHLIGHTS_QUERY, "(call_expression\n\t. (simple_identifier) @function.builtin", calls::KOTLIN),
            ),
            CSharp => (tree_sitter_c_sharp::LANGUAGE.into(), vec![tree_sitter_c_sharp::HIGHLIGHTS_QUERY, calls::C_SHARP]),
            Python => (
                tree_sitter_python::LANGUAGE.into(),
                [calls::before(tree_sitter_python::HIGHLIGHTS_QUERY, "; Builtin functions", calls::PYTHON), vec![calls::PYTHON_METHODS]].concat(),
            ),
            Ruby => (
                tree_sitter_ruby::LANGUAGE.into(),
                calls::before(tree_sitter_ruby::HIGHLIGHTS_QUERY, "((identifier) @function.method.builtin", calls::RUBY),
            ),
            Php => (tree_sitter_php::LANGUAGE_PHP.into(), vec![tree_sitter_php::HIGHLIGHTS_QUERY, calls::PHP]),
            Lua => (tree_sitter_lua::LANGUAGE.into(), vec![tree_sitter_lua::HIGHLIGHTS_QUERY]),
            Bash => (tree_sitter_bash::LANGUAGE.into(), vec![tree_sitter_bash::HIGHLIGHT_QUERY]),
            JavaScript => (
                tree_sitter_javascript::LANGUAGE.into(),
                [calls::javascript(), vec![tree_sitter_javascript::JSX_HIGHLIGHT_QUERY]].concat(),
            ),
            TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                [vec![tree_sitter_typescript::HIGHLIGHTS_QUERY], calls::javascript()].concat(),
            ),
            Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                [
                    vec![tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY],
                    calls::javascript(),
                ].concat(),
            ),
            Html => (tree_sitter_html::LANGUAGE.into(), vec![tree_sitter_html::HIGHLIGHTS_QUERY]),
            Css => (tree_sitter_css::LANGUAGE.into(), vec![tree_sitter_css::HIGHLIGHTS_QUERY]),
            Json => (tree_sitter_json::LANGUAGE.into(), vec![tree_sitter_json::HIGHLIGHTS_QUERY, json::QUERY]),
            Yaml => (tree_sitter_yaml::LANGUAGE.into(), vec![tree_sitter_yaml::HIGHLIGHTS_QUERY]),
            Toml => (tree_sitter_toml_ng::LANGUAGE.into(), vec![tree_sitter_toml_ng::HIGHLIGHTS_QUERY]),
            Sql => (tree_sitter_sequel::LANGUAGE.into(), vec![tree_sitter_sequel::HIGHLIGHTS_QUERY]),
            Markdown => (tree_sitter_md::LANGUAGE.into(), vec![tree_sitter_md::HIGHLIGHT_QUERY_BLOCK, "(code_fence_content) @text.literal"]),
            Dockerfile => (tree_sitter_containerfile::LANGUAGE.into(), vec![tree_sitter_containerfile::HIGHLIGHTS_QUERY]),
            Makefile => (tree_sitter_make::LANGUAGE.into(), vec![tree_sitter_make::HIGHLIGHTS_QUERY]),
            Env | Xml => return None,
        };
        let mut query =
            Query::new(&language, &queries.join("\n")).unwrap_or_else(|e| panic!("{lang:?} highlight query: {e}"));
        // Ruby's query paints every identifier a method unless the scope check `#is-not? local` rules it out, which
        // this highlighter never runs: locals and parameter uses went function-coloured.
        for p in 0..query.pattern_count() {
            if lang == Ruby && query.property_predicates(p).iter().any(|(q, is)| !is && &*q.key == "local") {
                query.disable_pattern(p);
            }
        }
        let captures = query.capture_names().iter().map(|name| capture(name)).collect();
        Some(Config { language, query, captures })
    }).as_ref()
}

/// Map a tree-sitter capture name (`keyword.return`, `string.escape`…) onto the closed set.
fn capture(name: &str) -> Option<Option<Capture>> {
    use Capture::*;
    Some(Some(match name {
        "none" => return Some(None),
        "comment.documentation" | "comment.doc" => DocComment,
        "string.escape" | "escape" => Escape,
        "string.special.symbol" => Constant,
        "string.special.key" => Property,
        "constant.builtin" | "boolean" => ConstantBuiltin,
        "type.builtin" => TypeBuiltin,
        "type.qualifier" => Keyword,
        "variable.builtin" => VariableBuiltin,
        "variable.parameter" | "parameter" => Parameter,
        "variable.member" | "field" => Property,
        "function.macro" => Macro,
        "function.call" | "function.method.call" | "method.call" => FunctionCall,
        "text.title" | "markup.heading" => Heading,
        "text.uri" | "text.reference" | "markup.link" => Link,
        "text.literal" => String,
        _ => match name.split('.').next().unwrap_or_default() {
            "keyword" | "conditional" | "repeat" | "include" | "import" | "exception" | "storageclass" | "preproc" => {
                Keyword
            }
            "string" | "character" => String,
            "comment" => Comment,
            "number" | "float" => Number,
            "constant" => Constant,
            "function" | "method" => Function,
            "type" | "constructor" => Type,
            "variable" => Variable,
            "property" => Property,
            "operator" => Operator,
            "punctuation" | "delimiter" => Punctuation,
            "tag" => Tag,
            "attribute" => Attribute,
            "label" => Label,
            "module" | "namespace" => Module,
            _ => return None,
        },
    }))
}

#[cfg(test)]
pub fn parse(lang: Language, text: &str) -> Parsed {
    parse_while(lang, text.into(), || true).unwrap()
}

/// Called off the UI thread. Obsolete documents leave the queue (or stop parsing) promptly.
pub fn parse_while(lang: Language, text: Arc<str>, current: impl Fn() -> bool + Send + 'static) -> Option<Parsed> {
    parse_with(lang, text, Want::default(), current).map(|s| s.parsed)
}

/// As [`parse_while`], also returning the document's fold regions, found in the same tree.
pub fn parse_folded_while(lang: Language, text: Arc<str>, current: impl Fn() -> bool + Send + 'static) -> Option<(Parsed, Folds)> {
    parse_with(lang, text, Want { folds: true, declarations: false, ..Want::default() }, current).map(|s| (s.parsed, s.folds.unwrap_or_default()))
}

/// What a parse finds besides the highlight spans, from the same tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Want {
    pub folds: bool,
    /// Declarations, for languages that have them ([`has_declarations`]).
    pub declarations: bool,
    /// Runnable tests, for languages that have them ([`has_tests`]).
    pub tests: bool,
}

/// One syntax problem in document byte coordinates. No parser tree is retained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub range: Range<usize>,
    pub message: String,
    /// A checker resource/capability limit, not evidence that the document is malformed.
    pub limited: bool,
}

/// One parse's results: the spans, and what [`Want`] asked for.
pub struct Syntax {
    pub parsed: Parsed,
    pub folds: Option<Folds>,
    pub declarations: Option<Declarations>,
    /// Asked for with [`Want::tests`] in a language that has them; empty and limited when the parse stopped at its
    /// time limit.
    pub tests: Option<TestItems>,
    /// `None` when syntax checking is unsupported; an empty list means checked and clean.
    pub errors: Option<Vec<SyntaxError>>,
}

/// As [`parse_while`], also returning what `want` asks for, found in the same tree.
pub fn parse_with(lang: Language, text: Arc<str>, want: Want, current: impl Fn() -> bool + Send + 'static) -> Option<Syntax> {
    on_worker(move || parse_now(lang, &text, &current, want))
}

/// Run one parse job on the syntax pool and wait for its answer.
fn on_worker<R: Send + 'static>(job: impl FnOnce() -> Option<R> + Send + 'static) -> Option<R> {
    type Job = Box<dyn FnOnce() + Send>;
    // A small pool, so a merge's three panes or a comparison's two sides parse at once. Each worker hands its
    // freed tree back to the system after every parse, so an idle worker keeps no peak resident.
    static WORKERS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let workers = WORKERS.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(std::sync::Mutex::new(rx));
        let count = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, SYNTAX_WORKERS);
        for i in 0..count {
            let rx = rx.clone();
            std::thread::Builder::new().name(format!("lenz-highlight-{i}")).spawn(move || loop {
                let job = rx.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
                let Ok(job) = job else { break };
                job();
                release_freed_memory();
            }).expect("start syntax worker");
        }
        tx
    });
    let (tx, rx) = mpsc::sync_channel(1);
    let job: Job = Box::new(move || {
        // A panic while parsing (in an unwinding build) answers "nothing", and the worker lives on.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        let _ = tx.send(result.unwrap_or(None));
    });
    if workers.send(job).is_err() {
        return None; // no worker left: plain text, not a second panic
    }
    rx.recv().ok().flatten()
}

/// Parsers that may run at once: a three-way merge's panes.
const SYNTAX_WORKERS: usize = 3;

/// glibc keeps a freed syntax tree's pages in the worker's arena, so one parse of a large file stayed
/// resident for the life of the process. Hand them back after each parse, off the UI thread. It takes a few milliseconds:
/// for whoever drops many megabytes at once.
#[allow(unsafe_code)] // the one FFI call in the crate; see `lib.rs`
pub fn release_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only returns free heap pages to the kernel; no live allocation is touched.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn parse_now(lang: Language, text: &str, current: &dyn Fn() -> bool, want: Want) -> Option<Syntax> {
    parse_within(lang, text, current, want, PARSE_LIMIT)
}

/// [`parse_now`], giving the document plain text once it takes longer than `limit`.
fn parse_within(lang: Language, text: &str, current: &dyn Fn() -> bool, want: Want, limit: Duration) -> Option<Syntax> {
    let deadline = Instant::now() + limit;
    match parse_bounded(lang, text, &|| current() && Instant::now() < deadline, want) {
        None if current() && Instant::now() >= deadline => Some(Syntax {
            parsed: Parsed::limited_plain(text),
            folds: want.folds.then(Folds::default),
            declarations: tags(lang).filter(|_| want.declarations).map(|_| Declarations { items: Vec::new(), syntax_errors: true }),
            tests: (want.tests && has_tests(lang)).then(|| TestItems { limited: true, ..TestItems::default() }),
            errors: Some(vec![SyntaxError { range: 0..0, limited: true,
                message: LIMIT_NOTE.into() }]),
        }),
        syntax => syntax,
    }
}

fn parse_bounded(lang: Language, text: &str, current: &dyn Fn() -> bool, want: Want) -> Option<Syntax> {
    if !current() { return None; }
    if lang == Language::Yaml && crate::yaml::too_deep(text) {
        return Some(Syntax { parsed: Parsed::limited_plain(text), folds: want.folds.then(Folds::default), declarations: None, tests: None,
            errors: Some(vec![SyntaxError { range: 0..0, limited: true, message: "Syntax limit: nested too deep, shown without highlighting".into() }]) });
    }
    // YAML that Rails reads through ERB: its tags masked for the grammar, their Ruby highlighted as Ruby.
    if lang == Language::Yaml && let Some(found) = yaml_erb::parse(text, current, want, |l, t, w| parse_grammar(l, t, current, w)) {
        return found;
    }
    // SQL written with Jinja (dbt models): its tags masked for the grammar and painted from their own tokens.
    if lang == Language::Sql && let Some(found) = jinja::parse(text, current, want, |l, t, w| parse_grammar(l, t, current, w)) {
        return found;
    }
    if lang == Language::Rattle { return rattle::parse(text, |t| parse_grammar(lang, t, current, want)) }
    parse_grammar(lang, text, current, want)
}

/// What the grammar of `lang` reads for `text`, byte for byte as long.
fn grammar_text(lang: Language, text: &str) -> std::borrow::Cow<'_, str> {
    match lang {
        Language::Rattle => rattle::mask(text).text.into(),
        Language::Sql => crate::jinja::sql_masked(text).map_or_else(|| text.into(), Into::into),
        _ => text.into(),
    }
}

/// [`parse_now`] for the text as it is.
fn parse_grammar(lang: Language, text: &str, current: &dyn Fn() -> bool, want: Want) -> Option<Syntax> {
    if !current() { return None; }
    if lang == Language::Xml { return xml::parse(text, current, want); }
    // Environment files have no grammar, no tree and no declarations: their lexer gives the spans and folds.
    let Some(config) = config(lang) else {
        let lexed = env::lex(text, current)?;
        return Some(Syntax { parsed: lexed.parsed, folds: want.folds.then_some(lexed.folds), declarations: None, tests: None, errors: None });
    };
    let language = &config.language; // compiled outside the arena: queries outlive every parse
    let tags = if want.declarations { tags(lang) } else { None }; // the same, for the tags query
    // Declared before the parser, tree and query cursors, so it is dropped after all of them.
    let _arena = crate::syntax_arena::Scope::begin(text.len());
    let mut parser = Parser::new();
    parser.set_language(language).expect("grammar ABI is checked by tests");
    let json_pluses = if lang == Language::Json { json::exponent_pluses(text, current)? } else { Vec::new() };
    let mut progress = |_: &tree_sitter::ParseState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
    let tree = parser.parse_with_options(
        &mut |offset, _| if lang == Language::Json { json::input(text, &json_pluses, offset) } else { text.as_bytes().get(offset..).unwrap_or_default() },
        None,
        Some(ParseOptions::new().progress_callback(&mut progress)),
    )?;
    let line_starts = crate::lines::line_starts(text);
    let markdown = if lang == Language::Markdown { markdown::inline(text, &line_starts, &tree, current)? } else { Vec::new() };
    let syntax = SyntaxTree { lang, text, line_starts, tree, markdown };
    let n = syntax.line_starts.len();
    let mut parsed = Parsed { offsets: Vec::with_capacity(n + 1), spans: Vec::new(), limited: false };
    // Bound temporary query captures and per-byte paint; a full-file query can dwarf the tree.
    for start in (0..n).step_by(HIGHLIGHT_CHUNK) {
        if !current() { return None; }
        for line in syntax.spans(start..(start + HIGHLIGHT_CHUNK).min(n), current)? {
            parsed.offsets.push(parsed.spans.len());
            parsed.spans.extend(line.into_iter().map(|(r, capture)| Span { start: r.start as u32, end: r.end as u32, capture }));
        }
    }
    parsed.offsets.push(parsed.spans.len());
    let folds = if want.folds { Some(syntax.folds(current)?) } else { None };
    let tests = match lang {
        Language::Ruby if want.tests => Some(ruby_tests::find(text, &syntax.tree, current)?),
        Language::Go if want.tests => Some(go_tests::find(text, &syntax.tree, current)?),
        Language::Python if want.tests => Some(python_tests::find(text, &syntax.tree, current)?),
        Language::Java if want.tests => Some(java_tests::find(text, &syntax.tree, current)?),
        Language::Kotlin if want.tests => Some(kotlin_tests::find(text, &syntax.tree, current)?),
        Language::Blood if want.tests => Some(blood_tests::find(text, &syntax.tree, current)?),
        Language::Bash if want.tests => Some(bats_tests::find(text)),
        Language::Rattle if want.tests => Some(rattle::tests(text, &syntax.tree, current)?),
        Language::Rust if want.tests => Some(rust_tests::find(text, &syntax.tree, current)?),
        Language::Cpp if want.tests => Some(cpp_tests::find(text, &syntax.tree, current)?),
        Language::JavaScript | Language::TypeScript | Language::Tsx if want.tests => Some(js_tests::find(text, &syntax.tree, current)?),
        _ => None,
    };
    let declarations = match tags {
        Some(tags) => Some(declarations_in(tags, lang, text, &syntax.tree, current)?),
        None => None,
    };
    // CommonMark has no invalid documents: an error node there is the grammar's limit (an empty `- ` item), not the text's.
    let errors = Some(if lang == Language::Markdown { Vec::new() } else { syntax.errors(current)? });
    drop(syntax);
    parsed.spans.shrink_to_fit();
    Some(Syntax { parsed, folds, declarations, tests, errors })
}

impl Parsed {
    /// Shown as plain text because highlighting took longer than [`PARSE_LIMIT`] ([`LIMIT_NOTE`]).
    pub fn limited(&self) -> bool {
        self.limited
    }

    /// `text` as plain text, its highlighting stopped at [`PARSE_LIMIT`].
    pub fn limited_plain(text: &str) -> Parsed {
        Parsed { offsets: vec![0; crate::lines::line_starts(text).len() + 1], spans: Vec::new(), limited: true }
    }

    /// The note a view's per-file notices carry when any of its panes' highlights stopped at the limit.
    pub fn limit_note<'a>(panes: impl IntoIterator<Item = Option<&'a Parsed>>) -> Option<&'static str> {
        panes.into_iter().flatten().any(Parsed::limited).then_some(LIMIT_NOTE)
    }

    pub fn bytes(&self) -> usize {
        self.offsets.capacity() * size_of::<usize>() + self.spans.capacity() * size_of::<Span>()
    }

    /// A capture at one line-relative byte, without cloning the line's span list.
    pub fn capture_at(&self, line: usize, byte: usize) -> Option<Capture> {
        let from = *self.offsets.get(line)?;
        let to = *self.offsets.get(line.checked_add(1)?)?;
        let spans = self.spans.get(from..to)?;
        let at = spans.partition_point(|span| span.end as usize <= byte);
        spans.get(at).filter(|span| span.start as usize <= byte).map(|span| span.capture)
    }

    pub fn spans(&self, lines: Range<usize>) -> Vec<Vec<(Range<usize>, Capture)>> {
        let n = self.offsets.len() - 1;
        (lines.start.min(n)..lines.end.min(n)).map(|l| {
            self.spans[self.offsets[l]..self.offsets[l + 1]].iter()
                .map(|s| (s.start as usize..s.end as usize, s.capture)).collect()
        }).collect()
    }
}

impl SyntaxTree<'_> {
    /// For each line in `lines` (clamped to the text), the highlighted byte ranges within that
    /// line (excluding its `\n` / `\r\n`), sorted and non-overlapping; `None` once `current` says stop (a window
    /// holding one huge line is one query).
    pub fn spans(&self, lines: Range<usize>, current: &dyn Fn() -> bool) -> Option<Vec<LineSpans>> {
        let n = self.line_starts.len();
        let lines = lines.start.min(n)..lines.end.min(n);
        if lines.is_empty() {
            return Some(Vec::new());
        }
        let bounds: Vec<Range<usize>> = lines.clone().map(|l| self.line(l)).collect();
        let window = self.line_starts[lines.start]..self.line_starts.get(lines.end).copied().unwrap_or(self.text.len());

        let Some(cfg) = config(self.lang) else { return Some(vec![Vec::new(); lines.len()]) };
        let mut found = Vec::new();
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(MATCH_LIMIT);
        cursor.set_byte_range(window.clone());
        let mut progress = |_: &tree_sitter::QueryCursorState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
        let options = QueryCursorOptions::new().progress_callback(&mut progress);
        let mut captures = cursor.captures_with_options(&cfg.query, self.tree.root_node(), self.text.as_bytes(), options);
        while let Some((m, i)) = captures.next() {
            let c = m.captures()[*i];
            if let Some(paint) = cfg.captures[c.index as usize] {
                found.push((c.node.byte_range(), paint));
            }
        }
        drop(captures);
        if !current() { return None; }
        let first = self.markdown.partition_point(|span| span.end_before <= window.start);
        found.extend(self.markdown[first..].iter().take_while(|span| span.range.start < window.end)
            .filter(|span| span.range.end > window.start).map(|span| (span.range.clone(), Some(span.capture))));
        // tree-sitter-highlight's precedence: an inner node paints over its parent, and for the
        // same node the later pattern wins (captures arrive in pattern order; the sort is stable).
        found.sort_by_key(|(r, _)| (r.start, Reverse(r.end)));

        let mut paint: Vec<Vec<Option<Capture>>> = bounds.iter().map(|b| vec![None; b.len()]).collect();
        for (k, (range, capture)) in found.into_iter().enumerate() {
            if k % 4096 == 4095 && !current() { return None; }
            let first = self.line_starts.partition_point(|&s| s <= range.start) - 1;
            for l in first.max(lines.start)..lines.end {
                let b = &bounds[l - lines.start];
                if b.start >= range.end {
                    break;
                }
                let (s, e) = (range.start.max(b.start), range.end.min(b.end));
                if s < e {
                    paint[l - lines.start][s - b.start..e - b.start].fill(capture);
                }
            }
        }
        Some(paint.into_iter().map(runs).collect())
    }

    fn line(&self, l: usize) -> Range<usize> {
        crate::lines::line_range(self.text, &self.line_starts, l)
    }
}

/// Merge per-byte paint into runs.
fn runs(paint: Vec<Option<Capture>>) -> Vec<(Range<usize>, Capture)> {
    let mut out: Vec<(Range<usize>, Capture)> = Vec::new();
    for (i, p) in paint.into_iter().enumerate() {
        let Some(c) = p else { continue };
        match out.last_mut() {
            Some((r, last)) if r.end == i && *last == c => r.end += 1,
            _ => out.push((i..i + 1, c)),
        }
    }
    out
}

/// What a fold region holds: code, a run of comments, or a run of imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldKind {
    Block,
    Comment,
    Imports,
}

/// Lines `first..=last` (0-based) that fold into `first`; `closes`: the last line is only closing punctuation, so a
/// collapsed region can show it after its placeholder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fold {
    pub first: u32,
    pub last: u32,
    pub kind: FoldKind,
    pub closes: bool,
}

/// A document's fold regions, sorted by first line, at most one per first line (the outermost).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    pub regions: Vec<Fold>,
}

impl Folds {
    pub fn bytes(&self) -> usize {
        self.regions.capacity() * size_of::<Fold>()
    }

    /// The region starting on `line`.
    pub fn starting(&self, line: usize) -> Option<Fold> {
        let i = self.regions.partition_point(|f| (f.first as usize) < line);
        self.regions.get(i).filter(|f| f.first as usize == line).copied()
    }
}

/// Node kinds that import or include something, across the bundled grammars.
const IMPORT_KINDS: &[&str] = &[
    "use_declaration",
    "extern_crate_declaration",
    "import_statement",
    "import_from_statement",
    "future_import_statement",
    "import_declaration",
    "preproc_include",
    "using_directive",
    "import_header",
    "namespace_use_declaration",
];

/// Per node kind id of `lang`'s grammar: whether it is a comment or an import, built once (cheaper than comparing each
/// node's kind name).
fn run_kinds(lang: Language) -> &'static [Option<FoldKind>] {
    static KINDS: [OnceLock<Vec<Option<FoldKind>>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    KINDS[lang as usize].get_or_init(|| {
        let Some(config) = config(lang) else { return Vec::new() };
        let language = &config.language;
        (0..language.node_kind_count() as u16)
            .map(|id| {
                let kind = language.node_kind_for_id(id).unwrap_or_default();
                if kind.contains("comment") {
                    Some(FoldKind::Comment)
                } else if IMPORT_KINDS.contains(&kind) {
                    Some(FoldKind::Imports)
                } else {
                    None
                }
            })
            .collect()
    })
}

impl SyntaxTree<'_> {
    fn errors(&self, current: &dyn Fn() -> bool) -> Option<Vec<SyntaxError>> {
        let mut errors = Vec::new();
        let mut cursor = self.tree.walk();
        let mut seen = 0;
        loop {
            seen += 1;
            if seen % 256 == 0 && !current() { return None; }
            let node = cursor.node();
            if node.is_error() || node.is_missing() {
                errors.push(SyntaxError { range: node.byte_range(), message: if node.is_missing() {
                    format!("Missing {}", node.kind())
                } else { "Syntax error".into() }, limited: false });
                if errors.len() == 256 { break; }
            } else if node.has_error() && cursor.goto_first_child() { continue; }
            if cursor.goto_next_sibling() { continue; }
            loop {
                if !cursor.goto_parent() { return Some(errors); }
                if cursor.goto_next_sibling() { break; }
            }
        }
        Some(errors)
    }

    /// Every named node spanning two lines or more (the outermost per first line), with consecutive comment lines and
    /// consecutive import lines merged into one region each. `None` once `current` says the work is obsolete.
    fn folds(&self, current: &dyn Fn() -> bool) -> Option<Folds> {
        let mut found: Vec<Fold> = Vec::new();
        // Comments and imports, merged into runs afterwards: (first, last, kind).
        let mut runs: Vec<(u32, u32, FoldKind)> = Vec::new();
        let runs_by_kind = run_kinds(self.lang);
        let mut cursor = self.tree.walk();
        let mut seen = 0usize;
        'walk: loop {
            let node = cursor.node();
            seen += 1;
            if seen.is_multiple_of(4096) && !current() {
                return None;
            }
            let run = runs_by_kind.get(usize::from(node.kind_id())).copied().flatten();
            let first = node.start_position().row as u32;
            let end = node.end_position();
            // A node ending at a line's start (its line ending included) ends on the line before.
            let last = if end.column == 0 && end.row > 0 { end.row - 1 } else { end.row } as u32;
            // Not the root (depth 0): it spans the whole text.
            if node.is_named() && cursor.depth() > 0 {
                // A comment or import joins a run only when it starts its line (a trailing comment is part of the code).
                let leads = || self.text.get(self.line_starts[first as usize]..node.start_byte()).is_some_and(|b| b.trim().is_empty());
                match run {
                    Some(k) if leads() => runs.push((first, last, k)),
                    Some(_) => {}
                    None if last > first => found.push(Fold { first, last, kind: FoldKind::Block, closes: self.closes(last as usize) }),
                    None => {}
                }
            }
            // Comments and imports fold as a whole; a node on one line holds no region (nor a comment alone on a line).
            if run.is_none() && last > first && cursor.goto_first_child() {
                continue;
            }
            loop {
                if cursor.goto_next_sibling() {
                    continue 'walk;
                }
                if !cursor.goto_parent() {
                    break 'walk;
                }
            }
        }
        // Runs on consecutive lines of one kind merge; a single multi-line comment is a region on its own.
        runs.sort_unstable_by_key(|r| (r.0, r.1));
        let mut merged: Vec<(u32, u32, FoldKind)> = Vec::new();
        for r in runs {
            match merged.last_mut() {
                Some(m) if m.2 == r.2 && r.0 <= m.1 + 1 => m.1 = m.1.max(r.1),
                _ => merged.push(r),
            }
        }
        found.extend(merged.into_iter().filter(|r| r.1 > r.0).map(|(first, last, kind)| Fold { first, last, kind, closes: self.closes(last as usize) }));
        // The outermost region per first line: by first line, widest first, the first of each line kept.
        found.sort_unstable_by_key(|f| (f.first, Reverse(f.last)));
        found.dedup_by_key(|f| f.first);
        found.shrink_to_fit();
        Some(Folds { regions: found })
    }

    /// Whether line `l` holds only closing punctuation (`}`, `)`, `]`, then `;` or `,`) or `end`.
    fn closes(&self, l: usize) -> bool {
        let t = self.text.get(self.line(l)).unwrap_or_default().trim().trim_end_matches([';', ',']);
        t == "end" || (!t.is_empty() && t.chars().all(|c| matches!(c, '}' | ')' | ']')))
    }
}

/// Bracket and quote pairs whose inside is a selection step before the whole node.
const PAIRS: &[(&str, &str)] = &[("{", "}"), ("(", ")"), ("[", "]"), ("\"", "\""), ("'", "'"), ("`", "`"), ("string_start", "string_end")];

/// The ranges a selection grows through from `range`, smallest first: the word at a caret, a string's or bracketed
/// block's inside before the whole, then each enclosing node with a different range, up to the whole text. One parse
/// on the syntax pool, inside its arena; no tree outlives the call. `None` once `current` says the work is obsolete.
pub fn selection_steps_while(lang: Language, text: Arc<str>, range: Range<usize>, current: impl Fn() -> bool + Send + 'static) -> Option<Vec<Range<usize>>> {
    on_worker(move || steps_now(lang, &text, range, &within(PARSE_LIMIT, &current)))
}

fn steps_now(lang: Language, text: &str, range: Range<usize>, current: &dyn Fn() -> bool) -> Option<Vec<Range<usize>>> {
    if !current() {
        return None;
    }
    let range = range.start.min(text.len())..range.end.min(text.len());
    let mut out: Vec<Range<usize>> = Vec::new();
    // Kept only when it strictly holds the last step (or the starting range).
    let mut push = |r: Range<usize>| {
        let last = out.last().cloned().unwrap_or(range.clone());
        if r.start <= last.start && r.end >= last.end && r != last {
            out.push(r);
        }
    };
    // The word at, or just before, a caret.
    if range.is_empty() {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let (before, after) = (text.get(..range.start).unwrap_or_default(), text.get(range.start..).unwrap_or_default());
        let start = before.char_indices().rev().take_while(|(_, c)| word(*c)).last().map_or(range.start, |(i, _)| i);
        let end = after.char_indices().take_while(|(_, c)| word(*c)).last().map_or(range.start, |(i, c)| range.start + i + c.len_utf8());
        if start < end {
            push(start..end);
        }
    }
    // An environment file's steps come from its entries: a quoted value's inside, the value, the entry.
    let Some(config) = config(lang) else {
        if lang == Language::Env { env::steps(text, &range, current, &mut push)?; }
        push(0..text.len());
        return Some(out);
    };
    if lang == Language::Yaml && crate::yaml::too_deep(text) { push(0..text.len()); return Some(out); }
    let language = &config.language; // compiled outside the arena
    let text = &*grammar_text(lang, text);
    {
        // Declared before the parser and tree, so it is dropped after both.
        let _arena = crate::syntax_arena::Scope::begin(text.len());
        let mut parser = Parser::new();
        parser.set_language(language).ok()?;
        let json_pluses = if lang == Language::Json { json::exponent_pluses(text, current)? } else { Vec::new() };
        let mut progress = |_: &tree_sitter::ParseState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
        let tree = parser.parse_with_options(
            &mut |offset, _| if lang == Language::Json { json::input(text, &json_pluses, offset) } else { text.as_bytes().get(offset..).unwrap_or_default() },
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        )?;
        let mut node = tree.root_node().descendant_for_byte_range(range.start, range.end);
        while let Some(n) = node {
            let count = n.child_count();
            if count >= 2
                && let (Some(open), Some(close)) = (n.child(0), n.child(count - 1))
                && PAIRS.iter().any(|(a, b)| open.kind() == *a && close.kind() == *b)
                && open.end_byte() <= close.start_byte()
            {
                let inside = text.get(open.end_byte()..close.start_byte()).unwrap_or_default();
                let (s, e) = (open.end_byte() + inside.len() - inside.trim_start().len(), close.start_byte() - (inside.len() - inside.trim_end().len()));
                if s < e {
                    push(s..e);
                }
            }
            push(n.byte_range());
            node = n.parent();
        }
    }
    push(0..text.len());
    Some(out)
}

/// What a declaration is, by syntax. A syntactic candidate, not proof of what a reference resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclKind {
    Module,
    /// Struct, class, enum, object, type alias.
    Type,
    /// Trait, interface.
    Interface,
    Function,
    Method,
    /// A function or constant whose name starts with a capital letter in JS/TS (a UI component by convention).
    Component,
    Constant,
    Macro,
    /// An HTML element with an `id`.
    Element,
    /// A CSS rule's selectors.
    Selector,
    /// A Rust `impl` block, named by its header (`impl<T> Show for S`).
    Impl,
    /// A Markdown section, named by its heading; it runs to the next heading of the same or a higher level.
    Heading,
}

impl DeclKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Type => "type",
            Self::Interface => "interface",
            Self::Function => "function",
            Self::Method => "method",
            Self::Component => "component",
            Self::Constant => "constant",
            Self::Macro => "macro",
            Self::Element => "element",
            Self::Selector => "selector",
            Self::Impl => "impl",
            Self::Heading => "heading",
        }
    }
}

/// One declaration, compact: no tree, no copy of the source beyond its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub kind: DeclKind,
    /// The name as written, at most [`NAME_CHARS`] characters.
    pub name: Box<str>,
    /// Byte ranges of the name and of the whole declaration.
    pub name_range: Range<u32>,
    pub range: Range<u32>,
    /// The declaration's first and last source lines (0-based; a range ending at a line's start ends on the line before).
    pub first_line: u32,
    pub last_line: u32,
    /// Declarations enclosing this one.
    pub depth: u16,
    /// The innermost enclosing declaration's index in [`Declarations::items`].
    pub parent: Option<u32>,
    /// Its place among types, when it has one to tell (read only by [`declarations_with_supers_while`]).
    pub lineage: Option<Box<Lineage>>,
}

/// What a type declaration says about its place among types.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lineage {
    /// The supertypes it names.
    pub supers: Box<[Super]>,
    /// The namespace written before its own name: `Admin` in Ruby's `class Admin::Dog`.
    pub scope: Box<str>,
}

/// A supertype a declaration names (`class A < B`, `include M`, `impl T for S`), and whether it is an interface, trait
/// or mixin. Ruby keeps the name as written (`Admin::Base`); other languages keep its last segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Super {
    pub name: Box<str>,
    pub interface: bool,
}

impl Super {
    /// The name's last segment, which relations are keyed by.
    pub fn last(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or_default()
    }
}

impl Declaration {
    /// The supertypes it names.
    pub fn supers(&self) -> &[Super] {
        self.lineage.as_ref().map_or(&[], |l| &l.supers)
    }

    /// The namespace written before its name.
    pub fn scope(&self) -> &str {
        self.lineage.as_ref().map_or("", |l| &l.scope)
    }
}

impl Declaration {
    /// Memory this record holds, for index budgets.
    pub fn bytes(&self) -> usize {
        size_of::<Self>() + self.name.len() + self.lineage.as_ref().map_or(0, |l| size_of::<Lineage>() + l.scope.len()
            + l.supers.iter().map(|s| size_of::<Super>() + s.name.len()).sum::<usize>())
    }
}

/// A document's declarations, in source order, and whether its syntax had errors (so the list may be partial).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declarations {
    pub items: Vec<Declaration>,
    pub syntax_errors: bool,
}

/// Characters of a declaration's name kept.
pub const NAME_CHARS: usize = 120;

/// A node's first and last lines; an end at a line's start (after its newline) belongs to the line before.
fn lines_of(node: tree_sitter::Node<'_>) -> (u32, u32) {
    let (start, end) = (node.start_position(), node.end_position());
    let last = if end.column == 0 && end.row > start.row { end.row - 1 } else { end.row };
    (start.row as u32, last as u32)
}

/// One pinned header: the declaration's index in [`Declarations::items`], its first line, and the row (0 = top) it is
/// drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sticky {
    pub index: u32,
    pub line: u32,
    pub row: u32,
}

impl Declarations {
    /// The declarations containing byte `at`, outermost first.
    pub fn enclosing(&self, at: u32) -> Vec<&Declaration> {
        let start = self.items.partition_point(|d| d.range.start <= at).checked_sub(1);
        self.refs(self.chain(start, |d| d.range.start <= at && at < d.range.end))
    }

    /// The declarations spanning source line `line`, outermost first.
    pub fn enclosing_line(&self, line: u32) -> Vec<&Declaration> {
        self.refs(self.line_chain(line))
    }

    fn line_chain(&self, line: u32) -> Vec<u32> {
        let start = self.items.partition_point(|d| d.first_line <= line).checked_sub(1);
        self.chain(start, |d| d.first_line <= line && line <= d.last_line)
    }

    /// From item `at` up through its parents, the ones `holds` accepts, outermost first.
    fn chain(&self, at: Option<usize>, holds: impl Fn(&Declaration) -> bool) -> Vec<u32> {
        let mut out = Vec::new();
        let mut at = at.map(|i| i as u32);
        while let Some(i) = at {
            let Some(d) = self.items.get(i as usize) else { break };
            if holds(d) {
                out.push(i);
            }
            at = d.parent;
        }
        out.reverse();
        out
    }

    fn refs(&self, ids: Vec<u32>) -> Vec<&Declaration> {
        ids.into_iter().filter_map(|i| self.items.get(i as usize)).collect()
    }

    /// The headers to pin when `top` is the first shown line (`partial`: only its continuation rows are shown): the
    /// declarations around `top` whose first line is above it, outermost on row 0, at most `max`, innermost kept. A
    /// header whose scope ends within the stack moves up to end on its last line; one that would share a row with an
    /// outer header is dropped.
    pub fn sticky(&self, top: u32, partial: bool, max: usize) -> Vec<Sticky> {
        self.sticky_rows(top, partial, max, |line| line.saturating_sub(top))
    }

    /// As [`Declarations::sticky`], for a view that does not show every line below `top` on its own row (folds,
    /// wrapped lines): `row_of(line)` is the row (0 = top) where source line `line` starts, `u32::MAX` past the view.
    pub fn sticky_rows(&self, top: u32, partial: bool, max: usize, row_of: impl Fn(u32) -> u32) -> Vec<Sticky> {
        let ids: Vec<u32> = self
            .line_chain(top)
            .into_iter()
            .filter(|&i| self.items.get(i as usize).is_some_and(|d| d.last_line > d.first_line && (d.first_line < top || partial && d.first_line == top)))
            .collect();
        let mut out: Vec<Sticky> = Vec::with_capacity(ids.len().min(max));
        for (slot, &index) in ids.iter().skip(ids.len().saturating_sub(max)).enumerate() {
            let Some(d) = self.items.get(index as usize) else { continue };
            let row = (slot as u32).min(row_of(d.last_line));
            if out.last().is_some_and(|s| s.row >= row) {
                continue;
            }
            out.push(Sticky { index, line: d.first_line, row });
        }
        out
    }
}

/// Kotlin's definitions (from ast-grep's tags.scm, MIT, which the crate does not export).
const KOTLIN_TAGS: &str = r#"
(class_declaration "class" (type_identifier) @name) @definition.class
(class_declaration "interface" (type_identifier) @name) @definition.interface
(object_declaration (type_identifier) @name) @definition.class
(function_declaration (simple_identifier) @name) @definition.function
(source_file (property_declaration (variable_declaration (simple_identifier) @name)) @definition.constant)
(class_body (property_declaration (variable_declaration (simple_identifier) @name)) @definition.constant)
(enum_entry (simple_identifier) @name) @definition.constant
(type_alias (type_identifier) @name) @definition.type
(companion_object (type_identifier) @name) @definition.class
"#;
/// Blood's items, as its own outline lists them; a type's function is `fn Cart.total`.
const BLOOD_TAGS: &str = r#"
(namespace_item) @definition.module @name
(fn_item . (visibility)? . name: [(identifier) (raw_identifier)] @name . parameters: (_)) @definition.function
(fn_item name: (_) "." name: [(identifier) (raw_identifier)] @name) @definition.method
([(struct_item name: (_) @name) (enum_item name: (_) @name) (type_item name: (_) @name) (service_item name: (_) @name) (layer_item name: (_) @name) (bundle_item name: (_) @name)]) @definition.type
(trait_item name: (_) @name) @definition.interface
(const_item name: (_) @name) @definition.constant
(impl_item trait: (type_path) @name) @definition.impl
"#;
/// HTML elements with an `id`, by that id.
const HTML_TAGS: &str = "
(element (start_tag (attribute (attribute_name) @_attr (quoted_attribute_value (attribute_value) @name)) (#eq? @_attr \"id\"))) @definition.element
(element (self_closing_tag (attribute (attribute_name) @_attr (quoted_attribute_value (attribute_value) @name)) (#eq? @_attr \"id\"))) @definition.element
";
/// TypeScript `namespace` blocks, which the upstream tags query omits.
const TS_NAMESPACES: &str = "(internal_module name: (_) @name) @definition.module";
/// CSS rules, by their selectors.
const CSS_TAGS: &str = "(rule_set (selectors) @name) @definition.selector";
/// Rust `impl` blocks, which the upstream tags query omits, named by their header; and a trait's required methods
/// (signatures without a body), which implementations override.
const RUST_IMPLS: &str = "
(impl_item type: (_) @name) @definition.impl
(trait_item body: (declaration_list (function_signature_item name: (identifier) @name) @definition.method))
";
/// Markdown sections, by their heading's text.
const MARKDOWN_TAGS: &str = "
(section (atx_heading heading_content: (_) @name)) @definition.heading
(section (setext_heading heading_content: (_) @name)) @definition.heading
";

struct Tags {
    query: Query,
    name: u32,
    /// Per capture index: the kind a `@definition.*` capture declares.
    kinds: Vec<Option<DeclKind>>,
}

/// Whether [`declarations_while`] supports `lang`.
/// Whether a parse can list runnable tests ([`Want::tests`]): for the languages whose tests Lenz runs.
pub fn has_tests(lang: Language) -> bool {
    matches!(lang, Language::Ruby | Language::Go | Language::Rust | Language::Cpp | Language::Blood | Language::Rattle | Language::Python | Language::Java | Language::Kotlin | Language::Bash | Language::JavaScript | Language::TypeScript | Language::Tsx)
}

/// Whether [`declarations_with_supers_while`] reads supertypes for `lang`.
pub fn has_relations(lang: Language) -> bool {
    relations_query(lang).is_some()
}

pub fn has_declarations(lang: Language) -> bool {
    tags_queries(lang).is_some()
}

fn tags_queries(lang: Language) -> Option<&'static [&'static str]> {
    use Language::*;
    Some(match lang {
        Rust | Rattle => &[tree_sitter_rust::TAGS_QUERY, RUST_IMPLS],
        Python => &[tree_sitter_python::TAGS_QUERY],
        Ruby => &[tree_sitter_ruby::TAGS_QUERY],
        Java => &[tree_sitter_java::TAGS_QUERY],
        Kotlin => &[KOTLIN_TAGS],
        Blood => &[BLOOD_TAGS],
        Antt => &[tree_sitter_antt::TAGS_QUERY],
        JavaScript => &[tree_sitter_javascript::TAGS_QUERY],
        TypeScript | Tsx => &[tree_sitter_typescript::TAGS_QUERY, tree_sitter_javascript::TAGS_QUERY, TS_NAMESPACES],
        Html => &[HTML_TAGS],
        Css => &[CSS_TAGS],
        Markdown => &[MARKDOWN_TAGS],
        _ => return None,
    })
}

/// The tags query for `lang`, compiled once outside any syntax arena (it outlives every parse).
fn tags(lang: Language) -> Option<&'static Tags> {
    static TAGS: [OnceLock<Option<Tags>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    crate::syntax_arena::install();
    TAGS[lang as usize]
        .get_or_init(|| {
            let queries = tags_queries(lang)?;
            // A query that does not compile means no declarations for the language (a test checks they all do).
            let query = Query::new(&config(lang)?.language, &queries.join("\n")).ok()?;
            let name = query.capture_index_for_name("name")?;
            let kinds = query
                .capture_names()
                .iter()
                .map(|c| {
                    Some(match c.strip_prefix("definition.")? {
                        "module" | "namespace" => DeclKind::Module,
                        "class" | "type" | "enum" | "struct" | "union" => DeclKind::Type,
                        "interface" | "trait" => DeclKind::Interface,
                        "function" => DeclKind::Function,
                        "method" => DeclKind::Method,
                        "constant" => DeclKind::Constant,
                        "macro" => DeclKind::Macro,
                        "element" => DeclKind::Element,
                        "selector" => DeclKind::Selector,
                        "impl" => DeclKind::Impl,
                        "heading" => DeclKind::Heading,
                        _ => return None,
                    })
                })
                .collect();
            Some(Tags { query, name, kinds })
        })
        .as_ref()
}

/// A subtype–supertype pair written in source: `impl Show for S`, `trait Fancy: Show`, `class A(B)`,
/// `class A extends B implements I`, `class A : B(), I`, `class A < B` / `include M`. Byte ranges into the text:
/// each type's last plain name (`a::Show<T>` → `Show`) and the header it is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub sub: Range<usize>,
    pub sup: Range<usize>,
    /// The declaration or impl header holding the relation (to its body).
    pub site: Range<usize>,
    /// [`DeclKind::Impl`] for a Rust impl, [`DeclKind::Interface`] for a trait or interface, [`DeclKind::Module`] for
    /// a Ruby module, else [`DeclKind::Type`].
    pub sub_kind: DeclKind,
    /// [`DeclKind::Interface`] for a trait bound, an implemented interface or a mixin, else [`DeclKind::Type`].
    pub sup_kind: DeclKind,
}

const RUST_RELATIONS: &str = "
(impl_item
  trait: [(type_identifier) @sup.interface
          (scoped_type_identifier name: (type_identifier) @sup.interface)
          (generic_type type: [(type_identifier) @sup.interface (scoped_type_identifier name: (type_identifier) @sup.interface)])]
  type: [(type_identifier) @sub
         (scoped_type_identifier name: (type_identifier) @sub)
         (generic_type type: [(type_identifier) @sub (scoped_type_identifier name: (type_identifier) @sub)])
         (reference_type type: [(type_identifier) @sub
                                (scoped_type_identifier name: (type_identifier) @sub)
                                (generic_type type: [(type_identifier) @sub (scoped_type_identifier name: (type_identifier) @sub)])])]) @site
(trait_item
  name: (type_identifier) @sub
  bounds: (trait_bounds [(type_identifier) @sup.interface
                         (scoped_type_identifier name: (type_identifier) @sup.interface)
                         (generic_type type: [(type_identifier) @sup.interface (scoped_type_identifier name: (type_identifier) @sup.interface)])])) @site
";

const PYTHON_RELATIONS: &str = "
(class_definition
  name: (identifier) @sub
  superclasses: (argument_list [(identifier) @sup (attribute attribute: (identifier) @sup) (subscript value: [(identifier) @sup (attribute attribute: (identifier) @sup)])])) @site
";

const TS_RELATIONS: &str = "
([(class_declaration name: (type_identifier) @sub (class_heritage (extends_clause value: [(identifier) @sup (member_expression property: (property_identifier) @sup)])))
  (abstract_class_declaration name: (type_identifier) @sub (class_heritage (extends_clause value: [(identifier) @sup (member_expression property: (property_identifier) @sup)])))]) @site
([(class_declaration name: (type_identifier) @sub (class_heritage (implements_clause [(type_identifier) @sup.interface (generic_type name: [(type_identifier) @sup.interface (nested_type_identifier name: (type_identifier) @sup.interface)]) (nested_type_identifier name: (type_identifier) @sup.interface)])))
  (abstract_class_declaration name: (type_identifier) @sub (class_heritage (implements_clause [(type_identifier) @sup.interface (generic_type name: [(type_identifier) @sup.interface (nested_type_identifier name: (type_identifier) @sup.interface)]) (nested_type_identifier name: (type_identifier) @sup.interface)])))]) @site
(interface_declaration name: (type_identifier) @sub
  (extends_type_clause type: [(type_identifier) @sup.interface (generic_type name: [(type_identifier) @sup.interface (nested_type_identifier name: (type_identifier) @sup.interface)]) (nested_type_identifier name: (type_identifier) @sup.interface)])) @site
";

const JS_RELATIONS: &str = "
(class_declaration name: (identifier) @sub
  (class_heritage [(identifier) @sup (member_expression property: (property_identifier) @sup)])) @site
";

const JAVA_RELATIONS: &str = "
(class_declaration name: (identifier) @sub
  superclass: (superclass [(type_identifier) @sup (generic_type (type_identifier) @sup) (generic_type (scoped_type_identifier (type_identifier) @sup .)) (scoped_type_identifier (type_identifier) @sup .)])) @site
([(class_declaration name: (identifier) @sub
    interfaces: (super_interfaces (type_list [(type_identifier) @sup.interface (generic_type (type_identifier) @sup.interface) (generic_type (scoped_type_identifier (type_identifier) @sup.interface .)) (scoped_type_identifier (type_identifier) @sup.interface .)])))
  (enum_declaration name: (identifier) @sub
    interfaces: (super_interfaces (type_list [(type_identifier) @sup.interface (generic_type (type_identifier) @sup.interface) (generic_type (scoped_type_identifier (type_identifier) @sup.interface .)) (scoped_type_identifier (type_identifier) @sup.interface .)])))
  (record_declaration name: (identifier) @sub
    interfaces: (super_interfaces (type_list [(type_identifier) @sup.interface (generic_type (type_identifier) @sup.interface) (generic_type (scoped_type_identifier (type_identifier) @sup.interface .)) (scoped_type_identifier (type_identifier) @sup.interface .)])))]) @site
(interface_declaration name: (identifier) @sub
  (extends_interfaces (type_list [(type_identifier) @sup.interface (generic_type (type_identifier) @sup.interface) (generic_type (scoped_type_identifier (type_identifier) @sup.interface .)) (scoped_type_identifier (type_identifier) @sup.interface .)]))) @site
";

const KOTLIN_RELATIONS: &str = "
([(class_declaration (type_identifier) @sub (delegation_specifier [(constructor_invocation [(user_type (type_identifier) @sup .) (user_type (type_identifier) @sup . (type_arguments) .)]) (user_type (type_identifier) @sup.interface .) (user_type (type_identifier) @sup.interface . (type_arguments) .)]))
  (object_declaration (type_identifier) @sub (delegation_specifier [(constructor_invocation [(user_type (type_identifier) @sup .) (user_type (type_identifier) @sup . (type_arguments) .)]) (user_type (type_identifier) @sup.interface .) (user_type (type_identifier) @sup.interface . (type_arguments) .)]))]) @site
";

const RUBY_RELATIONS: &str = "
(class name: [(constant) @sub (scope_resolution name: (constant) @sub)]
  superclass: (superclass [(constant) @sup (scope_resolution name: (constant) @sup)])) @site
(class name: [(constant) @sub (scope_resolution name: (constant) @sub)]
  body: (body_statement (call method: (identifier) @_include arguments: (argument_list [(constant) @sup.interface (scope_resolution name: (constant) @sup.interface)]) (#eq? @_include \"include\")))) @site
(module name: [(constant) @sub (scope_resolution name: (constant) @sub)]
  body: (body_statement (call method: (identifier) @_include arguments: (argument_list [(constant) @sup.interface (scope_resolution name: (constant) @sup.interface)]) (#eq? @_include \"include\")))) @site
";

struct Relations {
    query: Query,
    sub: u32,
    sup: u32,
    sup_interface: u32,
    site: u32,
}

fn relations_query(lang: Language) -> Option<&'static str> {
    use Language::*;
    Some(match lang {
        Rust | Rattle => RUST_RELATIONS,
        Python => PYTHON_RELATIONS,
        TypeScript | Tsx => TS_RELATIONS,
        JavaScript => JS_RELATIONS,
        Java => JAVA_RELATIONS,
        Kotlin => KOTLIN_RELATIONS,
        Ruby => RUBY_RELATIONS,
        _ => return None,
    })
}

/// The relations query for `lang`, compiled once outside any syntax arena.
fn relations(lang: Language) -> Option<&'static Relations> {
    static RELATIONS: [OnceLock<Option<Relations>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    crate::syntax_arena::install();
    RELATIONS[lang as usize]
        .get_or_init(|| {
            let query = Query::new(&config(lang)?.language, relations_query(lang)?).ok()?;
            let index = |name: &str| query.capture_index_for_name(name);
            let (sub, sup, site) = (index("sub")?, index("sup").unwrap_or(u32::MAX), index("site")?);
            let sup_interface = index("sup.interface").unwrap_or(u32::MAX);
            Some(Relations { query, sub, sup, sup_interface, site })
        })
        .as_ref()
}

/// Whether [`type_relations_while`] supports `lang`.
pub fn has_type_relations(lang: Language) -> bool {
    relations(lang).is_some()
}

/// `text`'s subtype–supertype pairs, parsed on the syntax pool inside its arena; `None` when `lang` has none, or
/// once `current` says the work is obsolete.
pub fn type_relations_while(lang: Language, text: Arc<str>, current: impl Fn() -> bool + Send + 'static) -> Option<Vec<Relation>> {
    relations(lang)?;
    on_worker(move || relations_now(lang, &text, &within(PARSE_LIMIT, &current)))
}

fn relations_now(lang: Language, text: &str, current: &dyn Fn() -> bool) -> Option<Vec<Relation>> {
    let rel = relations(lang)?;
    if !current() {
        return None;
    }
    let text = &*grammar_text(lang, text);
    let _arena = crate::syntax_arena::Scope::begin(text.len());
    let mut parser = Parser::new();
    parser.set_language(&config(lang)?.language).ok()?;
    let mut progress = |_: &tree_sitter::ParseState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
    let tree = parser.parse_with_options(&mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(), None, Some(ParseOptions::new().progress_callback(&mut progress)))?;
    relations_in(rel, text, &tree, current)
}

/// The relations in `tree`, a parse of `text`; `None` once `current` says the work is obsolete.
fn relations_in(rel: &Relations, text: &str, tree: &tree_sitter::Tree, current: &dyn Fn() -> bool) -> Option<Vec<Relation>> {
    let mut out = Vec::new();
    {
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(MATCH_LIMIT);
        let mut progress = |_: &tree_sitter::QueryCursorState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
        let mut matches = cursor.matches_with_options(&rel.query, tree.root_node(), text.as_bytes(), QueryCursorOptions::new().progress_callback(&mut progress));
        while let Some(m) = matches.next() {
            let node = |index: u32| m.captures().iter().find(|c| c.index == index).map(|c| c.node);
            let (Some(sub), Some(site)) = (node(rel.sub), node(rel.site)) else { continue };
            if site.kind() == "impl_item" {
                // `impl !Send for S` says S is not one; in `impl<T> Show for T` the type is any type, not a declaration.
                let mut walk = site.walk();
                let negative = site.children(&mut walk).any(|c| c.kind() == "!");
                let name = sub.utf8_text(text.as_bytes()).ok();
                let blanket = site.child_by_field_name("type_parameters").is_some_and(|params| {
                    let mut walk = params.walk();
                    params.named_children(&mut walk).filter_map(|p| p.child_by_field_name("name")).any(|n| n.utf8_text(text.as_bytes()).ok() == name)
                });
                if negative || blanket {
                    continue;
                }
            }
            let (sup, sup_kind) = match (node(rel.sup), node(rel.sup_interface)) {
                (Some(n), _) => (n, DeclKind::Type),
                (None, Some(n)) => (n, DeclKind::Interface),
                (None, None) => continue,
            };
            let mut walk = site.walk();
            let interface_kw = site.children(&mut walk).any(|c| c.kind() == "interface");
            let sub_kind = match site.kind() {
                "impl_item" => DeclKind::Impl,
                "trait_item" | "interface_declaration" => DeclKind::Interface,
                "module" => DeclKind::Module,
                _ if interface_kw => DeclKind::Interface,
                _ => DeclKind::Type,
            };
            // The header: the site up to its body.
            let mut walk = site.walk();
            let body = site.child_by_field_name("body").or_else(|| site.children(&mut walk).find(|c| c.kind().ends_with("body") || c.kind() == "declaration_list"));
            let site = site.start_byte()..body.map_or(site.end_byte(), |b| b.start_byte());
            out.push(Relation { sub: sub.byte_range(), sup: sup.byte_range(), site, sub_kind, sup_kind });
        }
    }
    out.sort_by_key(|r| (r.sup.start, r.sub.start));
    out.dedup();
    current().then_some(out)
}

/// `text`'s declarations, parsed on the syntax pool inside its arena; `None` when `lang` has none, or once `current`
/// says the work is obsolete.
pub fn declarations_while(lang: Language, text: Arc<str>, current: impl Fn() -> bool + Send + 'static) -> Option<Declarations> {
    tags(lang)?;
    on_worker(move || declarations_now(lang, &text, &within(PARSE_LIMIT, &current), false))
}

/// [`declarations_while`], each declaration with the supertypes it names, read from the same parse (the project index's
/// relations: who extends, includes or implements what).
pub fn declarations_with_supers_while(lang: Language, text: Arc<str>, current: impl Fn() -> bool + Send + 'static) -> Option<Declarations> {
    tags(lang)?;
    on_worker(move || declarations_now(lang, &text, &within(PARSE_LIMIT, &current), true))
}

fn declarations_now(lang: Language, text: &str, current: &dyn Fn() -> bool, supers: bool) -> Option<Declarations> {
    let tags = tags(lang)?;
    // compiled here, before the arena: a query compiled inside it would be freed with the tree
    let rel = if supers { relations(lang) } else { None };
    if !current() {
        return None;
    }
    let language = &config(lang)?.language;
    let text = &*grammar_text(lang, text);
    // Declared before the parser, tree and query cursors, so it is dropped after all of them.
    let _arena = crate::syntax_arena::Scope::begin(text.len());
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    let mut progress = |_: &tree_sitter::ParseState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
    let tree = parser.parse_with_options(
        &mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut progress)),
    )?;
    let mut found = declarations_in(tags, lang, text, &tree, current)?;
    if let Some(rel) = rel {
        attach_supers(&mut found.items, relations_in(rel, text, &tree, current)?, text, lang == Language::Ruby);
    }
    Some(found)
}

/// Each relation's supertype on the declaration it is written in: the innermost one starting where the relation's
/// site does (a class, module, trait or impl), else the one whose name is the relation's subtype. With `scoped` (Ruby,
/// whose namespaces are declarations), supertypes keep their written namespace and types the one before their name.
fn attach_supers(items: &mut [Declaration], relations: Vec<Relation>, text: &str, scoped: bool) {
    let mut lineage: Vec<Lineage> = vec![Lineage::default(); items.len()];
    // where declarations start (the innermost wins) and where their names do
    let mut sites = std::collections::HashMap::new();
    let mut names = std::collections::HashMap::new();
    for (i, d) in items.iter().enumerate() {
        sites.insert(d.range.start as usize, i);
        names.entry(d.name_range.start as usize).or_insert(i);
    }
    for r in relations {
        let start = if scoped { r.sup.start - written_scope(text, r.sup.start).len() } else { r.sup.start };
        let Some(name) = text.get(start..r.sup.end) else { continue };
        let Some(&at) = sites.get(&r.site.start).or_else(|| names.get(&r.sub.start)) else { continue };
        let sup = Super { name: name.chars().filter(|c| !c.is_whitespace()).take(NAME_CHARS).collect::<String>().into(), interface: r.sup_kind == DeclKind::Interface };
        if !lineage[at].supers.contains(&sup) { lineage[at].supers = lineage[at].supers.iter().cloned().chain([sup]).collect(); }
    }
    for (d, mut l) in items.iter_mut().zip(lineage) {
        if scoped && matches!(d.kind, DeclKind::Module | DeclKind::Type) {
            let scope = written_scope(text, d.name_range.start as usize);
            l.scope = scope.strip_suffix("::").unwrap_or(scope).into();
        }
        if l != Lineage::default() { d.lineage = Some(Box::new(l)); }
    }
}

/// The `A::B::` path written right before byte `at` (empty when none), a leading `::` included.
fn written_scope(text: &str, at: usize) -> &str {
    let mut start = at;
    while let Some(before) = text.get(..start).and_then(|t| t.strip_suffix("::")) {
        let segment = before.len() - before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_').len();
        start -= 2 + segment;
        if segment == 0 { break; }
    }
    text.get(start..at).unwrap_or_default()
}

/// The declarations in `tree`, a parse of `text`; `None` once `current` says the work is obsolete.
fn declarations_in(tags: &Tags, lang: Language, text: &str, tree: &tree_sitter::Tree, current: &dyn Fn() -> bool) -> Option<Declarations> {
    let mut found: Vec<Declaration> = Vec::new();
    {
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(MATCH_LIMIT);
        let mut progress = |_: &tree_sitter::QueryCursorState| if current() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) };
        let mut matches = cursor.matches_with_options(&tags.query, tree.root_node(), text.as_bytes(), QueryCursorOptions::new().progress_callback(&mut progress));
        let mut seen = 0usize;
        while let Some(m) = matches.next() {
            seen += 1;
            if seen.is_multiple_of(4096) && !current() {
                return None;
            }
            let (Some(name), Some((decl, kind))) = (
                m.captures().iter().find(|c| c.index == tags.name).map(|c| c.node.byte_range()),
                m.captures().iter().find_map(|c| tags.kinds[c.index as usize].map(|k| (c.node, k))),
            ) else {
                continue;
            };
            // Rust's upstream query calls every function in a `{ … }` item list a method; only `impl` and `trait`
            // bodies hold methods (a `mod` body holds functions).
            let kind = match (lang, kind) {
                (Language::Rust | Language::Rattle, DeclKind::Method)
                    if decl.parent().and_then(|list| list.parent()).is_some_and(|owner| !matches!(owner.kind(), "impl_item" | "trait_item")) =>
                {
                    DeclKind::Function
                }
                _ => kind,
            };
            let (first_line, last_line) = lines_of(decl);
            let name = match kind {
                // The header up to the body: `impl<T> Show for S`.
                DeclKind::Impl => decl.start_byte()..decl.child_by_field_name("body").or_else(|| decl.children(&mut decl.walk()).find(|c| c.kind() == "{")).map_or(decl.end_byte(), |b| b.start_byte()),
                _ => name,
            };
            let decl = decl.byte_range();
            // Headings and impl headers carry surrounding spaces: their name range covers the trimmed text, and the name
            // joins the header's lines with single spaces. Other names stay as written.
            let header = matches!(kind, DeclKind::Impl | DeclKind::Heading);
            let Some(raw) = text.get(name.clone()) else { continue };
            let lead = if header { raw.len() - raw.trim_start().len() } else { 0 };
            let name = name.start + lead..name.start + lead + if header { raw.trim().len() } else { raw.len() };
            let Some(name_text) = text.get(name.clone()) else { continue };
            let name_text: String = if header { name_text.split_whitespace().collect::<Vec<_>>().join(" ") } else { name_text.to_owned() };
            let name_text: Box<str> = name_text.chars().take(NAME_CHARS).collect::<String>().into();
            // JS/TS components: capitalised function or constant declarations, by convention.
            let component = matches!(lang, Language::JavaScript | Language::TypeScript | Language::Tsx)
                && matches!(kind, DeclKind::Function | DeclKind::Constant)
                && name_text.starts_with(|c: char| c.is_uppercase());
            found.push(Declaration {
                kind: if component { DeclKind::Component } else { kind },
                name: name_text,
                name_range: name.start as u32..name.end as u32,
                range: decl.start as u32..decl.end as u32,
                first_line,
                last_line,
                depth: 0,
                parent: None,
                lineage: None,
            });
        }
    }
    // a query stopped part way found only some of them
    if !current() { return None; }
    let syntax_errors = tree.root_node().has_error();
    // Source order; one record per name (combined queries may match a declaration twice); nesting depth and parent.
    found.sort_by_key(|d| (d.name_range.start, d.name_range.end));
    found.dedup_by(|b, a| a.name_range == b.name_range);
    found.sort_by_key(|d| (d.range.start, std::cmp::Reverse(d.range.end)));
    let mut open: Vec<(u32, u32)> = Vec::new();
    for (i, d) in found.iter_mut().enumerate() {
        open.retain(|&(end, _)| end > d.range.start);
        d.depth = open.len() as u16;
        d.parent = open.last().map(|&(_, p)| p);
        open.push((d.range.end, i as u32));
    }
    found.shrink_to_fit();
    Some(Declarations { items: found, syntax_errors })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_nested_past_its_scanner_is_plain_text() {
        let deep: std::sync::Arc<str> = "- ".repeat(5_000).into();
        let syntax = parse_with(Language::Yaml, deep.clone(), Want { folds: true, ..Want::default() }, || true).unwrap();
        assert!(syntax.parsed.limited() && syntax.errors.is_some_and(|e| e.len() == 1 && e[0].limited));
        assert_eq!(selection_steps_while(Language::Yaml, deep.clone(), 0..0, || true).unwrap().last(), Some(&(0..deep.len())));
    }

    /// A dropped parse tree must leave the process, on every platform: tree-sitter builds ~90 MiB
    /// of nodes for a 100k-line file, and libmalloc kept about half of that charged after the
    /// first teardown of concurrent parses (macOS 27, 2026-10-11) until a later parse reused it.
    #[test]
    fn syntax_errors_are_bounded_byte_ranges_and_missing_nodes() {
        for (lang, text) in [(Rust, "fn main() {}"), (Json, "{\"x\": 1}"), (Xml, "<root/>")] {
            assert!(parse_with(lang, text.into(), Want::default(), || true).unwrap().errors.unwrap().is_empty());
        }
        let syntax = parse_with(Json, "{\"x\": }".into(), Want::default(), || true).unwrap();
        let errors = syntax.errors.unwrap();
        assert!(!errors.is_empty());
        assert!(errors.iter().all(|e| e.range.end <= 7));
        let many = (0..1000).map(|_| "let = ;\n").collect::<String>();
        let syntax = parse_with(Rust, many.into(), Want::default(), || true).unwrap();
        assert!(syntax.errors.unwrap().len() <= 256);
        assert!(parse_with(Env, "A=1".into(), Want::default(), || true).unwrap().errors.is_none());
        // Every Markdown text is a document; the grammar errs on an empty last item with no line break after it.
        for text in ["- one\n- ", "1. one\n2. ", "- [ ] a\n- [ ] "] {
            assert_eq!(parse_with(Markdown, text.into(), Want::default(), || true).unwrap().errors, Some(Vec::new()), "{text:?}");
        }
    }

    #[test]
    fn xml_detection_highlights_and_folds_are_xml_specific() {
        for name in ["pom.xml", "App.config", "view.xaml", "transform.xslt", "schema.xsd", "page.xhtml", "Info.plist"] {
            let language = detect(Path::new(name), "");
            assert_eq!(format!("{language:?}"), "Some(Xml)", "{name}");
        }
        let text = "<ns:Root xmlns:ns=\"urn:test\">\n  <ns:Child attr='é'/>\n</ns:Root>";
        let lang = detect(Path::new("a.xml"), "").unwrap();
        let syntax = parse_with(lang, text.into(), Want { folds: true, declarations: false, ..Want::default() }, || true).unwrap();
        assert_eq!(syntax.parsed.capture_at(0, 1), Some(Capture::Tag));
        assert_eq!(syntax.parsed.capture_at(1, 12), Some(Capture::Attribute));
        assert_eq!(syntax.folds.unwrap().regions, vec![Fold { first: 0, last: 2, kind: FoldKind::Block, closes: true }]);
    }

    #[test]
    #[ignore = "process-wide memory: other tests skew it; scripts/ci-local.sh runs it alone"]
    fn concurrent_parses_return_the_trees_memory_to_the_system() {
        let text: Arc<str> = (0..60_000).map(|i| format!("fn compute_{i}(a: u32) -> u32 {{ a + {i} }} // {i}\n")).collect::<String>().into();
        let _warm = parse(Rust, "fn a() {}\n"); // compile the query outside the measurement
        let before = crate::memory_probe::footprint_mib().expect("memory probe");
        let threads: Vec<_> = (0..2).map(|_| { let t = text.clone(); std::thread::spawn(move || parse_while(Rust, t, || true).unwrap()) }).collect();
        let parsed: Vec<Parsed> = threads.into_iter().map(|h| h.join().unwrap()).collect();
        let held = crate::memory_probe::footprint_mib().unwrap();
        let spans_mib = parsed.iter().map(Parsed::bytes).sum::<usize>() as f64 / (1024.0 * 1024.0);
        drop(parsed);
        std::thread::sleep(std::time::Duration::from_millis(50)); // workers release after replying
        let after = crate::memory_probe::footprint_mib().unwrap();
        // Concurrent tests add noise of a few MiB; without the arena this retained over 100 MiB.
        assert!(after - before < 24.0, "retained {:.1} MiB after two parses (held {:.1} with the spans, spans {spans_mib:.1})", after - before, held - before);
    }
    /// Declaration extraction parses inside the same arena: its tree leaves the process too, and only the compact
    /// records stay.
    #[test]
    #[ignore = "process-wide memory: other tests skew it; scripts/ci-local.sh runs it alone"]
    fn declaration_extraction_returns_the_trees_memory_to_the_system() {
        let text: Arc<str> = (0..60_000).map(|i| format!("pub fn compute_{i}(a: u32) -> u32 {{ a + {i} }}\n")).collect::<String>().into();
        let _warm = declarations_while(Rust, "fn a() {}\n".into(), || true);
        let before = crate::memory_probe::footprint_mib().expect("memory probe");
        let found = declarations_while(Rust, text, || true).unwrap();
        assert_eq!(found.items.len(), 60_000);
        let records = found.items.iter().map(Declaration::bytes).sum::<usize>() as f64 / (1024.0 * 1024.0);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let after = crate::memory_probe::footprint_mib().unwrap();
        assert!(after - before < records + 16.0, "retained {:.1} MiB for {records:.1} MiB of records", after - before);
    }
    /// Fold regions come from the highlight parse inside its arena: the tree leaves the process, only the compact
    /// regions stay.
    #[test]
    #[ignore = "process-wide memory: other tests skew it; scripts/ci-local.sh runs it alone"]
    fn fold_parses_return_the_trees_memory_to_the_system() {
        let text: Arc<str> = (0..60_000).map(|i| format!("fn compute_{i}(a: u32) -> u32 {{\n    a + {i}\n}}\n")).collect::<String>().into();
        let _warm = parse_folded_while(Rust, "fn a() {\n}\n".into(), || true);
        let before = crate::memory_probe::footprint_mib().expect("memory probe");
        let (parsed, folds) = parse_folded_while(Rust, text, || true).unwrap();
        assert_eq!(folds.regions.len(), 60_000);
        let kept = (parsed.bytes() + folds.bytes()) as f64 / (1024.0 * 1024.0);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let after = crate::memory_probe::footprint_mib().unwrap();
        assert!(after - before < kept + 16.0, "retained {:.1} MiB for {kept:.1} MiB of spans and regions", after - before);
    }
    /// Selection steps parse inside the arena too: repeated expansions keep only their short chains.
    #[test]
    #[ignore = "process-wide memory: other tests skew it; scripts/ci-local.sh runs it alone"]
    fn selection_steps_return_the_trees_memory_to_the_system() {
        let text: Arc<str> = (0..60_000).map(|i| format!("fn compute_{i}(a: u32) -> u32 {{\n    (a + {i}) * 2\n}}\n")).collect::<String>().into();
        let _warm = selection_steps_while(Rust, "fn a() {}\n".into(), 3..3, || true);
        let before = crate::memory_probe::footprint_mib().expect("memory probe");
        for at in [100, 500_000, 1_500_000] {
            assert!(selection_steps_while(Rust, text.clone(), at..at, || true).is_some_and(|s| s.len() < 64));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        let after = crate::memory_probe::footprint_mib().unwrap();
        assert!(after - before < 16.0, "retained {:.1} MiB after three expansions", after - before);
    }
    use Capture::{Comment, Escape, Function, Heading, Keyword, Number, Property, Tag, TypeBuiltin};
    use Language::*;

    fn d(path: &str, first: &str) -> Option<Language> {
        detect(Path::new(path), first)
    }

    #[test]
    fn detects_by_extension() {
        let table = [
            ("src/main.rs", Some(Rust)),
            ("a.c", Some(C)),
            ("a.h", Some(Cpp)),
            ("a.cpp", Some(Cpp)),
            ("a.hpp", Some(Cpp)),
            ("a.cc", Some(Cpp)),
            ("a.go", Some(Go)),
            ("a.zig", Some(Zig)),
            ("package.blood", Some(Blood)),
            ("lib.rt", Some(Rattle)),
            ("Lib.antt", Some(Antt)),
            ("A.java", Some(Java)),
            ("a.kt", Some(Kotlin)),
            ("build.gradle.kts", Some(Kotlin)),
            ("a.cs", Some(CSharp)),
            ("a.py", Some(Python)),
            ("a.pyi", Some(Python)),
            ("a.rb", Some(Ruby)),
            ("a.php", Some(Php)),
            ("a.lua", Some(Lua)),
            ("a.sh", Some(Bash)),
            ("a.bash", Some(Bash)),
            ("a.js", Some(JavaScript)),
            ("a.mjs", Some(JavaScript)),
            ("a.jsx", Some(JavaScript)),
            ("a.ts", Some(TypeScript)),
            ("a.mts", Some(TypeScript)),
            ("a.tsx", Some(Tsx)),
            ("a.html", Some(Html)),
            ("a.htm", Some(Html)),
            ("a.css", Some(Css)),
            ("a.json", Some(Json)),
            ("a.yaml", Some(Yaml)),
            ("a.yml", Some(Yaml)),
            ("a.toml", Some(Toml)),
            ("a.sql", Some(Sql)),
            ("README.md", Some(Markdown)),
            ("a.markdown", Some(Markdown)),
            ("rules.mk", Some(Makefile)),
            ("app.dockerfile", Some(Dockerfile)),
            ("A.RS", Some(Rust)),
            ("a.txt", None),
            ("a", None),
            ("a.rs.orig", None),
        ];
        for (path, want) in table {
            assert_eq!(d(path, ""), want, "{path}");
        }
    }

    #[test]
    fn detects_by_file_name() {
        let table = [
            ("Dockerfile", Some(Dockerfile)),
            ("docker/Dockerfile.dev", Some(Dockerfile)),
            ("Containerfile", Some(Dockerfile)),
            ("Makefile", Some(Makefile)),
            ("makefile", Some(Makefile)),
            ("GNUmakefile", Some(Makefile)),
            ("Cargo.lock", Some(Toml)),
            ("poetry.lock", Some(Toml)),
            ("uv.lock", Some(Toml)),
            ("composer.lock", Some(Json)),
            ("flake.lock", Some(Json)),
            ("yarn.lock", None),
            ("Gemfile.lock", None),
            ("Gemfile", Some(Ruby)),
            ("Rakefile", Some(Ruby)),
            ("PKGBUILD", Some(Bash)),
            (".bashrc", Some(Bash)),
            (".zshrc", Some(Bash)),
        ];
        for (path, want) in table {
            assert_eq!(d(path, ""), want, "{path}");
        }
    }

    /// Environment files by name; an extension naming a language wins (the explicit choice), and a direnv `.envrc` is
    /// a shell script direnv runs, not data, so it is left as it was (plain text).
    #[test]
    fn detects_environment_files_by_name() {
        let table = [
            (".env", Some(Env)),
            ("app/.env", Some(Env)),
            (".ENV", Some(Env)),
            (".env.local", Some(Env)),
            (".env.example", Some(Env)),
            (".env.production.local", Some(Env)),
            (".env.development", Some(Env)),
            ("docker.env", Some(Env)),
            ("prod.ENV", Some(Env)),
            (".flaskenv", Some(Env)),
            (".env.sh", Some(Bash)),
            (".env.json", Some(Json)),
            (".env.d.ts", Some(TypeScript)),
            (".env.yaml", Some(Yaml)),
            (".envrc", None),
            ("env", None),
            (".environment", None),
            ("env.txt", None),
        ];
        for (path, want) in table {
            assert_eq!(d(path, ""), want, "{path}");
        }
        // The name wins over a shebang, as for every language.
        assert_eq!(d(".env", "#!/bin/bash"), Some(Env));
        assert!(!has_declarations(Env) && !has_type_relations(Env), "nothing in an environment file is indexed");
    }

    /// The background parse path (spans, folds, no declarations) and selection steps for an environment file.
    #[test]
    fn environment_files_parse_fold_and_expand_without_a_grammar() {
        let src = "# a\n# b\nKEY=\"x\ny\"\n";
        let syntax = parse_with(Env, src.into(), Want { folds: true, declarations: true, ..Want::default() }, || true).unwrap();
        assert!(syntax.declarations.is_none());
        assert_eq!(syntax.folds.unwrap().regions.iter().map(|f| (f.first, f.last)).collect::<Vec<_>>(), [(0, 1), (2, 3)]);
        assert_eq!(tokens(&syntax.parsed, src, 2), vec![("KEY".to_string(), Property), ("=".to_string(), Capture::Operator), ("\"x".to_string(), Capture::String)]);
        let at = src.find('x').unwrap();
        let steps = selection_steps_while(Env, src.into(), at..at, || true).unwrap();
        let shown: Vec<_> = steps.iter().map(|r| &src[r.clone()]).collect();
        assert_eq!(shown, ["x", "x\ny", "\"x\ny\"", "KEY=\"x\ny\"", src]);
        assert!(parse_with(Env, src.into(), Want::default(), || false).is_none(), "obsolete work stops");
    }

    #[test]
    fn detects_by_shebang_only_as_fallback() {
        let table = [
            ("#!/usr/bin/env python3", Some(Python)),
            ("#!/usr/bin/python3.12 -u", Some(Python)),
            ("#!/usr/bin/env -S python3 -u", Some(Python)),
            ("#!/bin/bash", Some(Bash)),
            ("#!/bin/sh -e", Some(Bash)),
            ("#! /usr/bin/env zsh", Some(Bash)),
            ("#!/usr/bin/env node", Some(JavaScript)),
            ("#!/usr/bin/env ruby", Some(Ruby)),
            ("#!/usr/bin/env blood", Some(Blood)),
            ("#!/usr/bin/env php", Some(Php)),
            ("#!/usr/bin/env lua", Some(Lua)),
            ("#!/usr/bin/make -f", Some(Makefile)),
            ("#!/usr/bin/env perl", None),
            ("# just a comment", None),
            ("", None),
        ];
        for (first, want) in table {
            assert_eq!(d("bin/tool", first), want, "{first}");
        }
        // The file name wins over the shebang.
        assert_eq!(d("tool.rb", "#!/bin/bash"), Some(Ruby));
    }

    #[test]
    fn every_grammar_loads_and_its_query_compiles() {
        for lang in Language::ALL {
            // `config` panics with the query error if a query does not compile; only environment files have none.
            match config(lang) {
                Some(config) => assert!(!config.captures.is_empty(), "{lang:?}"),
                None => assert!(matches!(lang, Env | Xml)),
            }
            parse(lang, "x\n");
        }
    }

    #[test]
    fn every_language_highlights_a_keyword_or_literal() {
        let samples = [
            (Rust, "pub struct A;", "pub", Keyword),
            (C, "return 0;", "return", Keyword),
            (Cpp, "class A {};", "class", Keyword),
            (Go, "package main", "package", Keyword),
            (Zig, "const x = 1;", "const", Keyword),
            (Blood, "pub fn main() {}", "fn", Keyword),
            (Rattle, "pub fn main() {}", "fn", Keyword),
            (Antt, "open import std.List", "open", Keyword),
            (Java, "class A {}", "class", Keyword),
            (Kotlin, "fun main() {}", "fun", Keyword),
            (CSharp, "class A {}", "class", Keyword),
            (Python, "import os", "import", Keyword),
            (Ruby, "def f; end", "def", Keyword),
            (Php, "<?php echo 1;", "echo", Keyword),
            (Lua, "local x = 1", "local", Keyword),
            (Bash, "if true; then :; fi", "if", Keyword),
            (JavaScript, "const a = <div/>;", "const", Keyword),
            (TypeScript, "interface A {}", "interface", Keyword),
            (Tsx, "const a = <div/>;", "const", Keyword),
            (Html, "<p class=\"a\">", "p", Tag),
            (Xml, "<p attr=\"a\"/>", "p", Tag),
            (Css, "a { color: red; }", "color", Property),
            (Json, "{\"a\": 1}", "1", Number),
            (Yaml, "a: 1", "1", Number),
            (Toml, "a = 1", "1", Number),
            (Sql, "SELECT 1", "SELECT", Keyword),
            (Markdown, "# T\n", "T", Heading),
            (Dockerfile, "FROM alpine", "FROM", Keyword),
            (Makefile, "ifdef X\nendif", "ifdef", Keyword),
            (Env, "export A=1", "export", Keyword),
        ];
        for (lang, src, token, capture) in samples {
            let got = tokens(&parse(lang, src), src, 0);
            assert!(has(&got, token, capture), "{lang:?}: {got:?}");
        }
    }

    #[test]
    fn every_language_survives_empty_unicode_crlf_and_lossy_text() {
        let samples = ["", "\n", "é \u{FFFD}\u{FFFD} 日本 🦀\r\n\"\u{FFFD}\r\n", "\r\n\r\n", "(\u{FFFD}"];
        for lang in Language::ALL {
            for src in samples {
                let p = parse(lang, src);
                let starts = crate::lines::line_starts(src);
                let spans = p.spans(0..starts.len());
                assert_eq!(spans.len(), starts.len(), "{lang:?} {src:?}");
                for (l, line) in spans.iter().enumerate() {
                    let r = crate::lines::line_range(src, &starts, l);
                    let text = &src[r.clone()];
                    for (span, _) in line {
                        assert!(span.end <= text.len() && text.is_char_boundary(span.start) && text.is_char_boundary(span.end), "{lang:?} {src:?} line {l}: {span:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn lossy_decoded_crlf_text_highlights_in_source_coordinates() {
        let decoded = crate::encoding::decode(b"// \xFF\r\nfn caf\xC3\xA9() {}\r\n", Some("utf-8"));
        assert!(decoded.lossy);
        let src = decoded.text.as_str();
        let p = parse(Rust, src);
        assert_eq!(tokens(&p, src, 0), vec![("// \u{FFFD}".to_string(), Comment)]);
        assert!(has(&tokens(&p, src, 1), "café", Function), "{:?}", tokens(&p, src, 1));
    }


    fn decls(lang: Language, src: &str) -> (Vec<(DeclKind, String, u16)>, bool) {
        let d = declarations_while(lang, src.into(), || true).unwrap();
        for x in &d.items {
            assert_eq!(&src[x.name_range.start as usize..x.name_range.end as usize], &*x.name, "{lang:?}: the name range is the name");
            assert!(x.range.start <= x.name_range.start && x.name_range.end <= x.range.end, "{lang:?}: {x:?}");
        }
        (d.items.into_iter().map(|x| (x.kind, x.name.into(), x.depth)).collect(), d.syntax_errors)
    }

    fn decl(found: &[(DeclKind, String, u16)], kind: DeclKind, name: &str, depth: u16) -> bool {
        found.iter().any(|(k, n, d)| *k == kind && n == name && *d == depth)
    }

    fn sticky_names(lang: Language, src: &str, top: u32, partial: bool) -> Vec<(String, u32, u32)> {
        let s = parse_with(lang, src.into(), Want { folds: false, declarations: true, ..Want::default() }, || true).unwrap();
        let d = s.declarations.unwrap();
        d.sticky(top, partial, 5).iter().map(|k| (d.items[k.index as usize].name.to_string(), k.line, k.row)).collect()
    }

    #[test]
    fn other_names_keep_their_text_as_written() {
        let (found, _) = decls(Css, ".wide,\n.tall { color: red }\n");
        assert!(decl(&found, DeclKind::Selector, ".wide,\n.tall", 0), "{found:?}");
    }

    #[test]
    fn rust_impl_blocks_are_declarations_that_hold_their_methods() {
        let src = "struct S;\nimpl<T> Show for S {\n    fn show(&self) {\n        1;\n    }\n}\n";
        let (found, _) = decls(Rust, src);
        assert!(decl(&found, DeclKind::Impl, "impl<T> Show for S", 0), "{found:?}");
        assert!(decl(&found, DeclKind::Method, "show", 1), "{found:?}");
    }

    #[test]
    fn markdown_headings_nest_by_level() {
        let src = "# One\n\ntext\n\n## Two\n\nmore\n\n# Three\n";
        let (found, _) = decls(Markdown, src);
        assert!(decl(&found, DeclKind::Heading, "One", 0), "{found:?}");
        assert!(decl(&found, DeclKind::Heading, "Two", 1), "{found:?}");
        assert!(decl(&found, DeclKind::Heading, "Three", 0), "{found:?}");
    }

    #[test]
    fn a_header_sticks_once_its_first_line_scrolls_past() {
        let src = "mod m {\n    fn f() {\n        a;\n        b;\n    }\n}\n";
        assert_eq!(sticky_names(Rust, src, 0, false), vec![], "the top line is the header itself");
        assert_eq!(sticky_names(Rust, src, 0, true), vec![("m".into(), 0, 0)], "wrapped continuation rows of the header");
        assert_eq!(sticky_names(Rust, src, 2, false), vec![("m".into(), 0, 0), ("f".into(), 1, 1)]);
    }

    #[test]
    fn a_header_is_pushed_up_by_its_scopes_end() {
        let src = "mod m {\n    fn f() {\n        a;\n    }\n    fn g() {}\n}\n";
        // Top line 3 is f's closing line: f would move up to row 3 - 3 = 0, which m holds, so f is dropped.
        assert_eq!(sticky_names(Rust, src, 3, false), vec![("m".into(), 0, 0)]);
        assert_eq!(sticky_names(Rust, src, 2, false), vec![("m".into(), 0, 0), ("f".into(), 1, 1)]);
    }

    #[test]
    fn deep_nesting_keeps_the_innermost_five() {
        let mut src = String::new();
        for i in 0..7 {
            src += &format!("{}mod m{i} {{\n", "    ".repeat(i));
        }
        src += &format!("{}x;\n", "    ".repeat(7)).repeat(10); // a body taller than the stack, so no header is pushed up
        for i in (0..7).rev() {
            src += &format!("{}}}\n", "    ".repeat(i));
        }
        let names: Vec<String> = sticky_names(Rust, &src, 7, false).into_iter().map(|(n, _, _)| n).collect();
        assert_eq!(names, ["m2", "m3", "m4", "m5", "m6"]);
    }

    #[test]
    fn enclosing_walks_outermost_first() {
        let src = "mod m {\n    fn f() {\n        a;\n    }\n}\n";
        let s = parse_with(Rust, src.into(), Want { folds: false, declarations: true, ..Want::default() }, || true).unwrap();
        let d = s.declarations.unwrap();
        let at = src.find("a;").unwrap() as u32;
        let names: Vec<&str> = d.enclosing(at).iter().map(|x| &*x.name).collect();
        assert_eq!(names, ["m", "f"]);
        assert_eq!(d.enclosing_line(2).len(), 2);
        assert!(d.enclosing(0).iter().map(|x| &*x.name).eq(["m"]));
    }

    #[test]
    fn declarations_are_off_unless_asked_and_crlf_lines_count() {
        let src = "mod m {\r\n    fn f() {\r\n        a;\r\n    }\r\n}\r\n";
        let off = parse_with(Rust, src.into(), Want { folds: true, declarations: false, ..Want::default() }, || true).unwrap();
        assert!(off.declarations.is_none() && off.folds.is_some());
        assert_eq!(sticky_names(Rust, src, 2, false), vec![("m".into(), 0, 0), ("f".into(), 1, 1)]);
    }

    #[test]
    fn rust_modules_types_traits_and_functions_nest() {
        let src = "mod outer {\n    pub struct Café;\n    pub trait Greet { fn hi(&self); }\n    impl Café { pub fn new() -> Self { Café } }\n    fn helper() {}\n}\nmacro_rules! m { () => {} }\nfn helper() {}\n";
        let (found, errors) = decls(Rust, src);
        assert!(!errors);
        assert!(decl(&found, DeclKind::Module, "outer", 0));
        assert!(decl(&found, DeclKind::Type, "Café", 1), "{found:?}");
        assert!(decl(&found, DeclKind::Interface, "Greet", 1));
        assert!(decl(&found, DeclKind::Impl, "impl Café", 1) && decl(&found, DeclKind::Method, "new", 2), "an impl holds its methods: {found:?}");
        assert!(decl(&found, DeclKind::Function, "helper", 1) && decl(&found, DeclKind::Function, "helper", 0), "duplicate names stay apart");
        assert!(decl(&found, DeclKind::Macro, "m", 0));
    }

    #[test]
    fn blood_declarations() {
        let (all, _) = decls(Blood, "namespace shop.cart\n\npub struct Cart {\n  size: u64\n}\nenum Kind { Tea, Milk }\ntrait Show { fn show(s: Self) -> u64 }\nimpl Show for Cart {\n  fn show(s: Self) -> u64 { s.size }\n}\npub const TOP: u64 = 3\nfn Cart.total(c: Cart) -> u64 { c.size }\npub fn main() { }\ntest \"adds\" { }\n");
        for (kind, name) in [(DeclKind::Module, "namespace shop.cart"), (DeclKind::Type, "Cart"), (DeclKind::Type, "Kind"), (DeclKind::Interface, "Show"), (DeclKind::Constant, "TOP"), (DeclKind::Method, "total"), (DeclKind::Function, "main"), (DeclKind::Impl, "impl Show for Cart")] { assert!(decl(&all, kind, name, 0), "{name}: {all:?}") }
    }

    #[test]
    fn python_ruby_java_and_kotlin_declarations() {
        let (py, _) = decls(Python, "class Ä:\n    def m(self):\n        def inner(): pass\n\ndef f(): pass\n");
        assert!(decl(&py, DeclKind::Type, "Ä", 0) && decl(&py, DeclKind::Function, "m", 1) && decl(&py, DeclKind::Function, "inner", 2) && decl(&py, DeclKind::Function, "f", 0), "{py:?}");
        let (rb, _) = decls(Ruby, "module M\n  class C\n    def go; end\n    def self.make; end\n  end\nend\n");
        assert!(decl(&rb, DeclKind::Module, "M", 0) && decl(&rb, DeclKind::Type, "C", 1) && decl(&rb, DeclKind::Method, "go", 2) && decl(&rb, DeclKind::Method, "make", 2), "{rb:?}");
        let (java, _) = decls(Java, "interface I { void a(); }\nclass C implements I {\n  public void a() {}\n  class Inner {}\n}\n");
        assert!(decl(&java, DeclKind::Interface, "I", 0) && decl(&java, DeclKind::Type, "C", 0) && decl(&java, DeclKind::Method, "a", 1) && decl(&java, DeclKind::Type, "Inner", 1), "{java:?}");
        let (kt, _) = decls(Kotlin, "class Box(val x: Int) {\n  fun open() {}\n  companion object Factory { fun make() = Box(1) }\n  val size = 2\n}\nobject Single\ntypealias B = Box\nval top = 1\ninterface Shape { fun area(): Int }\nfun f() { val local = 1 }\n");
        assert!(decl(&kt, DeclKind::Type, "Box", 0) && decl(&kt, DeclKind::Function, "open", 1) && decl(&kt, DeclKind::Type, "Single", 0) && decl(&kt, DeclKind::Type, "B", 0) && decl(&kt, DeclKind::Constant, "top", 0), "{kt:?}");
        assert!(kt.iter().any(|(_, n, _)| n == "make"), "{kt:?}");
        assert!(decl(&kt, DeclKind::Interface, "Shape", 0) && decl(&kt, DeclKind::Constant, "size", 1), "{kt:?}");
        assert!(!kt.iter().any(|(_, n, _)| n == "local"), "a function's locals are not declarations: {kt:?}");
    }

    #[test]
    fn javascript_typescript_and_tsx_with_named_components() {
        let (js, _) = decls(JavaScript, "class A { run() {} }\nfunction helper() {}\nconst Button = () => <b/>;\nfunction App() { return <Button/>; }\n");
        assert!(decl(&js, DeclKind::Type, "A", 0) && decl(&js, DeclKind::Method, "run", 1) && decl(&js, DeclKind::Function, "helper", 0), "{js:?}");
        assert!(decl(&js, DeclKind::Component, "Button", 0) && decl(&js, DeclKind::Component, "App", 0), "{js:?}");
        let (ts, _) = decls(TypeScript, "interface Shape { area(): number }\nnamespace Geo { export function circle() {} }\nclass Sq implements Shape { area() { return 1 } }\n");
        assert!(decl(&ts, DeclKind::Interface, "Shape", 0) && decl(&ts, DeclKind::Module, "Geo", 0) && decl(&ts, DeclKind::Function, "circle", 1) && decl(&ts, DeclKind::Type, "Sq", 0), "{ts:?}");
        let (tsx, _) = decls(Tsx, "export function Card(): JSX.Element { return <div/>; }\nconst useThing = () => 1;\n");
        assert!(decl(&tsx, DeclKind::Component, "Card", 0) && decl(&tsx, DeclKind::Function, "useThing", 0), "{tsx:?}");
    }

    #[test]
    fn html_ids_and_css_selectors() {
        let (html, _) = decls(Html, "<main id=\"app\"><section id=\"größe\"><p>x</p></section><img id=\"logo\"/></main>\n");
        let ids: Vec<&str> = html.iter().map(|(_, n, _)| n.as_str()).collect();
        assert_eq!(ids, ["app", "größe", "logo"]);
        assert!(decl(&html, DeclKind::Element, "größe", 1));
        let (css, _) = decls(Css, ".a, .b > p { color: red }\n@media (min-width: 1px) { #main { x: y } }\n");
        assert!(decl(&css, DeclKind::Selector, ".a, .b > p", 0) && css.iter().any(|(k, n, _)| *k == DeclKind::Selector && n == "#main"), "{css:?}");
    }

    #[test]
    fn every_declaration_query_compiles() {
        for lang in Language::ALL.into_iter().filter(|&l| has_declarations(l)) {
            assert!(tags(lang).is_some(), "{lang:?} tags query");
        }
    }

    #[test]
    fn incomplete_source_still_yields_what_parsed_and_says_so() {
        let (found, errors) = decls(Rust, "fn ok() {}\nfn broken( {\nstruct After;\n");
        assert!(errors);
        assert!(decl(&found, DeclKind::Function, "ok", 0), "{found:?}");
        assert!(declarations_while(Json, "{}".into(), || true).is_none(), "unsupported languages say so");
        assert!(!has_declarations(Json) && has_declarations(Css) && has_declarations(Markdown));
        assert!(declarations_while(Rust, "fn a() {}".into(), || false).is_none(), "obsolete work stops");
    }

    #[test]
    fn parsed_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Parsed>();
    }

    /// The text of each span on `line`, with its capture.
    fn tokens(p: &Parsed, text: &str, line: usize) -> Vec<(String, Capture)> {
        let starts = crate::lines::line_starts(text);
        let line_text = &text[crate::lines::line_range(text, &starts, line)];
        p.spans(line..line + 1)
            .remove(0)
            .into_iter()
            .map(|(r, c)| (line_text[r].to_string(), c))
            .collect()
    }

    fn has(tokens: &[(String, Capture)], text: &str, capture: Capture) -> bool {
        tokens.iter().any(|(t, c)| t == text && *c == capture)
    }

    /// The capture covering `needle`'s first occurrence on any line of `src`.
    fn capture_of(lang: Language, src: &str, needle: &str) -> Option<Capture> {
        let p = parse(lang, src);
        let starts = crate::lines::line_starts(src);
        let at = src.find(needle).unwrap();
        let line = starts.partition_point(|&s| s <= at) - 1;
        p.capture_at(line, at - starts[line])
    }

    #[test]
    fn calls_draw_apart_from_declarations_and_built_ins() {
        use Capture::FunctionCall;
        // (language, source, declared name, called names, built-in call that keeps the function colour)
        type Case<'a> = (Language, &'a str, &'a str, &'a [&'a str], Option<&'a str>);
        let cases: &[Case] = &[
            (Rust, "fn decl() { call(); a.meth(); m::path(); pick::<u8>(); }", "decl", &["call", "meth", "path", "pick"], None),
            (C, "int decl(void) { return call() + s.meth(); }", "decl", &["call", "meth"], None),
            (Cpp, "int decl() { return call() + ns::path() + tpl<int>() + s.meth(); }", "decl", &["call", "path", "tpl", "meth"], None),
            (Go, "package m\nfunc decl() { call(); a.Meth(); len(x) }", "decl", &["call", "Meth"], Some("len")),
            (Zig, "fn decl() void { call(); a.meth(); }", "decl", &["call", "meth"], None),
            (Blood, "fn decl() { call(); a.meth() }", "decl", &["call", "meth"], None),
            (Rattle, "fn decl() requires { ⊤ } { call(); a.meth(); }", "decl", &["call", "meth"], None),
            (Java, "class A { void decl() { call(); a.meth(); } }", "decl", &["call", "meth"], None),
            (Kotlin, "fun decl() { call(); a.meth(); println(1) }", "decl", &["call", "meth"], Some("println")),
            (CSharp, "class A { void Decl() { a.Meth(); } }", "Decl", &["Meth"], None),
            (Python, "def decl():\n    call()\n    a.meth()\n    print(1)\n", "decl", &["call", "meth"], Some("print")),
            (Ruby, "def decl\n  call(1)\n  a.meth\n  puts 1\n  require 'x'\nend\n", "decl", &["call", "meth", "puts"], Some("require")),
            (Php, "<?php function decl() { call(); $a->meth(); A::stat(); }", "decl", &["call", "meth", "stat"], None),
            (Lua, "function decl() call(); a:meth() end", "decl", &["call", "meth"], Some("print")),
            (JavaScript, "function decl() { call(); a.meth(); require('x'); }", "decl", &["call", "meth"], Some("require")),
            (TypeScript, "function decl(): void { call(); a.meth(); }", "decl", &["call", "meth"], None),
            (Tsx, "function decl() { call(); a.meth(); return <div/>; }", "decl", &["call", "meth"], None),
        ];
        for &(lang, src, decl, called, builtin) in cases {
            let src = if lang == Lua { format!("{src}\nprint(1)") } else { src.to_owned() };
            assert_eq!(capture_of(lang, &src, decl), Some(Function), "{lang:?} declaration {decl}");
            for name in called {
                assert_eq!(capture_of(lang, &src, name), Some(FunctionCall), "{lang:?} call {name}");
            }
            if let Some(name) = builtin {
                assert_eq!(capture_of(lang, &src, name), Some(Function), "{lang:?} built-in {name}");
            }
        }
    }

    #[test]
    fn go_methods_and_python_decorators_keep_the_function_colour() {
        assert_eq!(capture_of(Go, "package m\nfunc (a A) Meth() {}", "Meth"), Some(Function));
        for (src, name) in [("@foo(1)\ndef f(): pass\n", "foo"), ("@app.route(\"/\")\ndef f(): pass\n", "route"), ("@plain\ndef f(): pass\n", "plain")] {
            assert_eq!(capture_of(Python, src, name), Some(Function), "{src}");
        }
    }

    #[test]
    fn ruby_locals_and_parameter_uses_stay_plain() {
        let src = "def greet(name)\n  msg = build(name)\n  puts msg\nend\n";
        let p = parse(Ruby, src);
        assert_eq!(tokens(&p, src, 1), [("msg", Capture::Variable), ("=", Capture::Operator), ("build", Capture::FunctionCall), ("(", Capture::Punctuation), ("name", Capture::Variable), (")", Capture::Punctuation)].map(|(t, c)| (t.to_string(), c)));
        assert!(has(&tokens(&p, src, 2), "msg", Capture::Variable), "{:?}", tokens(&p, src, 2));
        assert!(has(&tokens(&p, src, 0), "greet", Function));
    }

    #[test]
    fn rust_tokens() {
        let src = "// note\nfn main() {\n    let s = \"hi\\n\";\n    let n = 42;\n}\n";
        let p = parse(Rust, src);
        assert_eq!(tokens(&p, src, 0), vec![("// note".to_string(), Comment)]);
        let l1 = tokens(&p, src, 1);
        assert!(has(&l1, "fn", Keyword), "{l1:?}");
        assert!(has(&l1, "main", Function), "{l1:?}");
        let l2 = tokens(&p, src, 2);
        assert!(has(&l2, "let", Keyword), "{l2:?}");
        assert!(has(&l2, "\"hi", Capture::String), "{l2:?}");
        assert!(has(&l2, "\\n", Escape), "{l2:?}");
        assert!(has(&tokens(&p, src, 3), "42", Number));
    }

    #[test]
    fn python_and_typescript_tokens() {
        let src = "def f(x):\n    return None  # done\n";
        let p = parse(Python, src);
        assert!(has(&tokens(&p, src, 0), "def", Keyword));
        let l1 = tokens(&p, src, 1);
        assert!(has(&l1, "return", Keyword), "{l1:?}");
        assert!(has(&l1, "# done", Comment), "{l1:?}");

        let src = "function f(x: number): string { return 'a'; }\n";
        let l0 = tokens(&parse(TypeScript, src), src, 0);
        assert!(has(&l0, "function", Keyword), "{l0:?}");
        assert!(has(&l0, "number", TypeBuiltin), "{l0:?}");
        assert!(has(&l0, "'a'", Capture::String), "{l0:?}");
    }

    #[test]
    fn markdown_code_fence_content_is_literal() {
        let src = "# Title\n\n```\ncode\n```\n";
        let p = parse(Markdown, src);
        assert!(has(&tokens(&p, src, 0), "Title", Heading));
        assert_eq!(tokens(&p, src, 3), vec![("code".to_string(), Capture::String)]);
    }

    #[test]
    fn multi_line_constructs_cover_every_line() {
        let src = "let a = 1;\n/* one\n   two\n   three */\nlet b = \"x\ny\nz\";\n";
        let p = parse(Rust, src);
        // Requested window starts inside the comment: the middle line has no node starting in it.
        assert_eq!(p.spans(2..3), vec![vec![(0..6, Comment)]]);
        assert_eq!(p.spans(3..4)[0][0], (0..11, Comment));
        assert_eq!(p.spans(5..6), vec![vec![(0..1, Capture::String)]]);

        let src = "x = \"\"\"\ndoc\n\"\"\"\n";
        let p = parse(Python, src);
        assert_eq!(p.spans(1..2), vec![vec![(0..3, Capture::String)]]);
    }

    #[test]
    fn crlf_and_line_ends_are_excluded() {
        let src = "// a\r\nfn x() {}\r\n";
        let p = parse(Rust, src);
        let spans = p.spans(0..3);
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0], vec![(0..4, Comment)]);
        assert!(spans[2].is_empty());
        // Out-of-range windows are clamped.
        assert_eq!(p.spans(2..10).len(), 1);
        assert!(p.spans(5..10).is_empty());
    }

    fn big_rust(copies: usize) -> String {
        let unit = "/// Doc for item.\npub fn item(a: u32) -> Option<String> {\n    /* block\n       comment */\n    let s = \"multi\nline\";\n    if a > 0 { Some(format!(\"{a}\")) } else { None }\n}\n\n";
        unit.repeat(copies)
    }

    #[test]
    fn window_matches_whole_file_restricted() {
        let src = big_rust(300);
        let p = parse(Rust, &src);
        let n = crate::lines::line_starts(&src).len();
        let mut parser = Parser::new();
        parser.set_language(&config(Rust).unwrap().language).unwrap();
        let tree = SyntaxTree {
            lang: Rust, text: &src, tree: parser.parse(&src, None).unwrap(),
            line_starts: crate::lines::line_starts(&src),
            markdown: Vec::new(),
        };
        let whole = tree.spans(0..n, &|| true).unwrap();
        assert_eq!(p.spans(0..n), whole, "chunk boundaries preserve the original full-tree highlighting");
        assert_eq!(whole.len(), n);
        for window in [1000..1060, 1003..1004, 1004..1063, n - 5..n] {
            assert_eq!(p.spans(window.clone()), whole[window.clone()], "{window:?}");
        }
    }

    #[test]
    fn markdown_source_highlights_inline_constructs_without_touching_plain_prose() {
        let src = "# Heading\r\n\r\nPlain *café* **strong** [site](https://example.test) and `code`.\r\n\r\n```text\r\n*literal* [not a link](x)\r\n```\r\n";
        let parsed = parse(Markdown, src);
        let starts = crate::lines::line_starts(src);
        let at = |needle: &str| {
            let byte = src.find(needle).unwrap();
            let line = starts.partition_point(|&s| s <= byte) - 1;
            parsed.capture_at(line, byte - starts[line])
        };
        assert_eq!(at("Heading"), Some(Heading));
        assert_eq!(at("Plain"), None);
        for needle in ["café", "strong", "site", "https://example.test", "code"] {
            assert!(at(needle).is_some(), "missing Markdown source token: {needle}");
        }
        assert_eq!(at("café"), Some(Capture::Emphasis));
        assert_eq!(at("strong"), Some(Capture::Strong));
        assert_eq!(at("site"), Some(Capture::Link));
        assert_eq!(at("code"), Some(Capture::String));
        assert_eq!(at("literal"), Some(Capture::String), "code stays literal");
        assert_eq!(at("not a link"), Some(Capture::String));
        let multiline = format!("*{}end*\n", "continued\r\n".repeat(300));
        let parsed = parse(Markdown, &multiline);
        assert_eq!(parsed.capture_at(255, 0), Some(Capture::Emphasis));
        assert_eq!(parsed.capture_at(256, 0), Some(Capture::Emphasis), "inline ranges survive the bounded query windows");
        assert_eq!(parsed.capture_at(300, 0), Some(Capture::Emphasis));
    }

    #[test]
    fn markdown_inline_context_and_continuation_offsets_survive_paragraph_parsing() {
        let source = "# ```**literal**```\n\n> **first\n> second** and [reference][id]\n\n[id]: target.md\n\n*unclosed\n\n**separate**\n\n| cell |\n| --- |\n| ```**table**``` |\n";
        let parsed = parse(Markdown, source);
        let starts = crate::lines::line_starts(source);
        for (needle, expected) in [("literal", Capture::String), ("first", Capture::Strong), ("second", Capture::Strong), ("reference", Capture::Link), ("separate", Capture::Strong), ("table", Capture::String)] {
            let at = source.find(needle).unwrap();
            let line = starts.partition_point(|&start| start <= at) - 1;
            assert_eq!(parsed.capture_at(line, at - starts[line]), Some(expected), "{needle}");
        }
    }

    #[test]
    #[ignore = "focused Markdown source/preview release workload"]
    fn markdown_polish_release_workload() {
        let src = "# Heading\n\nPlain *café* **strong** [site](https://example.test) and `code`.\n\n```rust\nfn main() {}\n```\n\n".repeat(2000);
        // Warm the compiled queries before sampling; parsing, preview source maps and cancellation stay checked.
        let _ = parse(Markdown, "# warm\n");
        for _ in 0..7 {
            let now = std::time::Instant::now();
            let parsed = parse(Markdown, &src);
            assert_eq!(parsed.capture_at(0, 2), Some(Heading));
            eprintln!("markdown_source_ms={:.3} retained_bytes={} source_bytes={}", now.elapsed().as_secs_f64() * 1000.0, parsed.bytes(), src.len());
            let now = std::time::Instant::now();
            let mut budget = crate::markdown::Limits::DEFAULT.segments_per_pair;
            let doc = crate::markdown::parse(src.clone().into(), crate::markdown::Limits::DEFAULT, &mut budget, &|| true).unwrap();
            assert_eq!(doc.source.as_ref(), src);
            assert_eq!(doc.blocks.len(), 6000);
            eprintln!("markdown_preview_parse_ms={:.3} blocks={}", now.elapsed().as_secs_f64() * 1000.0, doc.blocks.len());
        }
        assert!(parse_while(Markdown, src.into(), || false).is_none());
    }

    #[test]
    fn obsolete_parses_stop_without_poisoning_the_worker() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        assert!(parse_while(Rust, "fn old() {}".into(), || false).is_none());
        let calls = AtomicUsize::new(0);
        assert!(parse_while(Rust, big_rust(1000).into(), move || calls.fetch_add(1, Ordering::Relaxed) < 2).is_none());
        assert!(parse_while(Rust, "fn current() {}".into(), || true).is_some());
    }

    /// `cargo test --release -p lenz-content -- --ignored --nocapture perf`
    #[test]
    #[ignore]
    fn perf() {
        use std::time::Instant;
        let src = match std::env::var("LENZ_PERF_FILE") {
            Ok(path) => std::fs::read_to_string(path).unwrap(),
            Err(_) => big_rust(100_000 / 9 + 1),
        };
        let n = crate::lines::line_starts(&src).len();
        let t = Instant::now();
        config(Rust);
        let compile = t.elapsed();
        let t = Instant::now();
        let p = parse(Rust, &src);
        let parsed = t.elapsed();
        let t = Instant::now();
        let mut count = 0;
        for start in (0..n.saturating_sub(60)).step_by(n / 100) {
            count += p.spans(start..start + 60).iter().map(Vec::len).sum::<usize>();
        }
        let per_window = t.elapsed() / 100;
        crate::perf::record("syntax/query-compile", "ms", &[compile.as_secs_f64() * 1000.0]);
        crate::perf::record("syntax/parse", "ms", &[parsed.as_secs_f64() * 1000.0]);
        crate::perf::record("syntax/visible-spans", "ms", &[per_window.as_secs_f64() * 1000.0]);
        crate::perf::record("syntax/retained", "MiB", &[p.bytes() as f64 / (1 << 20) as f64]);
        // The same parse with folds and declarations (sticky headers), and sticky lookups over the result.
        let t = Instant::now();
        let full = parse_with(Rust, src.as_str().into(), Want { folds: true, declarations: true, ..Want::default() }, || true).unwrap();
        let with_declarations = t.elapsed();
        let d = full.declarations.unwrap_or_default();
        let t = Instant::now();
        let mut pinned = 0;
        for top in (0..n as u32).step_by((n / 1000).max(1)) {
            pinned += d.sticky(top, false, 5).len();
        }
        let per_lookup = t.elapsed() / 1000;
        crate::perf::record("syntax/parse-declarations", "ms", &[with_declarations.as_secs_f64() * 1000.0]);
        crate::perf::record("syntax/sticky-lookup", "us", &[per_lookup.as_secs_f64() * 1e6]);
        eprintln!("parse with folds and {} declarations {with_declarations:?}, sticky lookup {per_lookup:?} ({pinned} pinned)", d.items.len());
        crate::perf::check(per_lookup.as_micros() < 50, "sticky lookup exceeds 50 us");
        eprintln!(
            "{n} lines, {} KB: query compile {compile:?}, parse {parsed:?}, spans(60 lines) {per_window:?} ({count} spans over 100 windows)",
            src.len() / 1024
        );
        eprintln!("retained highlights: {:.1} MiB", p.bytes() as f64 / (1 << 20) as f64);
        assert!(p.bytes() < src.len() * 5, "highlight cache must stay compact");
        crate::perf::check(per_window.as_micros() < 250, "visible syntax lookup exceeds 250 us");
    }

    fn folds(lang: Language, src: &str) -> Vec<(u32, u32, FoldKind, bool)> {
        let (_, f) = parse_folded_while(lang, src.into(), || true).unwrap();
        f.regions.iter().map(|r| (r.first, r.last, r.kind, r.closes)).collect()
    }

    #[test]
    fn rust_blocks_comments_and_imports_fold_outermost_per_line() {
        let src = "use a::b;\nuse c::d;\n\n// one\n// two\nfn f() {\n    let x = [\n        1,\n    ];\n}\nfn g() {}\n";
        assert_eq!(folds(Rust, src), vec![
            (0, 1, FoldKind::Imports, false),
            (3, 4, FoldKind::Comment, false),
            (5, 9, FoldKind::Block, true),
            (6, 8, FoldKind::Block, true),
        ]);
    }

    #[test]
    fn comments_after_code_never_fold_the_code() {
        assert_eq!(folds(Rust, "fn f() {\n    let a = 1; // x\n    let b = 2; // y\n    let c = 3;\n}\n"), vec![(0, 4, FoldKind::Block, true)]);
        assert_eq!(folds(Python, "x = 1  # a\ny = 2  # b\n"), vec![]);
        assert_eq!(folds(Rust, "let a = 1; // x\n// y\n// z\n"), vec![(1, 2, FoldKind::Comment, false)]);
    }

    #[test]
    fn a_multi_line_import_closes_like_a_block() {
        assert_eq!(folds(Rust, "use a::{\n    b,\n};\nfn f() {}\n"), vec![(0, 2, FoldKind::Imports, true)]);
    }

    #[test]
    fn python_bodies_fold_without_a_closing_line() {
        let src = "import os\nimport sys\ndef f():\n    a = 1\n    return a\n";
        // The body is a region of its own (its first statement line folds the rest), as every multi-line node is.
        assert_eq!(folds(Python, src), vec![(0, 1, FoldKind::Imports, false), (2, 4, FoldKind::Block, false), (3, 4, FoldKind::Block, false)]);
    }

    #[test]
    fn json_objects_and_arrays_fold() {
        let src = "{\n  \"a\": [\n    1\n  ],\n  \"b\": 2\n}\n";
        assert_eq!(folds(Json, src), vec![(0, 5, FoldKind::Block, true), (1, 3, FoldKind::Block, true)]);
    }

    #[test]
    fn folds_handle_crlf_and_no_final_newline() {
        assert_eq!(folds(Rust, "fn f() {\r\n    1\r\n}"), vec![(0, 2, FoldKind::Block, true)]);
        assert_eq!(folds(Rust, "fn f() {}\r\n"), vec![]);
        assert_eq!(folds(Rust, ""), vec![]);
    }

    #[test]
    fn multi_line_strings_and_block_comments_fold() {
        let src = "/* a\n   b */\nconst S: &str = \"x\ny\";\n";
        assert_eq!(folds(Rust, src), vec![(0, 1, FoldKind::Comment, false), (2, 3, FoldKind::Block, false)]);
    }

    #[test]
    fn obsolete_fold_parses_stop() {
        assert!(parse_folded_while(Rust, "fn a() {\n}\n".into(), || false).is_none());
    }

    fn steps(lang: Language, src: &str, at: Range<usize>) -> Vec<&str> {
        selection_steps_while(lang, src.into(), at, || true).unwrap().into_iter().map(|r| &src[r]).collect()
    }

    #[test]
    fn steps_grow_from_a_caret_in_a_name_to_the_whole_text() {
        let src = "fn f() {\n    let total = a + b;\n}\n";
        let at = src.find("total").unwrap() + 2;
        let s = steps(Rust, src, at..at);
        assert_eq!(s[0], "total");
        let stmt = s.iter().position(|t| *t == "let total = a + b;").expect("the statement is a step");
        assert!(stmt < s.iter().position(|t| t.starts_with('{')).unwrap(), "{s:?}");
        assert_eq!(*s.last().unwrap(), src);
    }

    #[test]
    fn strings_and_blocks_select_their_inside_first() {
        let src = "fn f() {\n    g(\"hello world\");\n}\n";
        let at = src.find("world").unwrap() + 1;
        let s = steps(Rust, src, at..at);
        assert_eq!(&s[..3], &["world", "hello world", "\"hello world\""]);
        let body = s.iter().position(|t| *t == "g(\"hello world\");").unwrap();
        assert_eq!(s[body + 1], "{\n    g(\"hello world\");\n}", "a block's inside equals its only statement, so the braces come next");
    }

    #[test]
    fn steps_strictly_grow_and_contain_the_start() {
        let src = "def f(x):\n    return [x, 2]\n";
        let at = src.find('2').unwrap();
        let s = selection_steps_while(Python, src.into(), at..at + 1, || true).unwrap();
        for w in s.windows(2) {
            assert!(w[1].start <= w[0].start && w[1].end >= w[0].end && w[1] != w[0], "{s:?}");
        }
        assert!(s[0].start <= at && s[0].end > at && s[0] != (at..at + 1));
        assert_eq!(s.last(), Some(&(0..src.len())));
    }

    #[test]
    fn steps_on_empty_text_and_edges() {
        assert_eq!(selection_steps_while(Rust, "".into(), 0..0, || true), Some(vec![]));
        let src = "fn f() {}\n";
        assert_eq!(selection_steps_while(Rust, src.into(), 0..src.len(), || true), Some(vec![]));
        let end = selection_steps_while(Rust, src.into(), src.len()..src.len(), || true).unwrap();
        assert_eq!(end.last(), Some(&(0..src.len())));
        assert!(selection_steps_while(Rust, src.into(), 0..0, || false).is_none());
    }

    fn relations(lang: Language, text: &str) -> Vec<(String, String, DeclKind, DeclKind)> {
        type_relations_while(lang, text.into(), || true)
            .unwrap_or_default()
            .into_iter()
            .map(|r| (text[r.sub].to_owned(), text[r.sup].to_owned(), r.sub_kind, r.sup_kind))
            .collect()
    }

    fn pairs(lang: Language, text: &str) -> Vec<(String, String)> {
        relations(lang, text).into_iter().map(|(a, b, ..)| (a, b)).collect()
    }

    fn p(sub: &str, sup: &str) -> (String, String) {
        (sub.to_owned(), sup.to_owned())
    }

    #[test]
    fn rust_relations_use_the_last_plain_name() {
        let text = "trait Show {}\ntrait Fancy: Show + a::Loud<u8> {}\nimpl Show for S {}\nimpl<T> a::Show for b::Wrap<T> {}\nimpl S {}\n// impl Show for Comment {}\nfn f() { let s = \"impl Show for Str {}\"; }\n";
        let mut got = pairs(Language::Rust, text);
        got.sort();
        assert_eq!(got, vec![p("Fancy", "Loud"), p("Fancy", "Show"), p("S", "Show"), p("Wrap", "Show")]);
        let kinds = relations(Language::Rust, text);
        assert!(kinds.iter().any(|(s, _, k, sk)| s == "S" && *k == DeclKind::Impl && *sk == DeclKind::Interface));
        assert!(kinds.iter().any(|(s, _, k, _)| s == "Fancy" && *k == DeclKind::Interface));
    }

    #[test]
    fn declarations_carry_the_supertypes_they_name_from_one_parse() {
        let supers = |lang, text: &str| -> Vec<(String, Vec<(String, bool)>)> {
            let found = declarations_with_supers_while(lang, text.into(), || true).unwrap();
            assert_eq!(found.items.iter().map(|d| (&d.name, d.kind)).collect::<Vec<_>>(),
                declarations_while(lang, text.into(), || true).unwrap().items.iter().map(|d| (&d.name, d.kind)).collect::<Vec<_>>(), "the same declarations");
            found.items.iter().filter(|d| !d.supers().is_empty())
                .map(|d| (d.name.to_string(), d.supers().iter().map(|s| (s.name.to_string(), s.interface)).collect())).collect()
        };
        let ruby = "class Animal\n  def speak; end\nend\nmodule Admin\n  class Dog < Animal\n    include Loud\n    def speak; super; end\n  end\nend\nclass Puppy < Admin::Dog\nend\n";
        assert_eq!(supers(Language::Ruby, ruby), vec![
            ("Dog".to_string(), vec![("Animal".to_string(), false), ("Loud".to_string(), true)]),
            ("Puppy".to_string(), vec![("Admin::Dog".to_string(), false)]),
        ]);
        let rust = "trait Show {}\ntrait Fancy: Show {}\nimpl Show for S {\n    fn show(&self) {}\n}\nimpl S {}\n";
        assert_eq!(supers(Language::Rust, rust), vec![
            ("Fancy".to_string(), vec![("Show".to_string(), true)]),
            ("impl Show for S".to_string(), vec![("Show".to_string(), true)]),
        ]);
        assert!(declarations_while(Language::Ruby, ruby.into(), || true).unwrap().items.iter().all(|d| d.lineage.is_none()), "only on request");
        let found = declarations_with_supers_while(Language::Ruby, "class Admin::Cat < ::Base::Pet\nend\nclass Plain\nend\n".into(), || true).unwrap();
        assert_eq!((found.items[0].scope(), &*found.items[0].supers()[0].name, found.items[0].supers()[0].last()), ("Admin", "::Base::Pet", "Pet"));
        assert!(found.items[1].lineage.is_none(), "nothing to tell, nothing kept");
    }

    #[test]
    fn python_bases_skip_keyword_arguments() {
        let mut got = pairs(Language::Python, "class A(B, mod.C, metaclass=M):\n    pass\nclass D:\n    pass\n");
        got.sort();
        assert_eq!(got, vec![p("A", "B"), p("A", "C")]);
    }

    #[test]
    fn typescript_and_javascript_extends_and_implements() {
        let ts = "class A extends B implements I, ns.J<T> {}\ninterface K extends I, L<T> {}\nabstract class M extends N {}\n";
        let mut got = pairs(Language::TypeScript, ts);
        got.sort();
        assert_eq!(got, vec![p("A", "B"), p("A", "I"), p("A", "J"), p("K", "I"), p("K", "L"), p("M", "N")]);
        assert_eq!(pairs(Language::Tsx, ts).len(), 6);
        assert_eq!(pairs(Language::JavaScript, "class A extends mod.B {}\nclass C {}\n"), vec![p("A", "B")]);
    }

    #[test]
    fn java_kotlin_and_ruby_supertypes() {
        let mut java = pairs(Language::Java, "class A extends B implements I, p.J<T> {}\ninterface K extends I {}\n");
        java.sort();
        assert_eq!(java, vec![p("A", "B"), p("A", "I"), p("A", "J"), p("K", "I")]);
        let mut kt = relations(Language::Kotlin, "class A : B(), I {}\ninterface K : I\nobject O : I\n");
        kt.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        assert_eq!(kt.iter().map(|(a, b, ..)| p(a, b)).collect::<Vec<_>>(), vec![p("A", "B"), p("A", "I"), p("K", "I"), p("O", "I")]);
        assert!(kt.iter().any(|(a, b, _, sk)| a == "A" && b == "B" && *sk == DeclKind::Type));
        assert!(kt.iter().any(|(a, b, _, sk)| a == "A" && b == "I" && *sk == DeclKind::Interface));
        let mut rb = pairs(Language::Ruby, "class A < Base\n  include Mixin\n  include Mod::Other\nend\nclass B::C < D::E\nend\n");
        rb.sort();
        assert_eq!(rb, vec![p("A", "Base"), p("A", "Mixin"), p("A", "Other"), p("C", "E")]);
    }

    #[test]
    fn java_qualified_generic_supertypes() {
        let mut got = pairs(Language::Java, "class A extends p.B<T> {}\ninterface K extends q.I<T>, J {}\n");
        got.sort();
        assert_eq!(got, vec![p("A", "B"), p("K", "I"), p("K", "J")]);
    }

    #[test]
    fn java_enum_and_record_implement_interfaces() {
        let text = "enum E implements I, p.J<T> { X }\nrecord R(int x) implements K {}\n";
        let mut got = pairs(Language::Java, text);
        got.sort();
        assert_eq!(got, vec![p("E", "I"), p("E", "J"), p("R", "K")]);
        assert!(relations(Language::Java, text).iter().all(|(_, _, k, sk)| *k == DeclKind::Type && *sk == DeclKind::Interface));
    }

    #[test]
    fn rust_blanket_impl_has_no_subtype() {
        let text = "trait Show {}\nimpl<T> Show for T {}\nimpl<T: Debug> Show for &T {}\nimpl<U> Show for U where U: Debug {}\nimpl<T: Show> Show for Box<T> {}\nimpl<'a, U> Show for Wrap<'a, U> {}\n";
        let mut got = pairs(Language::Rust, text);
        got.sort();
        assert_eq!(got, vec![p("Box", "Show"), p("Wrap", "Show")]);
    }

    #[test]
    fn rust_negative_impl_has_no_subtype() {
        assert_eq!(pairs(Language::Rust, "impl !Send for S {}\nimpl Show for S {}\n"), vec![p("S", "Show")]);
    }

    #[test]
    fn rust_impl_for_a_reference_names_the_type() {
        let mut got = pairs(Language::Rust, "impl Show for &S {}\nimpl<'a> Show for &'a mut b::T<u8> {}\n");
        got.sort();
        assert_eq!(got, vec![p("S", "Show"), p("T", "Show")]);
    }

    #[test]
    fn rust_impl_for_dyn_has_no_subtype_and_keeps_the_rest() {
        let text = "impl Show for dyn Other {}\nimpl Show for &dyn Other {}\nimpl Show for Plain {}\n";
        assert_eq!(pairs(Language::Rust, text), vec![p("Plain", "Show")]);
    }

    #[test]
    fn a_parse_past_its_time_limit_gives_plain_text_with_a_note() {
        // deeply nested brackets on one huge line: harmless, but slow to parse in full
        let text = format!("fn f() {{ let x = {}1{}; }}\n", "(".repeat(400_000), ")".repeat(400_000));
        let limit = Duration::from_millis(20);
        let started = Instant::now();
        let syntax = parse_within(Language::Rust, &text, &|| true, Want { folds: true, declarations: true, ..Want::default() }, limit).unwrap();
        assert!(started.elapsed() < Duration::from_secs(2), "stopped near the limit: {:?}", started.elapsed());
        assert!(syntax.parsed.spans.is_empty() && syntax.parsed.limited());
        assert_eq!(syntax.parsed.spans(0..9).len(), crate::lines::line_starts(&text).len(), "every line, plain");
        assert_eq!(syntax.folds, Some(Folds::default()));
        let errors = syntax.errors.unwrap();
        assert!(errors.len() == 1 && errors[0].limited && errors[0].message.starts_with("Syntax limit"), "{errors:?}");
        // an obsolete document still answers nothing, and a normal one is unchanged
        assert!(parse_within(Language::Rust, &text, &|| false, Want::default(), limit).is_none());
        let normal = parse_within(Language::Rust, "fn main() { let x = 1; }\n", &|| true, Want::default(), PARSE_LIMIT).unwrap();
        assert_eq!(normal.parsed.capture_at(0, 0), Some(Capture::Keyword));
        assert_eq!(normal.errors, Some(Vec::new()));
        assert!(!normal.parsed.limited());
        assert_eq!(Parsed::limit_note([None, Some(&normal.parsed)]), None);
        assert_eq!(Parsed::limit_note([Some(&normal.parsed), Some(&syntax.parsed)]), Some(LIMIT_NOTE));
        assert_eq!(errors[0].message, LIMIT_NOTE);
    }

    #[test]
    fn a_ruby_heredoc_with_a_long_word_ends_at_that_word() {
        let word = "W".repeat(300);
        let text = format!("x = <<~{word}\n  body\n{word}\ny = 42\n");
        let parsed = parse(Language::Ruby, &text);
        assert_eq!(parsed.capture_at(1, 2), Some(Capture::String));
        assert_eq!(parsed.capture_at(3, 4), Some(Capture::Number), "the code after the heredoc is code");
    }

    #[test]
    fn ruby_include_in_a_module() {
        let text = "module Greeter\n  include Mixin\n  include Mod::Other\nend\nclass A\n  include Kind\nend\n";
        let mut got = relations(Language::Ruby, text);
        got.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        let got: Vec<(String, String, DeclKind)> = got.into_iter().map(|(a, b, k, _)| (a, b, k)).collect();
        assert_eq!(got, vec![("A".into(), "Kind".into(), DeclKind::Type), ("Greeter".into(), "Mixin".into(), DeclKind::Module), ("Greeter".into(), "Other".into(), DeclKind::Module)]);
    }

    #[test]
    fn relations_span_lines_and_other_languages_have_none() {
        let text = "class A(\n    B,\n):\n    pass\n";
        let r = type_relations_while(Language::Python, text.into(), || true).unwrap();
        assert_eq!((&text[r[0].sub.clone()], &text[r[0].sup.clone()], r[0].site.start), ("A", "B", 0));
        assert!(!has_type_relations(Language::Go) && type_relations_while(Language::Go, "type A struct{}".into(), || true).is_none());
        for lang in [Language::Rust, Language::Python, Language::TypeScript, Language::Tsx, Language::JavaScript, Language::Java, Language::Kotlin, Language::Ruby] {
            assert!(has_type_relations(lang), "{lang:?}: its query compiles");
        }
        assert!(type_relations_while(Language::Rust, "impl A for B {}".into(), || false).is_none(), "obsolete: nothing");
    }

    #[test]
    #[ignore = "timing; run in release"]
    fn type_relations_perf() {
        let samples = [
            (Language::Rust, "trait T{} impl T for S{} struct S;\n"),
            (Language::Python, "class A(B):\n    pass\n"),
            (Language::TypeScript, "class A extends B implements I {}\n"),
            (Language::Java, "class A extends B implements I {}\n"),
            (Language::Kotlin, "class A : B(), I {}\n"),
            (Language::Ruby, "class A < B\nend\n"),
        ];
        for (lang, line) in samples {
            let text: Arc<str> = line.repeat(10_000 / line.matches('\n').count()).into();
            let t = std::time::Instant::now();
            let n = type_relations_while(lang, text, || true).map_or(0, |r| r.len());
            println!("{lang:?}: {n} relations in {:?}", t.elapsed());
        }
    }

    #[test]
    fn generic_bases_count_in_kotlin_and_python() {
        let mut kt = pairs(Language::Kotlin, "class A : Comparable<A>\nclass B : ArrayList<String>()\nclass C : p.Base<Int>(), q.I<C>\n");
        kt.sort();
        assert_eq!(kt, vec![p("A", "Comparable"), p("B", "ArrayList"), p("C", "Base"), p("C", "I")]);
        let mut py = pairs(Language::Python, "class A(Generic[T]):\n    pass\nclass B(mod.Base[int], Protocol):\n    pass\n");
        py.sort();
        assert_eq!(py, vec![p("A", "Generic"), p("B", "Base"), p("B", "Protocol")]);
    }
}
