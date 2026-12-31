//! dbt projects, read from their files: the models, seeds, snapshots, sources and macros that a model's
//! `{{ ref('…') }}`, `{{ source('…', '…') }}` and `{{ macro(…) }}` name, where each is, and who names it. No dbt runs, so
//! this is the same for every dbt version, needs no Python environment, warehouse or folder trust, and never waits for a
//! `dbt parse`; what only dbt knows (a name a macro computes) is not found.
//!
//! Everything here reads files or text and belongs off the UI thread, except [`mention_at`] and [`completing`], which
//! read the few lines around the caret they are given.
use std::{collections::{HashMap, HashSet}, ops::Range, path::{Component, Path, PathBuf}, sync::Arc};

use lenz_content::{jinja::{self, Kind, Token, TokenKind}, yaml::{self, Node as Yaml}};

use crate::cache::Stamp;

pub(crate) mod builtin;
pub(crate) mod columns;
pub(crate) mod command;
pub(crate) mod graph;
pub(crate) mod items;
mod masked;
pub(crate) mod rename;
pub(crate) mod profile;

pub(crate) const PROJECT_FILE: &str = "dbt_project.yml";
/// Files read in one project with its packages; past them the rest is left out, and answers say so.
const MAX_FILES: usize = 20_000;
const MAX_DEPTH: usize = 32;
/// Larger files hold data or generated text, not names.
const MAX_FILE_BYTES: u64 = 2 << 20;

/// What a file's Jinja names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mention {
    /// `ref('name')`, `ref('package', 'name', v=2)`: a model, seed or snapshot.
    Ref { package: Option<String>, name: String, version: Option<String> },
    Source { source: String, table: String },
    /// `name(…)`, `package.name(…)`.
    Macro { package: Option<String>, name: String },
    /// `adapter.dispatch('name', 'package')`: the macro `warehouse__name` of the warehouse that runs.
    Dispatch { package: Option<String>, name: String },
    /// `doc('name')`: the text of a `{% docs name %}` block.
    Doc { package: Option<String>, name: String },
}

impl Mention {
    pub fn label(&self) -> String {
        match self {
            Mention::Ref { name, version: Some(v), .. } => format!("{name} v{v}"),
            Mention::Ref { name, .. } => name.clone(),
            Mention::Source { source, table } => format!("{source}.{table}"),
            Mention::Macro { package: Some(p), name } => format!("{p}.{name}"),
            Mention::Macro { name, .. } | Mention::Dispatch { name, .. } | Mention::Doc { name, .. } => name.clone(),
        }
    }
}

/// What a name being typed can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// A `ref`'s name, in the package its first argument names.
    Nodes(Option<String>),
    Sources,
    Tables(String),
    /// A function's name: this package's macros, dbt's own functions and package names, or one package's macros.
    Macros(Option<String>),
    /// The text blocks of all packages, or of the one that the first argument names.
    Docs(Option<String>),
    /// What `adapter.dispatch` can name.
    Dispatched,
    /// Inside Jinja, where there is nothing to suggest (a comment, an argument of another function).
    Nothing,
}

/// Which text is read: a SQL file's names are in its Jinja tags, and so are the text blocks of Markdown; YAML names `ref`,
/// `source` and `doc` with or without braces, and a Python model calls `dbt.ref` and `dbt.source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Syntax { Sql, Yaml, Python, Markdown }

impl Syntax {
    pub fn of(path: &Path) -> Option<Syntax> {
        Some(match path.extension()?.to_str()? { "sql" => Syntax::Sql, "yml" | "yaml" => Syntax::Yaml, "py" => Syntax::Python, "md" => Syntax::Markdown, _ => return None })
    }
}

/// The name at `at` in `text`, and its range.
pub(crate) fn mention_at(text: &str, at: usize, syntax: Syntax) -> Option<(Mention, Range<usize>)> {
    let code = match syntax {
        Syntax::Sql | Syntax::Markdown => jinja::tags(text).into_iter().find(|t| t.kind != Kind::Comment && t.range.start <= at && at <= t.range.end)?.code,
        Syntax::Yaml | Syntax::Python => calls(text, syntax).into_iter().find(|r| r.start <= at && at <= r.end)?,
    };
    mentions_in(text, code).into_iter().find(|m| m.whole.start <= at && at <= m.whole.end).map(|m| (m.mention, m.name))
}

/// What the name being typed at `at` can be, and where it starts; `None` outside Jinja.
pub(crate) fn completing(text: &str, at: usize, syntax: Syntax) -> Option<(usize, Wanted)> {
    let (start, kind) = match syntax {
        Syntax::Markdown => return None,
        Syntax::Sql => match jinja::tags(text).into_iter().find(|t| t.range.start + 2 <= at && at + 2 <= t.range.end) {
            Some(t) => (t.code.start, t.kind),
            // Being typed: the last tag opened before the caret and not closed again.
            None => {
                let before = text.get(..at)?;
                let (open, kind) = [("{{", Kind::Expression), ("{%", Kind::Statement), ("{#", Kind::Comment)].into_iter().filter_map(|(s, k)| Some((before.rfind(s)?, k))).max_by_key(|(i, _)| *i)?;
                let rest = before.get(open + 2..)?;
                if ["}}", "%}", "#}"].iter().any(|c| rest.contains(c)) { return None; }
                (open + 2 + rest.bytes().take_while(|b| matches!(b, b'-' | b'+')).count(), kind)
            }
        },
        Syntax::Yaml | Syntax::Python => (calls(text.get(..at)?, syntax).last().filter(|r| r.end == at)?.start, Kind::Expression),
    };
    let nothing = Some((at, Wanted::Nothing));
    if kind == Kind::Comment || start > at { return nothing; }
    let tokens = jinja::tokens(text, start..at);
    let word = |i: usize| tokens.get(i).and_then(|t| text.get(t.range.clone())).unwrap_or_default();
    let Some(last) = tokens.len().checked_sub(1) else { return if kind == Kind::Expression { Some((at, Wanted::Macros(None))) } else { nothing } };
    let token = tokens.get(last)?;
    if token.kind == TokenKind::String && open_string(word(last)) {
        let Some(call) = call_around(text, &tokens, last) else { return nothing };
        if last > 0 && !matches!(word(last - 1), "(" | ",") { return nothing; }
        let wanted = match (call.name, call.before.as_slice()) {
            ("ref", []) => Wanted::Nodes(None),
            ("ref", [package]) => Wanted::Nodes(Some(package.clone())),
            ("source", []) => Wanted::Sources,
            ("source", [source]) => Wanted::Tables(source.clone()),
            ("doc", []) => Wanted::Docs(None),
            ("doc", [package]) => Wanted::Docs(Some(package.clone())),
            ("dispatch", []) => Wanted::Dispatched,
            _ => Wanted::Nothing,
        };
        return Some((token.range.start + 1, wanted));
    }
    if syntax != Syntax::Sql { return nothing; }
    let declares = |i: usize| i <= 1 && kind == Kind::Statement && (i == 0 || DECLARATIONS.contains(&word(0)));
    match token.kind {
        // `a.b` is a macro of a package; `{{ this.id }}`, `loop.index` and the like are not known here.
        TokenKind::Name if token.range.end == at => match last.checked_sub(1).map(word) {
            Some(".") => Some((token.range.start, last.checked_sub(2).map_or(Wanted::Nothing, |i| Wanted::Macros(Some(word(i).to_owned()))))),
            Some("|" | "is") => nothing,
            _ if declares(last) => nothing,
            _ => Some((token.range.start, Wanted::Macros(None))),
        },
        TokenKind::Punctuation if word(last) == "." && token.range.end == at => Some((at, last.checked_sub(1).map_or(Wanted::Nothing, |i| Wanted::Macros(Some(word(i).to_owned()))))),
        TokenKind::Punctuation if !matches!(word(last), ")" | "]" | "}" | "|") => Some((at, Wanted::Macros(None))),
        _ => nothing,
    }
}

/// Statements that declare the name after them.
const DECLARATIONS: &[&str] = &["macro", "test", "snapshot", "materialization", "docs", "set", "block", "for"];

fn open_string(token: &str) -> bool {
    let mut chars = token.chars();
    let quote = chars.next();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == '\\' { chars.next(); } else if Some(c) == quote { closed = true; }
    }
    !closed
}

fn unquoted(token: &str) -> Option<&str> { token.get(1..token.len().checked_sub(1)?).filter(|_| token.len() > 1) }

struct Call<'a> { name: &'a str, before: Vec<String> }

/// The call whose arguments token `at` is directly among, with the strings before it.
fn call_around<'a>(text: &'a str, tokens: &[Token], at: usize) -> Option<Call<'a>> {
    let word = |i: usize| tokens.get(i).and_then(|t| text.get(t.range.clone())).unwrap_or_default();
    let mut depth = 0usize;
    let mut before = Vec::new();
    for i in (0..at).rev() {
        match (tokens.get(i)?.kind, word(i)) {
            (TokenKind::Punctuation, ")" | "]" | "}") => depth += 1,
            (TokenKind::Punctuation, "(") if depth == 0 => {
                before.reverse();
                return i.checked_sub(1).map(|i| Call { name: word(i), before });
            }
            (TokenKind::Punctuation, "[" | "{") if depth == 0 => return None,
            (TokenKind::Punctuation, "(" | "[" | "{") => depth -= 1,
            (TokenKind::String, s) if depth == 0 => before.push(unquoted(s)?.to_owned()),
            _ => {}
        }
    }
    None
}

/// The `ref(…)`, `source(…)` and `doc(…)` calls in YAML or Python text, each on one line and not in a comment; the last may be open.
fn calls(text: &str, syntax: Syntax) -> Vec<Range<usize>> {
    let names: &[&str] = if syntax == Syntax::Python { &["dbt.ref(", "dbt.source("] } else { &["ref(", "source(", "doc("] };
    let mut out = Vec::new();
    let mut base = 0;
    for line in text.split_inclusive('\n') {
        let mut from = 0;
        while let Some(rest) = line.get(from..) {
            let Some((i, call)) = names.iter().filter_map(|c| Some((rest.find(c)?, *c))).min() else { break };
            let start = from + i;
            from = start + call.len();
            let before = line.get(..start).unwrap_or_default();
            if before.ends_with(|c: char| c == '_' || c == '.' || c.is_alphanumeric()) || before.trim_start().starts_with('#') { continue; }
            let end = line.get(from..).and_then(|args| args.find(')')).map_or(line.trim_end_matches(['\n', '\r']).len(), |j| from + j + 1);
            let start = if syntax == Syntax::Python { start + "dbt.".len() } else { start };
            out.push(base + start..base + end);
            from = end;
        }
        base += line.len();
    }
    out
}

struct Named { mention: Mention, /** The name itself. */ name: Range<usize>, /** With its call and quotes: where the caret is on it. */ whole: Range<usize> }

/// The names in one tag's code.
fn mentions_in(text: &str, code: Range<usize>) -> Vec<Named> {
    let tokens = jinja::tokens(text, code);
    let word = |i: usize| tokens.get(i).and_then(|t| text.get(t.range.clone())).unwrap_or_default();
    let mut out = Vec::new();
    for (i, token) in tokens.iter().enumerate().filter(|(_, t)| t.kind == TokenKind::Name) {
        let after_dot = i > 0 && word(i - 1) == ".";
        let declared = i == 1 && matches!(word(0), "macro" | "snapshot" | "test" | "docs");
        if word(i + 1) != "(" && !declared { continue; }
        let dispatch = word(i) == "dispatch" && after_dot && i.checked_sub(2).map(word) == Some("adapter");
        if (matches!(word(i), "ref" | "source" | "doc") && !after_dot && !declared) || dispatch {
            let mut strings = Vec::new();
            let (mut j, mut version, mut end) = (i + 2, None, token.range.end);
            while let Some(t) = tokens.get(j) {
                end = t.range.end;
                match (t.kind, word(j)) {
                    (TokenKind::Punctuation, ")") => break,
                    (TokenKind::String, s) if word(j - 1) != "=" || word(j - 2) == "macro_namespace" => strings.push((unquoted(s), t.range.start + 1..t.range.end - 1)),
                    (TokenKind::Name, "v" | "version") if word(j + 1) == "=" => version = Some(word(j + 2).trim_matches(['\'', '"']).to_owned()),
                    _ => {}
                }
                j += 1;
            }
            let whole = token.range.start..end;
            let found = match (word(i), strings.as_slice()) {
                ("ref", [(Some(name), at)]) => Some((Mention::Ref { package: None, name: (*name).to_owned(), version }, at)),
                ("ref", [(Some(package), _), (Some(name), at)]) => Some((Mention::Ref { package: Some((*package).to_owned()), name: (*name).to_owned(), version }, at)),
                ("source", [(Some(source), _), (Some(table), at)]) => Some((Mention::Source { source: (*source).to_owned(), table: (*table).to_owned() }, at)),
                ("doc", [(Some(name), at)]) => Some((Mention::Doc { package: None, name: (*name).to_owned() }, at)),
                ("doc", [(Some(package), _), (Some(name), at)]) => Some((Mention::Doc { package: Some((*package).to_owned()), name: (*name).to_owned() }, at)),
                ("dispatch", [(Some(name), at), rest @ ..]) => Some((Mention::Dispatch { package: rest.first().and_then(|(p, _)| *p).map(str::to_owned), name: (*name).to_owned() }, at)),
                _ => None,
            };
            if let Some((mention, at)) = found { out.push(Named { mention, name: at.clone(), whole }); }
            continue;
        }
        if declared && word(0) == "snapshot" {
            out.push(Named { mention: Mention::Ref { package: None, name: word(i).to_owned(), version: None }, name: token.range.clone(), whole: token.range.clone() });
            continue;
        }
        if declared && word(0) == "docs" {
            out.push(Named { mention: Mention::Doc { package: None, name: word(i).to_owned() }, name: token.range.clone(), whole: token.range.clone() });
            continue;
        }
        let name = if declared && word(0) == "test" { format!("test_{}", word(i)) } else { word(i).to_owned() };
        let (package, start) = match i.checked_sub(2).and_then(|p| tokens.get(p)) {
            Some(p) if after_dot && p.kind == TokenKind::Name && i.checked_sub(3).is_none_or(|q| word(q) != ".") => (Some(word(i - 2).to_owned()), p.range.start),
            _ if after_dot => continue,
            _ => (None, token.range.start),
        };
        out.push(Named { mention: Mention::Macro { package, name }, name: token.range.clone(), whole: start..token.range.end });
    }
    out
}

/// A name's place in its file: a line and byte columns in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place { pub line: u32, pub start: u32, pub end: u32 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What { Model, Seed, Snapshot }

impl What { pub fn label(self) -> &'static str { match self { What::Model => "model", What::Seed => "seed", What::Snapshot => "snapshot" } } }

#[derive(Clone, Debug)]
struct Column { name: String, place: Place, kind: Option<String>, description: Option<String> }

/// What a properties file (`schema.yml`) says of a model, seed, snapshot, source table or macro.
#[derive(Clone, Debug)]
struct Property {
    of: Of,
    name: String,
    place: Place,
    description: Option<String>,
    columns: Vec<Column>,
    /// Each version's name and the file stem defining it.
    versions: Vec<(String, Option<String>)>,
    latest: Option<String>,
    /// The warehouse has a source's table under another name, which it says.
    identified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Of { Node(What), Table { source: String }, Macro }

#[derive(Clone, Debug)]
struct Declared { name: String, arguments: String, place: Place, snapshot: bool }

/// A `{% docs name %}` block.
#[derive(Clone, Debug)]
struct Block { name: String, place: Place, text: String }

/// What one file says, kept while its stamp is the same.
#[derive(Debug, Default)]
struct Facts {
    declared: Vec<Declared>,
    mentions: Vec<(Mention, Place)>,
    properties: Vec<Property>,
    /// What YAML gives tests, and they, by the names dbt gives them ([`items`]), each with its line.
    tested: Vec<(String, u32)>,
    exposures: Vec<Exposure>,
    /// The models that unit tests are of.
    unit_tested: Vec<(String, Place)>,
    docs: Vec<Block>,
}

/// A dashboard or program outside dbt that YAML says reads some models.
#[derive(Clone, Debug)]
struct Exposure { name: String, place: Place, needs: Vec<Mention> }

fn facts(path: &Path, text: &str) -> Facts {
    let starts = lenz_content::lines::line_starts(text);
    let place = |r: &Range<usize>| {
        let line = starts.partition_point(|&s| s <= r.start).saturating_sub(1);
        let base = starts.get(line).copied().unwrap_or(0);
        // A name is on one line: only a quoted one could be broken over two.
        let end = starts.get(line + 1).map_or(r.end, |next| r.end.min(next.saturating_sub(1)));
        Place { line: line as u32, start: (r.start - base) as u32, end: (end.max(r.start) - base) as u32 }
    };
    let mut out = Facts::default();
    if yaml_file(path) {
        out.mentions = calls(text, Syntax::Yaml).into_iter().flat_map(|r| mentions_in(text, r)).filter(|m| !matches!(m.mention, Mention::Macro { .. })).map(|m| (m.mention, place(&m.name))).collect();
        let doc = yaml::read(text);
        out.properties = properties(&doc, &place);
        out.exposures = doc.get("exposures").map_or(&[][..], Yaml::items).iter().filter_map(|e| {
            let name = e.get("name")?.scalar()?;
            let needs = e.get("depends_on").map_or(&[][..], Yaml::items).iter().filter_map(Yaml::scalar).flat_map(|s| mentions_in(text, s.range.clone())).map(|m| m.mention).collect();
            Some(Exposure { name: name.text.clone(), place: place(&name.range), needs })
        }).collect();
        out.unit_tested = doc.get("unit_tests").map_or(&[][..], Yaml::items).iter().filter_map(|t| { let of = t.get("model")?.scalar()?; Some((of.text.clone(), place(&of.range))) }).collect();
        out.tested = items::in_yaml(text).into_iter().map(|t| (t.name, t.first_line)).collect();
        return out;
    }
    if Syntax::of(path) == Some(Syntax::Python) {
        out.mentions = calls(text, Syntax::Python).into_iter().flat_map(|r| mentions_in(text, r)).map(|m| (m.mention, place(&m.name))).collect();
        return out;
    }
    let tags: Vec<_> = jinja::tags(text).into_iter().filter(|t| t.kind != Kind::Comment).collect();
    if Syntax::of(path) == Some(Syntax::Markdown) {
        for (i, tag) in tags.iter().enumerate() {
            let Some(name) = mentions_in(text, tag.code.clone()).into_iter().find(|m| matches!(m.mention, Mention::Doc { .. }) && m.whole == m.name) else { continue };
            let end = tags.get(i + 1).map_or(text.len(), |next| next.range.start);
            out.docs.push(Block { name: name.mention.label(), place: place(&name.name), text: text.get(tag.range.end..end).unwrap_or_default().trim().to_owned() });
        }
        return out;
    }
    for tag in tags {
        let code = text.get(tag.code.clone()).unwrap_or_default().trim();
        let mut words = code.splitn(2, char::is_whitespace);
        let first = words.next().unwrap_or_default();
        if tag.kind == Kind::Statement && matches!(first, "macro" | "test" | "snapshot") {
            let rest = words.next().unwrap_or_default().trim();
            let name: String = rest.chars().take_while(|c| *c == '_' || c.is_alphanumeric()).collect();
            let at = tag.code.start + text.get(tag.code.clone()).and_then(|c| Some(c.find(first)? + first.len())).unwrap_or(0);
            let at = text.get(at..).and_then(|t| t.find(&name)).map_or(at, |i| at + i);
            if !name.is_empty() {
                let arguments = rest.get(name.len()..).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
                let range = at..at + name.len();
                // A generic test is a macro of this name to dbt.
                let name = if first == "test" { format!("test_{name}") } else { name };
                out.declared.push(Declared { name, arguments, place: place(&range), snapshot: first == "snapshot" });
            }
            continue;
        }
        out.mentions.extend(mentions_in(text, tag.code).into_iter().map(|m| (m.mention, place(&m.name))));
    }
    out
}

pub(crate) fn yaml_file(path: &Path) -> bool { path.extension().is_some_and(|e| e == "yml" || e == "yaml") }

fn properties(doc: &Yaml, place: &dyn Fn(&Range<usize>) -> Place) -> Vec<Property> {
    let text = |n: &Yaml, key: &str| n.get(key).and_then(Yaml::text).map(str::to_owned).filter(|t| !t.trim().is_empty());
    let property = |n: &Yaml, of: Of| {
        let name = n.get("name")?.scalar()?;
        let columns = n.get(if of == Of::Macro { "arguments" } else { "columns" }).map_or(&[][..], Yaml::items);
        Some(Property {
            place: place(&name.range), name: name.text.clone(), description: text(n, "description"), of,
            columns: columns.iter().filter_map(|c| Some(Column { name: text(c, "name")?, place: place(&c.get("name")?.scalar()?.range), kind: text(c, "data_type").or_else(|| text(c, "type")), description: text(c, "description") })).collect(),
            versions: n.get("versions").map_or(&[][..], Yaml::items).iter().filter_map(|v| Some((text(v, "v")?, text(v, "defined_in")))).collect(),
            latest: text(n, "latest_version"), identified: n.get("identifier").is_some(),
        })
    };
    let list = |key: &str| doc.get(key).map_or(&[][..], Yaml::items);
    let mut out = Vec::new();
    for (key, what) in [("models", What::Model), ("seeds", What::Seed), ("snapshots", What::Snapshot)] {
        out.extend(list(key).iter().filter_map(|n| property(n, Of::Node(what))));
    }
    out.extend(list("macros").iter().filter_map(|n| property(n, Of::Macro)));
    for source in list("sources") {
        let Some(name) = text(source, "name") else { continue };
        out.extend(source.get("tables").map_or(&[][..], Yaml::items).iter().filter_map(|t| property(t, Of::Table { source: name.clone() })));
    }
    out
}

/// Each file's facts, read again only when its stamp changes. One project's at a time.
#[derive(Default)]
pub(crate) struct Cache { root: PathBuf, files: HashMap<PathBuf, (Stamp, Arc<Facts>)> }

/// Where a package keeps its files.
pub(crate) struct Package { pub name: String, pub root: PathBuf, models: Vec<PathBuf>, seeds: Vec<PathBuf>, snapshots: Vec<PathBuf>, macros: Vec<PathBuf>, tests: Vec<PathBuf>, analyses: Vec<PathBuf>, docs: Vec<PathBuf>, /** One of dbt's own. */ builtin: bool, pub installed: PathBuf, /** Where dbt writes, when the project says. */ target: Option<String> }

/// Where a dbt started in the project `root` with `args` and the variables that `var` gives writes what it compiles.
pub(crate) fn target_folder(root: &Path, args: &[String], var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let option = args.iter().enumerate().find_map(|(i, a)| if a == "--target-path" { args.get(i + 1).cloned() } else { a.strip_prefix("--target-path=").map(str::to_owned) });
    let said = option.or_else(|| ["DBT_ENGINE_TARGET_PATH", "DBT_TARGET_PATH"].iter().find_map(|v| var(v)).filter(|t| !t.is_empty()));
    root.join(said.or_else(|| Package::read(root, root)?.target).unwrap_or_else(|| "target".into()))
}

/// What a package keeps in one of its folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part { Models, Seeds, Snapshots, Macros, Tests, Analyses }

impl Package {
    /// The package of the nearest folder above `path` that is one.
    pub fn above(path: &Path) -> Option<Package> {
        path.ancestors().skip(1).find(|d| d.join(PROJECT_FILE).is_file()).and_then(|d| Package::read(d, d))
    }

    /// What `path` is there, by the folder it is in.
    pub fn part(&self, path: &Path) -> Option<Part> {
        [(&self.models, Part::Models), (&self.seeds, Part::Seeds), (&self.snapshots, Part::Snapshots), (&self.macros, Part::Macros), (&self.tests, Part::Tests), (&self.analyses, Part::Analyses)].into_iter()
            .flat_map(|(dirs, part)| dirs.iter().map(move |d| (d, part))).filter(|(d, _)| path.starts_with(d)).max_by_key(|(d, _)| d.components().count()).map(|(_, part)| part)
    }

    /// The package at `root`; its folders must be inside `within`.
    pub fn read(root: &Path, within: &Path) -> Option<Package> {
        let path = root.join(PROJECT_FILE);
        if std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len() > MAX_FILE_BYTES { return None; }
        let doc = yaml::read(&std::fs::read_to_string(path).ok()?);
        let inside = |p: &str| {
            let mut out = root.to_owned();
            for part in Path::new(p).components() {
                match part { Component::ParentDir => { out.pop(); } Component::CurDir => {} part => out.push(part) }
            }
            out.starts_with(within).then_some(out)
        };
        let folders = |key: &str, default: &str| match doc.get(key) {
            Some(Yaml::List(items)) => items.iter().filter_map(|i| inside(i.text()?)).collect(),
            Some(Yaml::Scalar(one)) => inside(&one.text).into_iter().collect(),
            _ => vec![root.join(default)],
        };
        Some(Package {
            name: doc.get("name").and_then(Yaml::text).unwrap_or_default().to_owned(),
            models: folders("model-paths", "models"), seeds: folders("seed-paths", "seeds"), snapshots: folders("snapshot-paths", "snapshots"),
            macros: folders("macro-paths", "macros"),
            tests: folders("test-paths", "tests"), analyses: folders("analysis-paths", "analyses"),
            // Without its own folders, dbt looks for text blocks where it looks for everything.
            docs: if doc.get("docs-paths").is_some() { folders("docs-paths", "docs") } else { Vec::new() }, builtin: false,
            target: doc.get("target-path").and_then(Yaml::text).filter(|t| !t.contains("{{")).map(str::to_owned),
            installed: doc.get("packages-install-path").and_then(Yaml::text).and_then(inside).unwrap_or_else(|| root.join("dbt_packages")),
            root: root.to_owned(),
        })
    }
}

struct Node { package: usize, what: What, name: String, path: PathBuf, place: Place, version: Option<String>, latest: bool }
struct Macro { package: usize, declared: Declared, path: PathBuf }

/// A project and its installed packages, as their files are.
pub(crate) struct Project { packages: Vec<Package>, nodes: Vec<Node>, macros: Vec<Macro>, files: Vec<(usize, PathBuf, Arc<Facts>)>, /** Files were left out ([`MAX_FILES`]). */ pub limited: bool }

/// The text of the file at `path` as an editor shows it, without the mark that some begin with.
pub(crate) fn read_text(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(match text.strip_prefix('\u{feff}') { Some(rest) => rest.to_owned(), None => text })
}

/// A place a name leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target { pub path: PathBuf, pub place: Place }

/// One name to suggest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item { pub name: String, pub detail: String, pub documentation: Option<String> }

impl Project {
    /// Read the project at `root` (no folder of its own above `within`), taking the text of `open` files as given
    /// (unsaved drafts), and dbt's own packages in the folders `builtin`. `None`: superseded (`current` said so), or no project there.
    pub fn read(root: &Path, within: &Path, builtin: &[PathBuf], open: &HashMap<PathBuf, String>, cache: &mut Cache, current: &dyn Fn() -> bool) -> Option<Project> {
        if cache.root != root { *cache = Cache { root: root.to_owned(), files: HashMap::new() }; }
        let main = Package::read(root, within)?;
        let mut installed: Vec<PathBuf> = std::fs::read_dir(&main.installed).into_iter().flatten().flatten().map(|e| e.path()).collect();
        installed.sort();
        let mut out = Project { packages: vec![main], nodes: Vec::new(), macros: Vec::new(), files: Vec::new(), limited: false };
        // An installed package keeps to its own folder (a local one is a link to it).
        out.packages.extend(installed.iter().filter_map(|dir| Package::read(dir, dir)));
        out.packages.extend(builtin.iter().filter_map(|dir| Package::read(dir, dir)).map(|p| Package { builtin: true, ..p }));
        let mut seen = HashSet::new();
        for package in 0..out.packages.len() {
            let Some(p) = out.packages.get(package) else { break };
            let folders: Vec<(PathBuf, Option<What>, bool)> = [(&p.models, Some(What::Model), false), (&p.seeds, Some(What::Seed), false), (&p.snapshots, Some(What::Snapshot), false), (&p.macros, None, true), (&p.docs, None, false), (&p.tests, None, true), (&p.analyses, None, true)]
                .into_iter().flat_map(|(dirs, what, macros)| dirs.iter().map(move |d| (d.clone(), what, macros))).collect();
            for (dir, what, macros) in folders {
                let mut found = Vec::new();
                if !walk(&dir, MAX_FILES.saturating_sub(seen.len()), &mut found, current)? { out.limited = true; }
                for path in found {
                    if !seen.insert(path.clone()) { continue; }
                    out.add(package, path, what, macros, open, cache);
                    if !current() { return None; }
                }
            }
        }
        cache.files.retain(|path, _| seen.contains(path));
        out.finish();
        Some(out)
    }

    fn add(&mut self, package: usize, path: PathBuf, what: Option<What>, macros: bool, open: &HashMap<PathBuf, String>, cache: &mut Cache) {
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        let node = match what {
            Some(What::Model) => matches!(extension, "sql" | "py"),
            Some(What::Seed) => extension == "csv",
            Some(What::Snapshot) | None => false,
        };
        if node && let (Some(what), Some(name)) = (what, path.file_stem().and_then(|s| s.to_str())) {
            self.nodes.push(Node { package, what, name: name.to_owned(), path: path.clone(), place: Place::default(), version: None, latest: false });
        }
        // The text blocks of a file in no folder for them are dbt's too; a seed holds no names.
        if Syntax::of(&path).is_none() { return; }
        let facts = match open.get(&path) {
            Some(text) => Arc::new(facts(&path, text)),
            None => {
                let Some(stamp) = Stamp::of(&path).filter(|s| s.len <= MAX_FILE_BYTES) else { return };
                match cache.files.get(&path) {
                    Some((kept, facts)) if *kept == stamp => facts.clone(),
                    _ => {
                        let Some(text) = read_text(&path) else { return };
                        let facts = Arc::new(facts(&path, &text));
                        cache.files.insert(path.clone(), (stamp, facts.clone()));
                        facts
                    }
                }
            }
        };
        for d in &facts.declared {
            if d.snapshot {
                self.nodes.push(Node { package, what: What::Snapshot, name: d.name.clone(), path: path.clone(), place: d.place, version: None, latest: false });
            } else if macros {
                self.macros.push(Macro { package, declared: d.clone(), path: path.clone() });
            }
        }
        self.files.push((package, path, facts));
    }

    /// What needs every file read: versioned models take their properties' name, and a snapshot may be declared in YAML.
    fn finish(&mut self) {
        let files = std::mem::take(&mut self.files);
        for (package, path, facts) in &files {
            for p in &facts.properties {
                if p.of == Of::Node(What::Snapshot) && !self.nodes.iter().any(|n| n.package == *package && n.what == What::Snapshot && n.name == p.name) {
                    self.nodes.push(Node { package: *package, what: What::Snapshot, name: p.name.clone(), path: path.clone(), place: p.place, version: None, latest: false });
                }
                let latest = p.latest.clone().or_else(|| latest(&p.versions));
                for (version, defined_in) in &p.versions {
                    let is_latest = latest.as_ref() == Some(version);
                    let stem = defined_in.as_deref().map(|d| d.trim_end_matches(".sql").trim_end_matches(".py").to_owned()).unwrap_or_else(|| format!("{}_v{version}", p.name));
                    for node in self.nodes.iter_mut().filter(|n| n.package == *package && n.what == What::Model && n.version.is_none() && (n.name == stem || (is_latest && n.name == p.name))) {
                        (node.name, node.version, node.latest) = (p.name.clone(), Some(version.clone()), is_latest);
                    }
                }
            }
        }
        self.files = files;
    }

    /// The package holding `path`: the innermost.
    fn package_of(&self, path: &Path) -> usize {
        self.packages.iter().enumerate().filter(|(_, p)| path.starts_with(&p.root)).max_by_key(|(_, p)| p.root.components().count()).map_or(0, |(i, _)| i)
    }
    fn package_name(&self, i: usize) -> &str { self.packages.get(i).map_or("", |p| p.name.as_str()) }

    fn node(&self, package: Option<&str>, name: &str, version: Option<&str>, from: usize) -> Option<&Node> {
        self.nodes.iter().filter(|n| n.name == name && package.is_none_or(|p| self.package_name(n.package) == p))
            .filter(|n| match version { Some(v) => n.version.as_deref() == Some(v), None => n.version.is_none() || n.latest })
            // As dbt looks: the file's own package, the project, then the others.
            .min_by_key(|n| (n.package != from, n.package))
    }
    fn builtin(&self, i: usize) -> bool { self.packages.get(i).is_some_and(|p| p.builtin) }
    /// Whether a call in package `from` finds the macros of package `i`: with `named` before it, that one's; else its own, the
    /// project's and dbt's.
    fn reaches(&self, named: Option<&str>, from: usize, i: usize) -> bool {
        match named { Some(p) => self.package_name(i) == p || (p == builtin::NAMESPACE && self.builtin(i)), None => i == from || i == 0 || self.builtin(i) }
    }
    fn macro_(&self, package: Option<&str>, name: &str, from: usize) -> Option<&Macro> {
        self.macros.iter().filter(|m| m.declared.name == name && self.reaches(package, from, m.package)).min_by_key(|m| (m.package != from, m.package))
    }
    /// Whether macro `m` is a warehouse's own way of `name`, which package `from` dispatches in the `named` one: the project may hold it too.
    fn dispatched(&self, m: &Macro, named: Option<&str>, name: &str, from: usize) -> bool {
        builtin::general(&m.declared.name) == Some(name) && (m.package == 0 || self.reaches(named, from, m.package))
    }
    fn block(&self, package: Option<&str>, name: &str, from: usize) -> Option<(usize, &Path, &Block)> {
        self.files.iter().flat_map(|(p, path, f)| f.docs.iter().map(move |d| (*p, path.as_path(), d))).filter(|(p, _, d)| d.name == name && package.is_none_or(|want| self.package_name(*p) == want))
            .min_by_key(|(p, ..)| (*p != from, *p))
    }
    /// A description with the text of its `doc(…)` blocks in their place.
    fn told(&self, text: &str, from: usize) -> String {
        let mut out = text.trim().to_owned();
        for tag in jinja::tags(&out.clone()).into_iter().rev().filter(|t| t.kind == Kind::Expression) {
            let found = mentions_in(&out, tag.code.clone()).into_iter().find_map(|m| match m.mention { Mention::Doc { package, name } => self.block(package.as_deref(), &name, from).map(|(.., b)| b.text.clone()), _ => None });
            if let Some(found) = found { out.replace_range(tag.range, &found); }
        }
        out
    }
    fn property(&self, of: &Of, name: &str, package: Option<usize>) -> Option<(usize, &Path, &Property)> {
        self.files.iter().filter(|(p, ..)| package.is_none_or(|want| want == *p))
            .find_map(|(package, path, facts)| facts.properties.iter().find(|p| p.name == name && p.of == *of).map(|p| (*package, path.as_path(), p)))
    }

    /// Every place that `mention`, read in `file`, leads to: a dispatched macro is one for each warehouse.
    pub fn definitions(&self, mention: &Mention, file: &Path) -> Vec<Target> {
        let from = self.package_of(file);
        let Mention::Dispatch { package, name } = mention else { return self.definition(mention, file).into_iter().collect() };
        let mut found: Vec<&Macro> = self.macros.iter().filter(|m| self.dispatched(m, package.as_deref(), name, from)).collect();
        found.sort_by_key(|m| (m.package != from, m.package));
        found.into_iter().map(|m| Target { path: m.path.clone(), place: m.declared.place }).collect()
    }

    /// Where `mention`, read in `file`, leads.
    pub fn definition(&self, mention: &Mention, file: &Path) -> Option<Target> {
        let from = self.package_of(file);
        match mention {
            Mention::Ref { package, name, version } => self.node(package.as_deref(), name, version.as_deref(), from).map(|n| Target { path: n.path.clone(), place: n.place }),
            Mention::Source { source, table } => {
                let of = Of::Table { source: source.clone() };
                self.property(&of, table, Some(from)).or_else(|| self.property(&of, table, None)).map(|(_, path, p)| Target { path: path.to_owned(), place: p.place })
            }
            Mention::Macro { package, name } => self.macro_(package.as_deref(), name, from).map(|m| Target { path: m.path.clone(), place: m.declared.place }),
            Mention::Dispatch { .. } => self.definitions(mention, file).into_iter().next(),
            Mention::Doc { package, name } => self.block(package.as_deref(), name, from).map(|(_, path, b)| Target { path: path.to_owned(), place: b.place }),
        }
    }

    /// Every place in the project and its packages naming what `mention` in `file` names.
    pub fn usages(&self, mention: &Mention, file: &Path, current: &dyn Fn() -> bool) -> Option<Vec<Target>> {
        let targets = self.definitions(mention, file);
        let same = |a: &str, b: &str| a == b || builtin::general(a) == Some(b) || builtin::general(b) == Some(a);
        let alike = |m: &Mention| match (m, mention) {
            (Mention::Ref { name: a, .. }, Mention::Ref { name: b, .. }) | (Mention::Doc { name: a, .. }, Mention::Doc { name: b, .. }) => a == b,
            (Mention::Macro { name: a, .. } | Mention::Dispatch { name: a, .. }, Mention::Macro { name: b, .. } | Mention::Dispatch { name: b, .. }) => same(a, b),
            (a, b) => a == b,
        };
        let inside = self.builtin(self.package_of(file));
        let mut out = Vec::new();
        for (package, path, facts) in &self.files {
            if !current() { return None; }
            // Who calls dbt's own macros inside dbt matters only there.
            if self.builtin(*package) && !inside { continue; }
            let found = facts.mentions.iter().filter(|(m, _)| alike(m) && if targets.is_empty() { m == mention } else { self.definitions(m, path).iter().any(|t| targets.contains(t)) });
            out.extend(found.map(|(_, place)| Target { path: path.clone(), place: *place }));
        }
        Some(out)
    }

    /// What is known of `mention`, as Markdown.
    pub fn documentation(&self, mention: &Mention, file: &Path) -> Option<String> {
        let from = self.package_of(file);
        let shown = |path: &Path, package: usize| {
            let root = self.packages.first().map(|p| p.root.as_path());
            let relative = root.and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path).display().to_string();
            format!("`{relative}`{}", match self.builtin(package) { _ if package == 0 => String::new(), true => format!(" · part of dbt (`{}`)", self.package_name(package)), false => format!(" · package `{}`", self.package_name(package)) })
        };
        let (mut out, property) = match mention {
            Mention::Ref { package, name, version } => {
                let n = self.node(package.as_deref(), name, version.as_deref(), from)?;
                let version = n.version.as_ref().map(|v| format!(" v{v}{}", if n.latest { " (latest)" } else { "" })).unwrap_or_default();
                (format!("**{name}**{version} · {}\n\n{}", n.what.label(), shown(&n.path, n.package)), self.property(&Of::Node(n.what), name, Some(n.package)))
            }
            Mention::Source { source, table } => {
                let of = Of::Table { source: source.clone() };
                let found = self.property(&of, table, Some(from)).or_else(|| self.property(&of, table, None))?;
                (format!("**{source}.{table}** · source\n\n{}", shown(found.1, found.0)), Some(found))
            }
            Mention::Macro { package, name } => match self.macro_(package.as_deref(), name, from) {
                Some(m) => (format!("```sql\n{}{}\n```\n\nmacro · {}", m.declared.name, m.declared.arguments, shown(&m.path, m.package)), self.property(&Of::Macro, name, Some(m.package))),
                None => {
                    let function = FUNCTIONS.iter().find(|(f, _)| f == name && package.is_none()).map(|(_, text)| format!("**{name}** · dbt\n\n{text}"));
                    let own = || builtin::MACROS.iter().find(|(m, ..)| m == name && package.as_deref().is_none_or(|p| p == builtin::NAMESPACE)).map(|(_, arguments, text)| format!("```sql\n{name}{arguments}\n```\n\nmacro · part of dbt\n\n{text}"));
                    return function.or_else(own);
                }
            },
            Mention::Dispatch { name, .. } => {
                let found = self.definitions(mention, file);
                if found.is_empty() { return None; }
                let mut out = format!("**{name}** · the macro of the warehouse that runs, else `default__{name}`\n");
                for t in found.iter().take(20) {
                    let Some(m) = self.macros.iter().find(|m| m.path == t.path && m.declared.place == t.place) else { continue };
                    out += &format!("\n- `{}` · {}", m.declared.name, shown(&m.path, m.package));
                }
                return Some(out);
            }
            Mention::Doc { package, name } => {
                let (package, path, block) = self.block(package.as_deref(), name, from)?;
                return Some(format!("**{name}** · text block\n\n{}\n\n{}", shown(path, package), block.text));
            }
        };
        let Some((said_in, _, p)) = property else { return Some(out) };
        if let Some(text) = &p.description { out += &format!("\n\n{}", self.told(text, said_in)); }
        if !p.columns.is_empty() { out += if p.of == Of::Macro { "\n\nArguments:\n" } else { "\n\nColumns:\n" }; }
        for c in p.columns.iter().take(200) {
            let kind = c.kind.as_ref().map(|k| format!(" *{k}*")).unwrap_or_default();
            let text = c.description.as_ref().map(|d| format!(": {}", self.told(d, said_in).split_whitespace().collect::<Vec<_>>().join(" "))).unwrap_or_default();
            out += &format!("\n- `{}`{kind}{text}", c.name);
        }
        Some(out)
    }

    /// What the properties file at `path` names at a `line` and byte `column` of it.
    pub fn named_at(&self, path: &Path, line: u32, column: u32) -> Option<Mention> {
        let on = |p: &Place| p.line == line && p.start <= column && column <= p.end;
        let facts = self.files.iter().find(|(_, p, _)| p == path).map(|(_, _, f)| f)?;
        let found = facts.properties.iter().find(|p| on(&p.place)).map(|p| match &p.of {
            Of::Node(_) => Mention::Ref { package: None, name: p.name.clone(), version: None },
            Of::Table { source } => Mention::Source { source: source.clone(), table: p.name.clone() },
            Of::Macro => Mention::Macro { package: None, name: p.name.clone() },
        });
        found.or_else(|| facts.unit_tested.iter().find(|(_, p)| on(p)).map(|(name, _)| Mention::Ref { package: None, name: name.clone(), version: None }))
    }

    /// The names `wanted` can be in `file`, sorted, each once.
    pub fn suggestions(&self, wanted: &Wanted, file: &Path) -> Vec<Item> {
        let from = self.package_of(file);
        let in_package = |label: &str, package: usize| if package == from { label.to_owned() } else { format!("{label} · {}", self.package_name(package)) };
        let described = |of: &Of, name: &str, package: usize| self.property(of, name, Some(package)).and_then(|(_, _, p)| p.description.clone());
        let item = |name: &str, detail: String, documentation| Item { name: name.to_owned(), detail, documentation };
        let mut out: Vec<Item> = match wanted {
            Wanted::Nothing => Vec::new(),
            Wanted::Nodes(package) => {
                // Descriptions by name once, not a search of every file for each of thousands of models.
                let mut texts: HashMap<(usize, &str), &str> = HashMap::new();
                for (package, _, facts) in &self.files {
                    for p in facts.properties.iter().filter(|p| matches!(p.of, Of::Node(_))) {
                        if let Some(d) = &p.description { texts.entry((*package, &p.name)).or_insert(d); }
                    }
                }
                self.nodes.iter().filter(|n| package.as_ref().is_none_or(|p| self.package_name(n.package) == p) && n.path != file)
                    .map(|n| item(&n.name, in_package(n.what.label(), n.package), texts.get(&(n.package, n.name.as_str())).map(|t| (*t).to_owned()))).collect()
            }
            Wanted::Sources => self.files.iter().flat_map(|(package, _, f)| f.properties.iter().map(move |p| (*package, p)))
                .filter_map(|(package, p)| match &p.of { Of::Table { source } => Some(item(source, in_package("source", package), None)), _ => None }).collect(),
            Wanted::Tables(source) => self.files.iter().flat_map(|(package, _, f)| f.properties.iter().map(move |p| (*package, p)))
                .filter(|(_, p)| matches!(&p.of, Of::Table { source: s } if s == source))
                .map(|(package, p)| item(&p.name, in_package("source table", package), p.description.clone())).collect(),
            Wanted::Docs(package) => self.files.iter().filter(|(p, ..)| match package { Some(want) => self.package_name(*p) == want, None => !self.builtin(*p) })
                .flat_map(|(p, _, f)| f.docs.iter().map(|d| item(&d.name, in_package("text block", *p), Some(d.text.clone())))).collect(),
            Wanted::Dispatched => self.macros.iter().filter(|m| m.package == from || m.package == 0)
                .filter_map(|m| Some(item(builtin::general(&m.declared.name)?, format!("macro {}", m.declared.arguments), None))).collect(),
            Wanted::Macros(package) => {
                let mut out: Vec<Item> = self.macros.iter()
                    .filter(|m| !m.declared.name.starts_with("test_") && match package {
                        // Of dbt's own, those that models call.
                        Some(p) if p == builtin::NAMESPACE => self.builtin(m.package) && builtin::MACROS.iter().all(|(name, ..)| *name != m.declared.name) && builtin::general(&m.declared.name).is_none() && !m.declared.name.starts_with('_'),
                        Some(p) => self.package_name(m.package) == p,
                        None => m.package == from || m.package == 0,
                    })
                    .map(|m| item(&m.declared.name, format!("macro {}", m.declared.arguments), described(&Of::Macro, &m.declared.name, m.package))).collect();
                if package.as_deref() == Some(builtin::NAMESPACE) { out.extend(builtin::MACROS.iter().map(|(name, arguments, text)| item(name, format!("macro {arguments}"), Some((*text).to_owned())))); }
                if package.is_none() {
                    out.extend(FUNCTIONS.iter().map(|(name, text)| item(name, "dbt".into(), Some((*text).to_owned()))));
                    out.push(item(builtin::NAMESPACE, "package".into(), Some("dbt's own macros, which work in every warehouse: `dbt.date_trunc('day', 'created_at')`.".into())));
                    out.extend(self.packages.iter().skip(1).filter(|p| !p.name.is_empty() && !p.builtin).map(|p| item(&p.name, "package".into(), None)));
                }
                out
            }
        };
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.detail.cmp(&b.detail)));
        out.dedup_by(|a, b| a.name == b.name);
        out
    }
}

/// The version `ref` means when it names none: the greatest number, or the last name when they are not all numbers.
fn latest(versions: &[(String, Option<String>)]) -> Option<String> {
    let numbers: Option<Vec<f64>> = versions.iter().map(|(v, _)| v.parse().ok()).collect();
    match numbers {
        Some(numbers) => versions.iter().zip(numbers).max_by(|a, b| a.1.total_cmp(&b.1)).map(|((v, _), _)| v.clone()),
        None => versions.iter().map(|(v, _)| v).max().cloned(),
    }
}

/// The files below `dir` (hidden folders and links to folders left out), at most `limit`; `Some(false)` when there were
/// more, `None` when superseded.
fn walk(dir: &Path, limit: usize, out: &mut Vec<PathBuf>, current: &dyn Fn() -> bool) -> Option<bool> {
    let mut folders = vec![(dir.to_owned(), 0)];
    while let Some((dir, depth)) = folders.pop() {
        if !current() { return None; }
        let mut entries: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let Ok(kind) = entry.file_type() else { continue };
            if entry.file_name().to_string_lossy().starts_with('.') { continue; }
            if kind.is_dir() { if depth < MAX_DEPTH { folders.push((entry.path(), depth + 1)); } continue; }
            if !entry.path().extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e, "sql" | "py" | "csv" | "yml" | "yaml" | "md")) { continue; }
            if out.len() >= limit { return Some(false); }
            out.push(entry.path());
        }
    }
    Some(true)
}

/// dbt's own functions and variables a model uses most, with what each is.
const FUNCTIONS: &[(&str, &str)] = &[
    ("adapter", "The warehouse dbt runs with: `adapter.dispatch('name')()` calls its own way of a macro."),
    ("config", "Sets this model's configuration: `{{ config(materialized='table') }}`."),
    ("doc", "A text block of the project, for a description: `doc('name')`."),
    ("env_var", "An environment variable's value: `env_var('NAME', 'default')`."),
    ("is_incremental", "True when an incremental model runs on its existing table."),
    ("log", "Writes a line to dbt's log: `log(message, info=true)`."),
    ("ref", "The relation of a model, seed or snapshot, which this one then depends on: `ref('name')`."),
    ("return", "Returns a value from a macro."),
    ("run_query", "Runs a query while dbt compiles, and returns its rows."),
    ("source", "The relation of a source table: `source('source', 'table')`."),
    ("target", "The connection dbt runs with: `target.name`, `target.schema`."),
    ("this", "This model's own relation in the warehouse."),
    ("var", "A project variable's value: `var('name', 'default')`."),
];

#[cfg(test)]
#[path = "dbt/tests.rs"]
mod tests;
