//! Run Configurations: what Run and Debug start, read from the project, and the command each becomes.
//!
//! What a configuration runs with comes from one table of frameworks, by language ([`frameworks`]). Lenz finds the
//! projects in the opened folder ([`find`]) and offers what each can run (a Rails app's server and console) without any
//! setup. More are written in the project's `.lenz/run.toml`; one there with a found one's name replaces it. Run starts
//! the command in a terminal tab. Debug starts it under its language's debugger, which Lenz connects to as a Debug
//! Adapter Protocol client: the program runs until a breakpoint, then waits.
//!
//! A program runs in the environment its language server's settings give, as test runs do ([`crate::test_run`]).

use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::Read,
    path::{Component, Path, PathBuf},
};

use crate::test_run::Plan;

pub mod cpp;
pub mod dbt;
mod debuggers;
mod gdb;
pub mod environment;
mod find;
mod frameworks;
pub mod blood;
pub mod go;
pub mod java;
pub mod javascript;
pub mod kotlin;
pub mod python;
pub mod rattle;
pub mod ruby;
pub mod rubymine;
pub mod rust;
pub mod shell;
mod starts;

pub use debuggers::{Aid, Begin, Debugger, Way, GDB, LLDB, always_stops, both, built, chosen, debugged, for_file, for_kind, program_of, undebuggable, undebugged_tests, unused};
pub use find::{Found, Project, SUBPROJECTS, find};
pub(crate) use frameworks::{group_of, same_group};
pub use frameworks::{Asked, COMMAND, COMPOUND, CWD, ENV, Env, Field, FindRunner, Folders, Framework, GROUPS, Group, Icon, Input, Kind, Made, NAME, NewTests, OpenFile, Own, Part, Place, Source, Tests, framework, frameworks, runner, runners, runs_tests, same_language, swept_framework, test_framework, test_path};
pub(crate) use frameworks::{Here, made, new_tests};
pub use ruby::{Debuggable, debuggable};
pub use starts::{Starts, begin_with, beginning};

/// The project file of hand-written configurations.
pub const FILE: &str = ".lenz/run.toml";
/// The largest configuration file read.
const MAX_FILE: u64 = 256 << 10;

/// Where a configuration came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// Offered for the project as it is (a Rails app's server and console).
    Detected,
    /// Written in [`FILE`].
    #[default]
    File,
    /// The file open in the editor.
    CurrentFile,
}

/// The value of a field of a configuration's framework.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u16),
    List(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Configuration {
    pub name: String,
    pub kind: Kind,
    /// Its framework's own fields, by key (`task`, `port`); an empty one is absent.
    pub values: BTreeMap<&'static str, Value>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The folder it runs in, relative to the project (the project itself when absent).
    pub cwd: Option<String>,
    pub origin: Origin,
}

impl Configuration {
    pub fn new(name: impl Into<String>, kind: Kind) -> Self {
        Self { name: name.into(), kind, values: BTreeMap::new(), args: Vec::new(), env: Vec::new(), cwd: None, origin: Origin::File }
    }

    pub fn with(mut self, key: &'static str, value: Value) -> Self {
        self.values.insert(key, value);
        self
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.values.get(key) { Some(Value::Text(t)) => Some(t), _ => None }
    }

    pub fn number(&self, key: &str) -> Option<u16> {
        match self.values.get(key) { Some(Value::Number(n)) => Some(*n), _ => None }
    }

    pub fn list(&self, key: &str) -> &[String] {
        match self.values.get(key) { Some(Value::List(l)) => l, _ => &[] }
    }

    /// The configurations a compound lists.
    pub fn members(&self) -> &[String] {
        self.list("configurations")
    }

    /// The folder it runs in, in the opened folder `root`.
    pub(crate) fn folder(&self, root: &Path) -> PathBuf {
        self.cwd.as_ref().map_or_else(|| root.to_path_buf(), |rel| normal(&root.join(rel)))
    }

    pub(crate) fn starts_alone(&self) -> bool {
        starts_alone(self.kind)
    }

    /// What a menu row says beside its name: the command it starts.
    pub fn detail(&self) -> String {
        let args = self.args.iter().map(|a| format!(" {}", quote_arg(a))).collect::<String>();
        format!("{}{args}", (self.kind.line)(self))
    }
}

/// An entry of [`FILE`] this Lenz cannot use, kept as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    pub name: String,
    pub why: String,
    /// What it holds: an edit that would change it is refused.
    table: toml::Table,
}

/// What a project's [`FILE`] holds, or its whole list of configurations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub configurations: Vec<Configuration>,
    pub broken: Vec<Broken>,
}

impl Contents {
    /// The names taken: those that can run first.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.configurations.iter().map(|c| c.name.as_str()).chain(self.broken.iter().map(|b| b.name.as_str()))
    }

    pub fn has(&self, name: &str) -> bool {
        self.names().any(|n| n == name)
    }
}

/// A project's configurations: those in [`FILE`] first, then the `found` ones whose names it does not have. The second
/// is why the file could not be read, beside the found ones.
pub fn all(root: &Path, found: &Found) -> (Contents, Option<String>) {
    let (mut list, error) = match read(root) {
        Ok(list) => (list, None),
        Err(e) => (Contents::default(), Some(e)),
    };
    for c in &found.configurations {
        if !list.has(&c.name) { list.configurations.push(c.clone()) }
    }
    (list, error)
}

/// Why Lenz does not run `file` by itself (Run Current File), `text` being the start of it; nothing is read from disk.
pub(crate) fn unopened(file: &Path, text: &str) -> Option<&'static str> {
    let file = OpenFile { path: file.to_str().unwrap_or_default(), text, manifest: true, folder: None };
    GROUPS.iter().find_map(|g| (g.open_file)(&file)).map_or(Some(NOT_RUN), Result::err)
}

/// The configuration that runs `file` (Run or Debug Current File), `text` being the start of it, from the folder of its own
/// project; or why Lenz does not run it by itself.
pub fn open_file(root: &Path, file: &Path, text: &str) -> Result<Configuration, &'static str> {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    GROUPS.iter().find_map(|g| {
        let home = file.parent().and_then(|d| nearest(d, root, |d| g.manifests.iter().any(|m| d.join(m).is_file())));
        let manifest = home.is_some();
        let home = home.unwrap_or_else(|| root.to_path_buf());
        let c = match (g.open_file)(&OpenFile { path: &path(file.strip_prefix(&home).unwrap_or(file)), text, manifest, folder: Some((&home, root)) })? { Ok(c) => c, Err(why) => return Some(Err(why)) };
        // A language with projects in projects may name the outer one.
        let cwd = c.cwd.clone().or_else(|| home.strip_prefix(root).ok().map(path)).filter(|d| !d.is_empty());
        // A language with several programs to run a file says which.
        let with = if c.name.is_empty() { g.name } else { &c.name };
        Some(Ok(Configuration { name: format!("{with}: {}", path(file.strip_prefix(root).unwrap_or(file))), cwd, origin: Origin::CurrentFile, ..c }))
    }).unwrap_or(Err(NOT_RUN))
}

const NOT_RUN: &str = "Lenz cannot run this kind of file yet";

/// The environment `kind` runs in, in the folder `dir` of the opened `root`: its language's. What belongs to no language takes
/// that of the first one the project has. The user's choices for that folder are laid over it, except where the variables
/// `given` by a configuration choose; `Err`: a chosen version is gone.
pub(crate) fn env(kind: Kind, found: &Found, settings: &crate::semantics::provider::Settings, root: &Path, dir: &Path, given: &[(String, String)]) -> Result<Env, String> {
    env_for(kind, found, settings, root, (dir, dir), given)
}

/// The same with the choices for another folder, `of`: tests may run from a folder above their project's.
pub(crate) fn env_for(kind: Kind, found: &Found, settings: &crate::semantics::provider::Settings, root: &Path, (dir, of): (&Path, &Path), given: &[(String, String)]) -> Result<Env, String> {
    // dbt runs on the project's Python, whatever else the project has.
    let of_kind = if dbt::is(kind) { Some(&python::GROUP) } else { frameworks::group_of(kind) };
    let own = of_kind.filter(|g| !g.manifests.is_empty()).or_else(|| GROUPS.iter().copied().find(|g| found.has(g)));
    let mut env = own.map(|g| g.env(settings, root, dir)).unwrap_or_default();
    if !settings.tools.is_null() {
        let home = lenz_content::dirs::home().map(PathBuf::from).unwrap_or_default();
        environment::choose(&mut env, own, settings, given, &environment::Look::here(root, of, &home))?;
    }
    Ok(env)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FileFormat {
    #[serde(default)]
    configuration: Vec<toml::Table>,
}

/// The configurations in `root`'s [`FILE`]; none without one.
pub fn read(root: &Path) -> Result<Contents, String> {
    let path = root.join(FILE);
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Contents::default()),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    if meta.len() > MAX_FILE { return Err(format!("{FILE} is larger than {} KiB", MAX_FILE >> 10)) }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{FILE}: {e}"))?;
    parse(&text)
}

/// Parse the text of a [`FILE`]. An entry Lenz cannot use is kept aside with its reason; text that is not TOML, or an
/// entry without a name of its own, makes the whole file unreadable (entries are edited by name).
pub fn parse(text: &str) -> Result<Contents, String> {
    let file: FileFormat = toml::from_str(text).map_err(|e| format!("{FILE}: {}", e.message()))?;
    let mut contents = Contents::default();
    for table in file.configuration {
        let name = table_name(&table);
        if name.is_empty() { return Err(format!("{FILE}: a configuration has no name")) }
        if contents.has(&name) { return Err(format!("{FILE}: two configurations are named “{name}”")) }
        match Configuration::of(&name, &table) {
            Ok(c) => contents.configurations.push(c),
            Err(why) => contents.broken.push(Broken { name, why, table }),
        }
    }
    Ok(contents)
}

fn table_name(table: &toml::Table) -> String {
    table.get("name").and_then(toml::Value::as_str).unwrap_or_default().trim().to_owned()
}

/// `value`'s texts, when it is a list of them.
fn texts(value: &toml::Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|v| v.as_str().map(str::to_owned)).collect()
}

impl Configuration {
    /// The configuration one of [`FILE`]'s tables holds, or what is wrong with it.
    fn of(name: &str, table: &toml::Table) -> Result<Self, String> {
        let kind = match table.get("kind") {
            Some(toml::Value::String(id)) => framework(id).ok_or_else(|| format!("Lenz does not know the kind “{id}”"))?,
            _ => return Err("It has no kind".into()),
        };
        let mut c = Self::new(name, kind);
        for (key, value) in table {
            if key == "name" || key == "kind" { continue }
            let Some(field) = kind.fields.iter().find(|f| f.key == key) else { return Err(format!("“{key}” is not a field of {}", kind.label)) };
            let text = || value.as_str().map(|t| t.trim().to_owned()).ok_or_else(|| format!("“{key}” must be text"));
            let list = || texts(value).ok_or_else(|| format!("“{key}” must be a list of texts"));
            match (field.key, field.input) {
                ("args", _) => c.args = list()?,
                ("env", _) => {
                    let pairs = value.as_table().and_then(|t| t.iter().map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect());
                    c.env = pairs.ok_or("“env” must be a table of texts")?;
                }
                ("cwd", _) => c.cwd = Some(text()?).filter(|t| !t.is_empty()),
                (own, Input::Port) => {
                    let port = value.as_integer().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| format!("“{key}” must be a number up to 65535"))?;
                    c.values.insert(own, Value::Number(port));
                }
                (own, Input::Members) => {
                    // Each once.
                    let mut l: Vec<String> = Vec::new();
                    for name in list()? { let name = name.trim(); if !name.is_empty() && !l.iter().any(|n| n == name) { l.push(name.to_owned()) } }
                    if !l.is_empty() { c.values.insert(own, Value::List(l)); }
                }
                (own, Input::Args) => { let l = list()?; if !l.is_empty() { c.values.insert(own, Value::List(l)); } }
                (own, _) => { let t = text()?; if !t.is_empty() { c.values.insert(own, Value::Text(t)); } }
            }
        }
        c.check()?;
        Ok(c)
    }

    /// Why it cannot be written to [`FILE`] as it is, if it cannot (its name's uniqueness is the file's to check).
    pub fn check(&self) -> Result<(), &'static str> {
        for f in self.kind.fields {
            let empty = if f.key == NAME.key { self.name.trim().is_empty() } else { !self.values.contains_key(f.key) };
            if let Some(why) = f.missing.filter(|_| empty).or_else(|| f.instead_error(|key| self.values.contains_key(key))) { return Err(why) }
        }
        if let Some(cwd) = &self.cwd && (Path::new(cwd).is_absolute() || Path::new(cwd).components().any(|c| matches!(c, std::path::Component::ParentDir))) {
            return Err("The working folder must stay inside the project");
        }
        for f in self.kind.fields {
            if let Some(why) = self.text(f.key).and_then(|t| f.path_error(self.cwd.as_deref(), t)) { return Err(why) }
        }
        if self.env.iter().any(|(k, _)| !env_name(k)) { return Err("A variable's name is letters, digits and _") }
        Ok(())
    }

    /// Its `[[configuration]]` table in [`FILE`], its fields in its form's order.
    pub fn entry(&self) -> String {
        let list = |l: &[String]| format!("[{}]", l.iter().map(|a| toml_string(a)).collect::<Vec<_>>().join(", "));
        let mut out = format!("[[configuration]]\nname = {}\nkind = \"{}\"\n", toml_string(&self.name), self.kind.id);
        for f in self.kind.fields {
            let value = match f.key {
                "name" => None,
                "args" => (!self.args.is_empty()).then(|| list(&self.args)),
                "env" => (!self.env.is_empty()).then(|| {
                    let pairs: Vec<String> = self.env.iter().map(|(k, v)| format!("{} = {}", if env_name(k) { k.clone() } else { toml_string(k) }, toml_string(v))).collect();
                    format!("{{ {} }}", pairs.join(", "))
                }),
                "cwd" => self.cwd.as_deref().map(toml_string),
                key => self.values.get(key).map(|v| match v { Value::Text(t) => toml_string(t), Value::Number(n) => n.to_string(), Value::List(l) => list(l) }),
            };
            if let Some(v) = value { out.push_str(&format!("{} = {v}\n", f.key)) }
        }
        out
    }
}

fn env_name(k: &str) -> bool {
    !k.is_empty() && !k.starts_with(|c: char| c.is_ascii_digit()) && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `s` as a TOML basic string.
fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A line of arguments split as a shell splits them: spaces separate; quotes (`'…'`, `"…"`) and `\` keep them.
pub fn split_args(text: &str) -> Result<Vec<String>, &'static str> {
    let (mut out, mut word, mut quoted) = (Vec::new(), String::new(), false);
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => match chars.next() {
                Some(n @ ('"' | '\\' | '$' | '`')) => word.push(n),
                Some(n) => { word.push('\\'); word.push(n) }
                None => return Err("A quote is not closed"),
            },
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => { quote = Some(c); quoted = true }
            (None, '\\') => match chars.next() {
                Some(n) => word.push(n),
                None => return Err("It ends in a backslash"),
            },
            (None, c) if c.is_whitespace() => {
                if quoted || !word.is_empty() { out.push(std::mem::take(&mut word)); quoted = false }
            }
            (None, c) => word.push(c),
        }
    }
    if quote.is_some() { return Err("A quote is not closed") }
    if quoted || !word.is_empty() { out.push(word) }
    Ok(out)
}

/// `args` as one line [`split_args`] reads back, quoting only where needed.
pub fn join_args(args: &[String]) -> String {
    args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ")
}

pub(crate) fn quote_arg(a: &str) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_alphanumeric() || "-_./:=@%+,^".contains(c)) { a.to_owned() } else { format!("'{}'", a.replace('\'', "'\\''")) }
}

/// Environment variables written as a line (`RAILS_ENV=test PORT=3001`), split as [`split_args`] does.
pub fn split_env(text: &str) -> Result<Vec<(String, String)>, &'static str> {
    split_args(text)?.into_iter().map(|item| match item.split_once('=') {
        Some((k, v)) if env_name(k) => Ok((k.to_owned(), v.to_owned())),
        _ => Err("Write each variable as NAME=value"),
    }).collect()
}

pub fn join_env(env: &[(String, String)]) -> String {
    env.iter().map(|(k, v)| format!("{k}={}", if v.is_empty() { String::new() } else { quote_arg(v) })).collect::<Vec<_>>().join(" ")
}

/// Whether a configuration of `kind` starts one program, which a compound can start too: it neither runs tests nor is a
/// compound.
pub(crate) fn starts_alone(kind: Kind) -> bool {
    kind.tests.is_none() && kind != &COMPOUND
}

/// Why a compound does not start what it lists: nothing of that name (`None`), or a configuration of `kind`.
pub(crate) fn not_started(kind: Option<Kind>) -> String {
    match kind {
        None => format!("is not in {FILE}"),
        Some(k) if k == &COMPOUND => "is a compound, which a compound does not start".into(),
        Some(_) => "runs tests, which a compound does not start".into(),
    }
}

/// One change of [`FILE`]: a configuration in place of the one of that name (after the others when the file has none);
/// `None` deletes that one.
pub type Edit<'a> = (Option<&'a str>, Option<&'a Configuration>);

/// Make `edits` in `root`'s [`FILE`], in that order, creating it if needed: all of them or, when one cannot be made,
/// none. The rest of the file (comments, other configurations) stays as it was; the result is read back and compared
/// before it replaces the file.
pub fn save(root: &Path, edits: &[Edit]) -> Result<(), String> {
    let path = root.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => GENERAL.to_owned(),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    let mut expected = parse(&text)?;
    let mut new = text;
    for &(replacing, c) in edits {
        new = edited(&new, replacing, c)?;
        expected.configurations.retain(|b| Some(b.name.as_str()) != replacing);
        expected.broken.retain(|b| Some(b.name.as_str()) != replacing);
        if let Some(c) = c { expected.configurations.push(Configuration { origin: Origin::File, ..c.clone() }) }
    }
    let after = parse(&new).map_err(|e| format!("Lenz could not edit {FILE} safely ({e}); edit it by hand"))?;
    // A replaced one keeps its place in the file; the rest do too.
    let same = |a: &[Configuration], b: &[Configuration]| a.len() == b.len() && a.iter().all(|x| b.contains(x));
    if !same(&after.configurations, &expected.configurations) || after.broken != expected.broken { return Err(format!("Lenz could not edit {FILE} safely; edit it by hand")) }
    write_file(&path, new.as_bytes()).map_err(|e| format!("{FILE}: {e}"))
}

/// Add `list` after the configurations in `root`'s [`FILE`], creating it if needed; the rest stays as it was.
pub fn add(root: &Path, list: &[Configuration]) -> Result<(), String> {
    save(root, &list.iter().map(|c| (None, Some(c))).collect::<Vec<_>>())
}

/// `text` with the `[[configuration]]` table named `replacing` replaced by `c`'s (or removed), or `c`'s appended.
fn edited(text: &str, replacing: Option<&str>, c: Option<&Configuration>) -> Result<String, String> {
    // Tables start at lines opening with `[`; a configuration's ends where the next table starts that is not its own
    // (`[configuration.env]`).
    let own = |line: &str| line.trim_start_matches(['[', ' ', '\t']).strip_prefix("configuration").is_some_and(|rest| rest.trim_start().starts_with('.'));
    let mut starts: Vec<usize> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') && !own(line) { starts.push(at) }
        at += line.len();
    }
    let ends: Vec<usize> = starts.iter().skip(1).copied().chain([text.len()]).collect();
    let found = replacing.and_then(|name| starts.iter().zip(&ends).find(|&(&s, &e)| {
        let part = text.get(s..e).unwrap_or_default();
        part.trim_start().starts_with("[[configuration]]") && toml::from_str::<FileFormat>(part).ok()
            .is_some_and(|f| f.configuration.first().is_some_and(|x| table_name(x) == name))
    }).map(|(&s, &e)| (s, e)));
    let entry = c.map(Configuration::entry).unwrap_or_default();
    Ok(match found {
        Some((s, e)) => {
            // Comments and blank lines at the table's end belong to what follows: they stay.
            // Every bound is the start or end of a line of `text`.
            let (before, part, after) = (text.get(..s).unwrap_or_default(), text.get(s..e).unwrap_or_default(), text.get(e..).unwrap_or_default());
            let mut keep = part.len();
            for line in part.split_inclusive('\n').rev() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') { keep -= line.len() } else { break }
            }
            let tail = part.get(keep..).unwrap_or_default();
            let tail = match c {
                Some(_) if !tail.is_empty() && !tail.starts_with('\n') => format!("\n{tail}"),
                // Removed: one blank line between what was before and after it.
                None if before.ends_with("\n\n") => tail.strip_prefix('\n').unwrap_or(tail).to_owned(),
                _ => tail.to_owned(),
            };
            format!("{before}{entry}{tail}{after}")
        }
        None if c.is_none() => return Err(format!("{FILE} has no configuration named “{}”", replacing.unwrap_or_default())),
        None => {
            let mut out = text.to_owned();
            if !out.is_empty() && !out.ends_with('\n') { out.push('\n') }
            if !out.is_empty() { out.push('\n') }
            out.push_str(&entry);
            out
        }
    })
}

/// The start of the text file at `path`, `most` bytes of it.
fn head(path: &Path, most: u64) -> Option<String> {
    let mut text = Vec::new();
    std::fs::File::open(path).ok()?.take(most).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// Replace `path` with `bytes` at once: a reader sees the old file or the new one, never part of it.
fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".{}.lenz-{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("file"), std::process::id()));
    let written = std::fs::File::create(&temp).and_then(|mut f| { std::io::Write::write_all(&mut f, bytes)?; f.sync_all() });
    let renamed = written.and_then(|()| std::fs::rename(&temp, path));
    if renamed.is_err() { let _ = std::fs::remove_file(&temp); }
    renamed
}

/// How to write a [`FILE`], whatever the project's languages: a new one starts with it.
const GENERAL: &str = "# Lenz Run Configurations: Run → Run… and Debug… list these, then the ones Lenz finds itself.\n\
    # Each [[configuration]] has a name and a kind; optional for every kind: args = [...], env = { KEY = \"value\" }\n\
    # and cwd = \"sub/folder\", which its other paths are read from.\n";

/// A new [`FILE`]'s text: how to write one in this project, with what was `found` as working examples.
pub fn template(found: &Found) -> String {
    let mut out = String::from(GENERAL);
    let kinds = GROUPS.iter().filter(|g| g.manifests.is_empty() || found.has(g)).flat_map(|g| g.frameworks).map(|k| {
        let own: Vec<&str> = k.fields.iter().map(|f| f.key).filter(|key| ![NAME.key, "args", ENV.key, CWD.key].contains(key)).collect();
        format!("{} ({})", k.id, own.join(", "))
    });
    for (i, kind) in kinds.enumerate() { out.push_str(&format!("# {} {kind}\n", if i == 0 { "kind:" } else { "     " })) }
    for c in &found.configurations { out.push_str(&format!("\n{}", c.entry())) }
    if found.configurations.is_empty() { out.push_str("\n# [[configuration]]\n# name = \"Dev server\"\n# kind = \"command\"\n# program = \"bin/dev\"\n") }
    out
}

/// The command `c` runs in the opened folder `root`, in the environment `env` its language's provider settings give
/// (laid under the configuration's own variables). `cache` is where Lenz keeps files of its own.
pub fn plan(c: &Configuration, root: &Path, env: &Env, cache: &Path) -> Result<Plan, String> {
    let cwd = c.folder(root);
    if !cwd.is_dir() { return Err(format!("“{}”: its folder {} does not exist", c.name, cwd.display())) }
    let mut plan = (c.kind.plan)(c, &Place { root: root.to_path_buf(), cwd, env: env.clone(), cache: cache.to_path_buf() })?;
    plan.env.extend(c.env.iter().map(|(k, v)| (k.into(), v.into())));
    python::import_from(&mut plan.env, std::mem::take(&mut plan.imports))?;
    // The provider's own program, unless the configuration's own `PATH` finds the programs.
    let own = frameworks::group_of(c.kind).filter(|g| g.tool.is_some());
    plan.from = if env.said.is_some() { env.said.clone() } else if plan.from.is_some() { plan.from } else if c.env.iter().any(|(k, _)| k == "PATH") { None } else { own.map_or_else(|| GROUPS.iter().find_map(|g| g.from(env)), |g| g.from(env)) };
    Ok(plan)
}

/// Whether `path`, read from `cwd`, stays inside the opened folder (by its text; nothing is resolved on disk).
pub(crate) fn inside(cwd: Option<&str>, path: &str) -> bool {
    let mut depth = 0usize;
    for part in Path::new(cwd.unwrap_or_default()).join(path).components() {
        match part {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir => match depth.checked_sub(1) { Some(above) => depth = above, None => return false },
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// `path` (relative to the opened folder) as read from `cwd`: `../shared/x.rb`.
pub(crate) fn from_cwd(cwd: Option<&str>, path: &str) -> String {
    let mut from = Path::new(cwd.unwrap_or_default()).components().filter(|c| *c != Component::CurDir).peekable();
    let mut to = Path::new(path).components().filter(|c| *c != Component::CurDir).peekable();
    while from.peek().is_some() && from.peek() == to.peek() { from.next(); to.next(); }
    from.map(|_| "..".to_owned()).chain(to.map(|c| c.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/")
}

/// `path` without its `.` and `..`, by its text.
pub(crate) fn normal(path: &Path) -> PathBuf {
    path.components().fold(PathBuf::new(), |mut out, c| {
        match c { Component::ParentDir => { out.pop(); } Component::CurDir => {} c => out.push(c) }
        out
    })
}

/// The nearest folder from `cwd` up to `root` for which `has` is true.
fn nearest(cwd: &Path, root: &Path, has: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    cwd.ancestors().take_while(|d| d.starts_with(root)).find(|d| has(d)).map(Path::to_path_buf)
}

impl Place {
    /// The nearest folder from `cwd` up to `root` for which `has` is true.
    pub fn nearest(&self, has: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        nearest(&self.cwd, &self.root, has)
    }

    /// The file `path` of a field names.
    fn file(&self, path: &str) -> PathBuf {
        normal(&self.cwd.join(path))
    }

    /// `program` with `args`, then `c`'s own, started here.
    fn starts(&self, c: &Configuration, program: OsString, mut args: Vec<OsString>) -> Plan {
        args.extend(c.args.iter().map(OsString::from));
        Plan { cwd: self.cwd.clone(), program, args, env: self.env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label: c.name.clone(), from: None, tap: None, build: None, start: None, own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantics::provider::Settings;

    fn rails_app() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        std::fs::write(dir.path().join("bin/rails"), "#!/usr/bin/env ruby\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path().join("bin/rails"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(dir.path().join("Gemfile"), "source \"https://rubygems.org\"\ngem \"rails\"\ngem \"debug\"\n").unwrap();
        std::fs::write(dir.path().join("Gemfile.lock"), "GEM\n  specs:\n    debug (1.12.0)\n      irb (~> 1.10)\n\nDEPENDENCIES\n  debug\n  rails\n").unwrap();
        dir
    }

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    fn strings(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn every_framework_has_the_common_fields_and_reads_back_all_of_its_own() {
        assert_eq!(frameworks().map(|k| k.id).collect::<Vec<_>>(), ["rails-server", "rails-console", "rake", "ruby", "rspec", "minitest", "go", "go-test", "python", "django", "pytest", "unittest", "django-test", "java", "kotlin", "maven", "gradle", "junit", "package-script", "node", "vitest", "jest", "node-test", "bun", "bun-test", "cargo", "cargo-test", "cmake", "cpp-test", "ctest", "c-file", "c-program", "blood", "blood-test", "rattle", "rattle-test", "shell", "bats", "dbt", "command", "compound", "undebugged"]);
        for kind in frameworks().filter(|k| *k != &COMPOUND) {
            for common in ["name", "args", "env", "cwd"] { assert!(kind.fields.iter().any(|f| f.key == common), "{} {common}", kind.id) }
            let mut c = Configuration::new(format!("All of {}", kind.id), kind);
            c.args = vec!["a b".into()];
            c.env = vec![("K".into(), "v \"q\"".into())];
            c.cwd = Some("sub".into());
            for f in kind.fields.iter().filter(|f| !["name", "args", "env", "cwd"].contains(&f.key)) {
                c = c.with(f.key, match f.input { Input::Port => Value::Number(4000), Input::Args => Value::List(vec!["-W0".into()]), _ => Value::Text("x y".into()) });
            }
            // Of two fields that stand for each other, only one is filled.
            for (other, ..) in kind.fields.iter().filter_map(|f| f.instead) { c.values.remove(other); }
            assert_eq!(parse(&c.entry()).unwrap().configurations, [c.clone()], "{}", kind.id);
        }
    }

    #[test]
    fn a_compound_lists_configurations_and_has_no_settings_of_its_own() {
        let c = Configuration::new("All", &COMPOUND).with("configurations", Value::List(vec!["api".into(), "web: dev".into()]));
        assert_eq!(c.entry(), "[[configuration]]\nname = \"All\"\nkind = \"compound\"\nconfigurations = [\"api\", \"web: dev\"]\n");
        assert_eq!(parse(&c.entry()).unwrap().configurations, std::slice::from_ref(&c));
        assert_eq!(c.detail(), "api, web: dev");
        let why = |more: &str| parse(&format!("[[configuration]]\nname = \"All\"\nkind = \"compound\"\n{more}\n")).unwrap().broken.remove(0).why;
        for (key, line) in [("args", "args = []"), ("env", "env = {}"), ("cwd", "cwd = \"web\"")] {
            assert_eq!(why(&format!("configurations = [\"api\"]\n{line}")), format!("“{key}” is not a field of Compound"));
        }
        assert_eq!(why(""), "Choose the configurations it starts");
        assert_eq!(why("configurations = []"), "Choose the configurations it starts");
        assert_eq!(why("configurations = \"api\""), "“configurations” must be a list of texts");
    }

    #[test]
    fn a_compound_is_debugged_when_one_of_its_configurations_can_be() {
        let list = |members: &[&str]| Configuration::new("All", &COMPOUND).with("configurations", Value::List(members.iter().map(|m| m.to_string()).collect()));
        let file = Contents { configurations: vec![
            Configuration::new("app", &ruby::RUBY), Configuration::new("plain", &frameworks::UNDEBUGGED), Configuration::new("specs", &ruby::RSPEC), list(&["app"]),
            Configuration { origin: Origin::Detected, ..Configuration::new("found", &ruby::RUBY) },
        ], broken: Vec::new() };
        let why = |c: &Configuration| undebuggable(c, &file, &Found::default());
        assert_eq!(why(&list(&["plain", "app"])), None);
        for members in [&["plain"][..], &["specs"], &["All"], &["found"], &["gone"]] { assert_eq!(why(&list(members)), Some("None of its configurations has a debugger"), "{members:?}") }
        assert_eq!(why(&file.configurations[0]), None);
        assert_eq!(why(&file.configurations[1]), Some("Lenz has no debugger for this yet"));
    }

    #[test]
    fn a_rails_app_offers_its_server_and_console() {
        let app = rails_app();
        let names: Vec<String> = all(app.path(), &find(app.path(), [], &Settings::default())).0.configurations.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Rails server", "Rails console"]);
        assert!(find(tempfile::tempdir().unwrap().path(), [], &Settings::default()).configurations.is_empty());
    }

    #[test]
    fn the_project_file_comes_first_and_replaces_a_detected_name() {
        let app = rails_app();
        std::fs::create_dir_all(app.path().join(".lenz")).unwrap();
        std::fs::write(app.path().join(FILE), "[[configuration]]\nname = \"Rails server\"\nkind = \"rails-server\"\nargs = [\"-p\", \"4000\"]\n\n\
            [[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\nenv = { VERBOSE = \"1\" }\n").unwrap();
        let (Contents { configurations: list, .. }, error) = all(app.path(), &find(app.path(), [], &Settings::default()));
        assert_eq!(error, None);
        let shown: Vec<(&str, Origin)> = list.iter().map(|c| (c.name.as_str(), c.origin)).collect();
        assert_eq!(shown, [("Rails server", Origin::File), ("Seed", Origin::File), ("Rails console", Origin::Detected)]);
        assert_eq!(list[0].detail(), "bin/rails server -p 4000");
        assert_eq!(list[1].detail(), "rake db:seed");
    }

    #[test]
    fn a_bad_file_says_why_and_detected_ones_remain() {
        let app = rails_app();
        std::fs::create_dir_all(app.path().join(".lenz")).unwrap();
        for (text, says) in [
            ("[[configuration]]\nname = ", ".lenz/run.toml: "),
            ("[[configuration]]\nkind = \"rake\"\n", "a configuration has no name"),
            ("[[settings]]\nname = \"x\"\n", "settings"),
            ("[[configuration]]\nname = \"a\"\nkind = \"rails-server\"\n[[configuration]]\nname = \"a\"\nkind = \"go\"\n", "two configurations are named “a”"),
        ] {
            std::fs::write(app.path().join(FILE), text).unwrap();
            let (list, error) = all(app.path(), &find(app.path(), [], &Settings::default()));
            assert!(error.as_deref().is_some_and(|e| e.contains(says)), "{text}: {error:?}");
            assert_eq!((list.configurations.len(), list.broken.len()), (2, 0));
        }
    }

    #[test]
    fn an_entry_this_lenz_cannot_use_is_listed_with_its_reason_and_kept_as_written() {
        let text = "[[configuration]]\nname = \"API\"\nkind = \"zig\"\npackage = \"./cmd/api\"  # theirs\n\n[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n\n[[configuration]]\nname = \"Typo\"\nkind = \"rake\"\ntaks = \"x\"\n";
        let c = parse(text).unwrap();
        assert_eq!(c.configurations.iter().map(|c| &*c.name).collect::<Vec<_>>(), ["Seed"]);
        assert_eq!(c.broken.iter().map(|b| (&*b.name, &*b.why)).collect::<Vec<_>>(), [("API", "Lenz does not know the kind “zig”"), ("Typo", "“taks” is not a field of Rake task")]);
        let seed = Configuration::new("Seed", &ruby::RAKE).with("task", Value::Text("db:reset".into()));
        assert_eq!(edited(text, Some("Seed"), Some(&seed)).unwrap(), text.replace("db:seed", "db:reset"), "the others stay byte for byte");
        // Written through `save` and `add`, removed by its name, and its name is taken.
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".lenz")).unwrap();
        std::fs::write(d.path().join(FILE), text).unwrap();
        save(d.path(), &[(Some("Seed"), Some(&seed))]).unwrap();
        add(d.path(), &[Configuration::new("Console", &ruby::RAILS_CONSOLE)]).unwrap();
        save(d.path(), &[(Some("Typo"), None)]).unwrap();
        let after = read(d.path()).unwrap();
        assert_eq!((after.names().collect::<Vec<_>>(), &after.broken[..]), (vec!["Seed", "Console", "API"], &c.broken[..1]));
        assert!(save(d.path(), &[(Some("Seed"), Some(&Configuration { name: "API".into(), ..seed }))]).unwrap_err().contains("two configurations are named “API”"));
        for (entry, why) in [
            ("kind = \"rake\"\n", "A Rake task needs its task"),
            ("task = \"x\"\n", "It has no kind"),
            ("kind = \"rails-server\"\nport = 70000\n", "“port” must be a number up to 65535"),
            ("kind = \"ruby\"\nscript = 1\n", "“script” must be text"),
            ("kind = \"rake\"\ntask = \"x\"\nargs = \"y\"\n", "“args” must be a list of texts"),
            ("kind = \"rake\"\ntask = \"x\"\nenv = { A = 1 }\n", "“env” must be a table of texts"),
            ("kind = \"command\"\nprogram = \"y\"\ncwd = \"../out\"\n", "The working folder must stay inside the project"),
        ] {
            let broken = parse(&format!("[[configuration]]\nname = \"x\"\n{entry}")).unwrap().broken;
            assert_eq!(broken.iter().map(|b| (&*b.name, &*b.why)).collect::<Vec<_>>(), [("x", why)]);
        }
    }

    #[test]
    fn plans_use_the_projects_executables_and_the_ruby_environment() {
        let app = rails_app();
        let root = app.path();
        let ruby = Env { vars: vec![("PATH".to_owned(), "/rubies/3.3/bin".to_owned())], ..Env::default() };
        let server = plan(&find(root, [], &Settings::default()).configurations[0], root, &ruby, Path::new("")).unwrap();
        assert_eq!((PathBuf::from(&server.program), strings(&server.args)), (root.join("bin/rails"), vec!["server".to_owned()]));
        assert!(server.env.contains(&("DISABLE_SPRING".into(), "1".into())));
        assert_eq!(server.env[0], ("PATH".into(), "/rubies/3.3/bin".into()));
        let rake = Configuration { args: vec!["X=1".into()], env: vec![("A".into(), "b".into())], ..Configuration::new("Seed", &ruby::RAKE).with("task", text("db:seed")) };
        let p = plan(&rake, root, &Env::default(), Path::new("")).unwrap();
        assert_eq!((p.program.to_string_lossy().into_owned(), strings(&p.args)), ("bundle".into(), vec!["exec".into(), "rake".into(), "db:seed".into(), "X=1".into()]));
        assert_eq!(p.env.last().unwrap(), &("A".into(), "b".into()));
        std::fs::write(root.join("script.rb"), "puts 1\n").unwrap();
        let script = plan(&open_file(root, &root.join("script.rb"), "").unwrap(), root, &Env::default(), Path::new("")).unwrap();
        assert_eq!(strings(&script.args), ["exec", "ruby", &root.join("script.rb").to_string_lossy()]);
        assert!(plan(&open_file(root, &root.join("gone.rb"), "").unwrap(), root, &Env::default(), Path::new("")).unwrap_err().contains("does not exist"));
        let mut elsewhere = find(root, [], &Settings::default()).configurations[0].clone();
        elsewhere.cwd = Some("missing".into());
        assert!(plan(&elsewhere, root, &Env::default(), Path::new("")).is_err());
        let not_rails = tempfile::tempdir().unwrap();
        assert!(plan(&find(root, [], &Settings::default()).configurations[1], not_rails.path(), &Env::default(), Path::new("")).unwrap_err().contains("bin/rails"));
    }

    #[test]
    fn structured_fields_become_flags_and_variables() {
        let app = rails_app();
        let root = app.path();
        let ruby = Env { vars: vec![("RUBYOPT".to_owned(), "-W0".to_owned())], ..Env::default() };
        let server = Configuration { args: vec!["--pid".into(), "x.pid".into()], ..Configuration::new("Web", &ruby::RAILS_SERVER).with("host", text("127.0.0.1")).with("port", Value::Number(3443)).with("environment", text("staging")).with("ruby_args", Value::List(vec!["-rprofile".into()])) };
        let p = plan(&server, root, &ruby, Path::new("")).unwrap();
        assert_eq!(strings(&p.args), ["server", "-b", "127.0.0.1", "-p", "3443", "-e", "staging", "--pid", "x.pid"]);
        assert_eq!(p.env.iter().rev().find(|(k, _)| k == "RUBYOPT").unwrap().1, "-W0 -rprofile");
        assert!(!p.env.iter().any(|(k, _)| k == "RAILS_ENV"), "the server takes -e");
        // What the arguments give themselves is not given twice (RubyMine's SSL binding: `-b 'ssl://…'`).
        let ssl = Configuration { args: vec!["-b".into(), "ssl://app.dev:3443?key=k".into(), "--port=4000".into()], ..server.clone() };
        let p = plan(&ssl, root, &Env::default(), Path::new("")).unwrap();
        assert_eq!(strings(&p.args), ["server", "-e", "staging", "-b", "ssl://app.dev:3443?key=k", "--port=4000"]);
        let specs = Configuration::new("Specs", &ruby::RSPEC).with("path", text("spec/models")).with("test", text("is valid")).with("environment", text("test"));
        let p = plan(&specs, root, &Env::default(), Path::new("")).unwrap();
        assert_eq!((p.program.to_string_lossy().into_owned(), strings(&p.args)), ("bundle".into(), vec!["exec".into(), "rspec".into(), "spec/models".into(), "-e".into(), "is valid".into()]));
        assert!(p.env.contains(&("RAILS_ENV".into(), "test".into())));
        assert!(p.env.contains(&("DISABLE_SPRING".into(), "1".into())), "Spring's server would run them without the reporter or debugger");
        let all = Configuration::new("All", &ruby::MINITEST);
        assert!(all.check().is_ok(), "a test run without a path runs them all");
        let p = plan(&all.with("path", text("test/models/user_test.rb")).with("test", text("test_valid")), root, &Env::default(), Path::new("")).unwrap();
        assert_eq!((PathBuf::from(&p.program), strings(&p.args)), (root.join("bin/rails"), vec!["test".into(), "test/models/user_test.rb".into(), "-n".into(), "test_valid".into()]));
        assert!(p.env.contains(&("DISABLE_SPRING".into(), "1".into())));
        assert_eq!(parse(&server.entry()).unwrap().configurations, [server]);
    }

    /// `path` under `root` with its folders, executable when `run`.
    fn put(root: &Path, path: &str, run: bool) {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), "").unwrap();
        #[cfg(unix)]
        if run {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root.join(path), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn a_configurations_paths_and_tools_are_read_from_its_own_folder() {
        let d = tempfile::tempdir().unwrap();
        for (path, run) in [("backend/Gemfile", false), ("backend/bin/rails", true), ("backend/script/x.rb", false), ("backend/bin/work", false), ("backend/engines/pay/spec/a_spec.rb", false), ("backend/config/environments/staging.rb", false), ("shared/y.rb", false)] { put(d.path(), path, run) }
        let run = |c: &Configuration| plan(c, d.path(), &Env::default(), Path::new("")).unwrap();
        let at = |c: Configuration, cwd: &str| Configuration { cwd: Some(cwd.into()), ..c };
        let server = at(Configuration::new("S", &ruby::RAILS_SERVER), "backend");
        assert_eq!(run(&server).program, d.path().join("backend/bin/rails"));
        assert_eq!(run(&at(server.clone(), "backend/engines/pay")).program, d.path().join("backend/bin/rails"), "the nearest above");
        assert_eq!(plan(&at(server, "shared"), d.path(), &Env::default(), Path::new("")).unwrap_err(), "“S” needs an executable bin/rails in shared or above it");
        let script = at(Configuration::new("X", &ruby::RUBY).with("script", text("script/x.rb")), "backend");
        assert_eq!(strings(&run(&script).args), ["exec", "ruby", &d.path().join("backend/script/x.rb").to_string_lossy()]);
        assert_eq!(strings(&run(&script.clone().with("script", text("../shared/y.rb"))).args), ["exec", "ruby", &d.path().join("shared/y.rb").to_string_lossy()], "as the file is named elsewhere, for breakpoints");
        let spec = at(Configuration::new("P", &ruby::RSPEC).with("path", text("spec")).with("test", text("is valid")), "backend/engines/pay");
        assert_eq!((run(&spec).program, strings(&run(&spec).args)), ("bundle".into(), vec!["exec".into(), "rspec".into(), "spec".into(), "-e".into(), "is valid".into()]), "the bundle above it");
        // A folder with a bundle of its own does not take the binstub of the one above.
        put(d.path(), "backend/bin/rspec", true);
        assert_eq!(run(&spec).program, d.path().join("backend/bin/rspec"));
        put(d.path(), "backend/engines/pay/Gemfile", false);
        assert_eq!(run(&spec).program, "bundle");
        let command = |program: &str| run(&at(Configuration::new("C", &COMMAND).with("program", text(program)), "backend")).program;
        assert_eq!((command("bin/work"), command("work"), command("/opt/work")), (d.path().join("backend/bin/work").into(), "work".into(), "/opt/work".into()));
    }

    #[test]
    fn a_path_stays_inside_the_opened_folder() {
        assert!(inside(Some("backend"), "../shared/y.rb") && inside(None, "a/../b.rb"));
        assert!(!inside(Some("backend"), "../../y.rb") && !inside(None, "../y.rb") && !inside(None, "/etc/x.rb"));
        assert_eq!((from_cwd(Some("backend/app"), "shared/y.rb"), from_cwd(Some("backend"), "backend/x.rb"), from_cwd(None, "x.rb")),
            ("../../shared/y.rb".into(), "x.rb".into(), "x.rb".into()));
        let refused = Err("The path must stay inside the project");
        assert_eq!(Configuration::new("X", &ruby::RUBY).with("script", text("../x.rb")).check(), refused);
        assert_eq!(Configuration::new("C", &COMMAND).with("program", text("../bin/x")).check(), refused);
        for program in ["/opt/x", "x", "bin/x"] { assert_eq!(Configuration::new("C", &COMMAND).with("program", text(program)).check(), Ok(()), "{program}") }
        assert!(parse("[[configuration]]\nname = \"x\"\nkind = \"rspec\"\nexample = \"y\"\n").unwrap().broken[0].why.contains("“example” is not a field of RSpec"));
    }

    #[test]
    fn removing_a_configuration_takes_its_sub_tables_and_never_gives_them_to_an_entry_lenz_cannot_use() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let go = "[[configuration]]\nname = \"API\"\nkind = \"go\"\npackage = \"./cmd/api\"\n\n";
        let seed = "[[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\n\n";
        std::fs::write(&file, format!("{go}{seed}[configuration.env]\nRAILS_ENV = \"production\"\n")).unwrap();
        save(d.path(), &[(Some("Seed"), None)]).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), go);
        // A header written in a way Lenz does not look for: refused, not given to the entry above.
        let odd = format!("{go}{seed}[\"configuration\".env]\nRAILS_ENV = \"production\"\n");
        std::fs::write(&file, &odd).unwrap();
        assert!(save(d.path(), &[(Some("Seed"), None)]).is_err_and(|e| e.contains("edit it by hand")));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), odd);
    }

    #[test]
    fn a_plans_ruby_is_the_providers_not_one_on_the_configurations_own_path() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "bin/ruby", true);
        let path = d.path().join("bin").to_string_lossy().into_owned();
        let command = Configuration::new("C", &COMMAND).with("program", text("true"));
        assert_eq!(plan(&command, d.path(), &Env { vars: vec![("PATH".into(), path.clone())], ..Env::default() }, Path::new("")).unwrap().from, Some(format!("Ruby from providers.ruby-lsp: {path}/ruby")));
        let own = Configuration { env: vec![("PATH".into(), path)], ..command };
        assert_eq!(plan(&own, d.path(), &Env::default(), Path::new("")).unwrap().from, None);
    }

    #[test]
    fn debug_wraps_the_command_in_the_bundles_rdbg_and_needs_the_gem() {
        let app = rails_app();
        let root = app.path();
        let server = plan(&find(root, [], &Settings::default()).configurations[0], root, &Env::default(), Path::new("")).unwrap();
        let d = debuggers::under_server(&ruby::RDBG, server, root, Path::new("/run/lenz/dap.sock")).unwrap();
        assert_eq!(d.program, OsString::from("bundle"));
        assert_eq!(strings(&d.args), ["exec", "rdbg", "--open", "--sock-path=/run/lenz/dap.sock", "-c", "--", &root.join("bin/rails").to_string_lossy(), "server"]);
        assert_eq!(d.label, "Debug Rails server");
        assert_eq!(d.cwd, root);
        std::fs::write(root.join("Gemfile.lock"), "GEM\n  specs:\n    rails (8.1.0)\n\nDEPENDENCIES\n  rails\n").unwrap();
        assert!(ruby::debug_gem(root, root).unwrap_err().contains("gem \"debug\""));
        std::fs::remove_file(root.join("Gemfile.lock")).unwrap();
        assert!(ruby::debug_gem(root, root).unwrap_err().contains("bundle install"));
        // Outside a bundle, the rdbg on PATH.
        let plain = tempfile::tempdir().unwrap();
        std::fs::write(plain.path().join("a.rb"), "").unwrap();
        let p = plan(&open_file(plain.path(), &plain.path().join("a.rb"), "").unwrap(), plain.path(), &Env::default(), Path::new("")).unwrap();
        put(plain.path(), "bin/rdbg", true);
        let found = Plan { env: vec![("PATH".into(), plain.path().join("bin").into())], ..p.clone() };
        assert_eq!(debuggers::under_server(&ruby::RDBG, found, plain.path(), Path::new("/s")).unwrap().program, OsString::from("rdbg"));
        let missing = Plan { env: vec![("PATH".into(), plain.path().join("none").into())], ..p };
        assert_eq!(debuggers::under_server(&ruby::RDBG, missing, plain.path(), Path::new("/s")).unwrap_err(), "Debugging needs Ruby's debug gem: run `gem install debug`");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn debuggable_programs_are_the_live_processes_sockets_in_the_gems_folders() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        let _live = std::os::unix::net::UnixListener::bind(dir.path().join(format!("rdbg-{me}-web"))).unwrap();
        let _ended = std::os::unix::net::UnixListener::bind(dir.path().join("rdbg-999999999")).unwrap();
        std::fs::write(dir.path().join(format!("rdbg-{me}x")), "").unwrap();
        std::fs::write(dir.path().join("other"), "").unwrap();
        let found = ruby::debuggable_in(&[dir.path().to_path_buf(), dir.path().join("missing")]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].pid, found[0].socket.file_name().unwrap().to_str()), (me, Some(format!("rdbg-{me}-web").as_str())));
        assert!(!found[0].what.is_empty() && !found[0].what.contains('\0'));
    }

    #[test]
    fn arguments_and_variables_read_back_as_written() {
        let args = split_args(r#"-p 3000 --name "a b" 'it''s' x\ y "q\"uote" ''"#).unwrap();
        assert_eq!(args, ["-p", "3000", "--name", "a b", "its", "x y", "q\"uote", ""]);
        assert_eq!(split_args(&join_args(&args)).unwrap(), args);
        assert_eq!(join_args(&["-e".into(), "it's".into()]), r"-e 'it'\''s'");
        assert_eq!(split_args("\"open"), Err("A quote is not closed"));
        assert_eq!(split_args("x\\"), Err("It ends in a backslash"));
        let env = split_env("RAILS_ENV=test GREETING='hi there' EMPTY=").unwrap();
        assert_eq!(env, [("RAILS_ENV".into(), "test".into()), ("GREETING".into(), "hi there".into()), ("EMPTY".into(), String::new())]);
        assert_eq!(split_env(&join_env(&env)).unwrap(), env);
        assert_eq!(split_env("1X=2"), Err("Write each variable as NAME=value"));
        assert_eq!(split_env("loose"), Err("Write each variable as NAME=value"));
    }

    #[test]
    fn saving_replaces_one_configuration_and_keeps_the_rest_of_the_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join(".lenz")).unwrap();
        let text = "# my notes\n\n[[configuration]]\nname = \"Seed\" # inline\nkind = \"rake\"\ntask = \"db:seed\"\n\n# about the server\n[[configuration]]\nname = \"Web\"\nkind = \"rails-server\"\nargs = [\"-p\", \"3001\"]\n";
        std::fs::write(root.join(FILE), text).unwrap();
        let mut web = read(root).unwrap().configurations.remove(1);
        web.name = "Web \"main\"".into();
        web.args = vec!["-p".into(), "4000".into()];
        web.env = vec![("RAILS_ENV".into(), "development".into())];
        web.cwd = Some("app dir".into());
        save(root, &[(Some("Web"), Some(&web))]).unwrap();
        let after = std::fs::read_to_string(root.join(FILE)).unwrap();
        assert!(after.starts_with("# my notes\n\n[[configuration]]\nname = \"Seed\" # inline\nkind = \"rake\"\ntask = \"db:seed\"\n\n# about the server\n"), "{after}");
        assert_eq!(read(root).unwrap().configurations[1], web);
        // Seed changed: its trailing comment stays for Web.
        let mut seed = read(root).unwrap().configurations.remove(0);
        seed = seed.with("task", Value::Text("db:reset".into()));
        save(root, &[(Some("Seed"), Some(&seed))]).unwrap();
        let after = std::fs::read_to_string(root.join(FILE)).unwrap();
        assert!(after.contains("task = \"db:reset\"\n\n# about the server\n[[configuration]]\nname = \"Web \\\"main\\\"\""), "{after}");
        // A detected one saved is added; deleting removes only that table.
        let console = Configuration { origin: Origin::Detected, ..Configuration::new("Rails console", &ruby::RAILS_CONSOLE) };
        save(root, &[(Some("Rails console"), Some(&console))]).unwrap();
        assert_eq!(read(root).unwrap().configurations.len(), 3);
        save(root, &[(Some("Seed"), None)]).unwrap();
        let names: Vec<String> = read(root).unwrap().configurations.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Web \"main\"", "Rails console"]);
        assert!(std::fs::read_to_string(root.join(FILE)).unwrap().starts_with("# my notes\n\n# about the server\n"));
        // A name another one has is refused, and so is an incomplete one; the file stays.
        let before = std::fs::read_to_string(root.join(FILE)).unwrap();
        let dup = Configuration { name: "Rails console".into(), ..console.clone() };
        assert!(save(root, &[(Some("Web \"main\""), Some(&dup))]).unwrap_err().contains("two configurations are named"));
        assert_eq!(Configuration::new("Rails console", &ruby::RAKE).check(), Err("A Rake task needs its task"));
        assert_eq!(Configuration { cwd: Some("../x".into()), ..console.clone() }.check(), Err("The working folder must stay inside the project"));
        assert_eq!(std::fs::read_to_string(root.join(FILE)).unwrap(), before);
        // Adding to a project without the file creates it, with its instructions.
        let fresh = tempfile::tempdir().unwrap();
        add(fresh.path(), &[console, Configuration::new("Seed", &ruby::RAKE).with("task", Value::Text("db:seed".into()))]).unwrap();
        assert_eq!(read(fresh.path()).unwrap().configurations.len(), 2);
        assert!(std::fs::read_to_string(fresh.path().join(FILE)).unwrap().starts_with("# Lenz Run Configurations"));
    }

    #[test]
    fn rubymine_configurations_become_lenz_ones_and_the_rest_say_why() {
        let d = rails_app();
        let root = d.path().canonicalize().unwrap();
        std::fs::write(root.join("Gemfile"), "source 'https://rubygems.org'\n").unwrap();
        std::fs::create_dir_all(root.join(".run")).unwrap();
        std::fs::create_dir_all(root.join(".idea/runConfigurations")).unwrap();
        std::fs::create_dir_all(root.join(".run/sub")).unwrap();
        let file = |name: &str, body: &str| std::fs::write(root.join(name), format!("<component name=\"ProjectRunConfigurationManager\">\n{body}\n</component>\n")).unwrap();
        file(".run/Rails Server (Development).run.xml", r#"<configuration default="false" name="Rails Server (Development)" type="RailsRunConfigurationType" factoryName="Rails">
    <RAILS_SERVER_CONFIG_SETTINGS_ID NAME="RUBY_ARGS" VALUE="" />
    <RAILS_SERVER_CONFIG_SETTINGS_ID NAME="WORK DIR" VALUE="$PROJECT_DIR$" />
    <envs><env name="REDIS_URL" value="redis://localhost:6379" /></envs>
    <EXTENSION ID="BundlerRunConfigurationExtension" BUNDLE_MODE="AUTO" bundleExecEnabled="true" />
    <RAILS_SERVER_CONFIG_SETTINGS_ID NAME="SCRIPT_ARGS" VALUE="--pid tmp/pids/website.pid" />
    <RAILS_SERVER_CONFIG_SETTINGS_ID NAME="PORT" VALUE="3000" />
    <RAILS_SERVER_CONFIG_SETTINGS_ID NAME="IP" VALUE="0.0.0.0" />
    <RAILS_SERVER_CONFIG_SETTINGS_ID NAME="ENVIRONMENT_TYPE" VALUE="development" />
    <method v="2" />
  </configuration>"#);
        file(".run/migrate.run.xml", r#"<configuration default="false" name="migrate" type="RakeRunConfigurationType" factoryName="Rake">
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="RUBY_ARGS" VALUE="-W0" />
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="WORK DIR" VALUE="$MODULE_DIR$" />
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="RAKE_TASK_NAME" VALUE="db:migrate" />
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="RAKE_TASK_ARGS" VALUE="" />
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="RAKE_TASK_OPTION_TRACE" VALUE="true" />
  </configuration>"#);
        file(".run/sub/IRB_ pagy.run.xml", r#"<configuration default="false" name="Rails Console" type="IrbRunConfigurationType" factoryName="IRB console">
    <IRB_RUN_CONFIG NAME="RUBY_ARGS" VALUE="" />
    <IRB_RUN_CONFIG NAME="WORK DIR" VALUE="$MODULE_DIR$" />
    <IRB_RUN_CONFIG NAME="SCRIPT_PATH" VALUE="$MODULE_DIR$/bin/rails" />
    <IRB_RUN_CONFIG NAME="SCRIPT_ARGS" VALUE="console --sandbox" />
    <IRB_RUN_CONFIG NAME="CONSOLE_TYPE" VALUE="RAILS" />
  </configuration>"#);
        file(".idea/runConfigurations/decrypt.xml", r#"<configuration default="false" name="decrypt" type="RubyRunConfigurationType" factoryName="Ruby">
    <RUBY_RUN_CONFIG NAME="RUBY_ARGS" VALUE="-e $stdout.sync=true;$stderr.sync=true;load($0=ARGV.shift)" />
    <RUBY_RUN_CONFIG NAME="WORK DIR" VALUE="$MODULE_DIR$/lib" />
    <RUBY_RUN_CONFIG NAME="SCRIPT_PATH" VALUE="$MODULE_DIR$/bin/R3EXS" />
    <RUBY_RUN_CONFIG NAME="SCRIPT_ARGS" VALUE="-v decrypt &quot;./Game One.rgss3a&quot;" />
  </configuration>
  <configuration default="false" name="backend" type="RubyRunConfigurationType" factoryName="Ruby">
    <RUBY_RUN_CONFIG NAME="WORK DIR" VALUE="$PROJECT_DIR$/lib" />
    <RUBY_RUN_CONFIG NAME="SCRIPT_PATH" VALUE="$PROJECT_DIR$/lib/script/x.rb" />
  </configuration>
  <configuration default="false" name="publish" type="ShConfigurationType">
    <option name="SCRIPT_TEXT" value="./bin/publish --dry" />
    <option name="SCRIPT_WORKING_DIRECTORY" value="$PROJECT_DIR$" />
    <option name="INTERPRETER_PATH" value="/bin/zsh" />
    <option name="EXECUTE_SCRIPT_FILE" value="false" />
    <envs />
  </configuration>
  <configuration default="false" name="remote" type="RubyRemoteDebugConfigurationType" factoryName="Ruby remote debug" />
  <configuration default="false" name="outside" type="RakeRunConfigurationType" factoryName="Rake">
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="WORK DIR" VALUE="/elsewhere" />
    <RAKE_RUN_CONFIG_SETTINGS_ID NAME="RAKE_TASK_NAME" VALUE="x" />
  </configuration>"#);
        std::fs::write(root.join(".idea/workspace.xml"), r#"<?xml version="1.0" encoding="UTF-8"?>
<project version="4">
  <component name="RunManager" selected="RSpec.stories">
    <configuration name="stories" type="RSpecRunConfigurationType" factoryName="RSpec" temporary="true" nameIsGenerated="true">
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="TEST_SCRIPT_PATH" VALUE="$MODULE_DIR$/spec/requests/stories_spec.rb" />
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="TEST_TEST_TYPE" VALUE="TEST_SCRIPT" />
    </configuration>
    <configuration name="all specs" type="RSpecRunConfigurationType" factoryName="RSpec">
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="TESTS_FOLDER_PATH" VALUE="$MODULE_DIR$/spec" />
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="TEST_FILE_MASK" VALUE="**/*_spec.rb" />
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="TEST_TEST_TYPE" VALUE="ALL_IN_FOLDER" />
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="SPEC_ARGS" VALUE="--fail-fast" />
      <envs><env name="RACK_ENV" value="test" /></envs>
    </configuration>
    <configuration name="tests" type="TestUnitRunConfigurationType" factoryName="Test::Unit/Shoulda/Minitest">
      <RTEST_RUN_CONFIG_SETTINGS_ID NAME="RUBY_ARGS" VALUE="-Itest" />
      <RTEST_RUN_CONFIG_SETTINGS_ID NAME="TEST_SCRIPT_PATH" VALUE="$MODULE_DIR$/test/models/user_test.rb" />
      <RTEST_RUN_CONFIG_SETTINGS_ID NAME="TEST_METHOD_NAME" VALUE="test_valid" />
      <RTEST_RUN_CONFIG_SETTINGS_ID NAME="TEST_TEST_TYPE" VALUE="TEST_SCRIPT" />
    </configuration>
    <configuration default="true" type="RSpecRunConfigurationType" factoryName="RSpec">
      <RSPEC_RUN_CONFIG_SETTINGS_ID NAME="SPEC_ARGS" VALUE="" />
    </configuration>
    <configuration name="gem" type="CommandRunConfigurationType" factoryName="Gem Command" />
    <recent_temporary><list><item itemvalue="RSpec.stories" /></list></recent_temporary>
  </component>
</project>"#).unwrap();
        std::fs::write(root.join(".run/broken.run.xml"), "<component name=").unwrap();
        // RubyMine's workspace holds much else and grows past a megabyte: its run configurations are still read, and
        // what else it holds (even what is not well-formed) does not matter.
        let workspace = std::fs::read_to_string(root.join(".idea/workspace.xml")).unwrap();
        let filler = format!("  <component name=\"FileEditorManager\">{}</component>\n  <component name=\"Broken\"><unclosed></component>\n", "<entry file=\"file://$PROJECT_DIR$/app/x.rb\" />".repeat(40_000));
        std::fs::write(root.join(".idea/workspace.xml"), workspace.replacen("<project version=\"4\">\n", &format!("<project version=\"4\">\n{filler}"), 1)).unwrap();
        assert!(std::fs::metadata(root.join(".idea/workspace.xml")).unwrap().len() > 1 << 20);
        let found = rubymine::find(&root);
        let c = |name: &str| found.configurations.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}: {found:?}")).clone();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let web = c("Rails Server (Development)");
        assert_eq!((web.kind, web.args.clone(), web.env.clone(), web.cwd.clone()), (&ruby::RAILS_SERVER, s(&["--pid", "tmp/pids/website.pid"]), vec![("REDIS_URL".into(), "redis://localhost:6379".into())], None));
        assert_eq!((web.text("host"), web.number("port"), web.text("environment")), (Some("0.0.0.0"), Some(3000), Some("development")));
        assert_eq!(web.detail(), "bin/rails server -b 0.0.0.0 -p 3000 -e development --pid tmp/pids/website.pid");
        let migrate = c("migrate");
        assert_eq!((migrate.kind, migrate.text("task"), migrate.args.clone(), migrate.env.clone()), (&ruby::RAKE, Some("db:migrate"), s(&["--trace"]), vec![]));
        assert_eq!(migrate.list("ruby_args"), s(&["-W0"]));
        let console = c("Rails Console");
        assert_eq!((console.kind, console.args.clone()), (&ruby::RAILS_CONSOLE, s(&["--sandbox"])));
        let decrypt = c("decrypt");
        assert_eq!((decrypt.kind, decrypt.text("script"), decrypt.args.clone(), decrypt.cwd.as_deref()), (&ruby::RUBY, Some("../bin/R3EXS"), s(&["-v", "decrypt", "./Game One.rgss3a"]), Some("lib")));
        let backend = c("backend");
        assert_eq!((backend.cwd.as_deref(), backend.text("script")), (Some("lib"), Some("script/x.rb")), "its path is read from its folder");
        let publish = c("publish");
        assert_eq!((publish.kind, publish.text("program"), publish.args.clone()), (&COMMAND, Some("/bin/zsh"), s(&["-c", "./bin/publish --dry"])));
        let specs = c("all specs");
        assert_eq!((specs.kind, specs.text("path"), specs.args.clone(), specs.env.clone()), (&ruby::RSPEC, Some("spec"), s(&["--fail-fast"]), vec![("RACK_ENV".into(), "test".into())]));
        let tests = c("tests");
        assert_eq!((tests.kind, tests.text("path"), tests.text("test"), tests.list("ruby_args")), (&ruby::MINITEST, Some("test/models/user_test.rb"), Some("test_valid"), &[][..]));
        assert_eq!(found.configurations.len(), 8, "{:?}", found.configurations);
        assert_eq!(found.temporary, 1);
        let why = |name: &str| found.skipped.iter().find(|(n, _)| n == name).map(|(_, w)| w.clone()).unwrap_or_else(|| panic!("{name}: {:?}", found.skipped));
        assert!(why("remote").contains("Attach to Debugger"));
        assert_eq!(why("outside"), "its working folder is outside the project");
        assert!(why("gem").contains("have no Lenz counterpart"), "{}", why("gem"));
        // A file is named by its whole path, so the message says which one, wherever it is.
        let broken = found.skipped.iter().find(|(n, _)| n.ends_with("/.run/broken.run.xml")).unwrap_or_else(|| panic!("{:?}", found.skipped));
        assert!(broken.1.starts_with("not readable XML") && (broken.0.starts_with('/') || broken.0.starts_with("~/")), "{broken:?}");
        assert_eq!(found.skipped.len(), 4, "templates are left out without a word: {:?}", found.skipped);
        // They plan as Lenz's own.
        for config in &found.configurations {
            assert!(config.check().is_ok(), "{config:?}");
            let text = config.entry();
            assert_eq!(parse(&text).unwrap().configurations[0], *config, "{text}");
        }
    }

    #[test]
    fn the_template_parses_says_what_the_project_can_use_and_lists_what_was_found() {
        let app = rails_app();
        put(app.path(), "backend/bin/rails", true);
        let text = template(&find(app.path(), ["backend/bin/rails"], &Settings::default()));
        let parsed = parse(&text).unwrap().configurations;
        assert_eq!(parsed.iter().map(|c| (c.kind, c.cwd.as_deref())).collect::<Vec<_>>(), [(&ruby::RAILS_SERVER, None), (&ruby::RAILS_CONSOLE, None), (&ruby::RAILS_SERVER, Some("backend")), (&ruby::RAILS_CONSOLE, Some("backend"))]);
        assert!(text.contains("rake (task, environment, ruby_args)") && text.contains("command (program)"), "{text}");
        let plain = template(&Found::default());
        assert!(parse(&plain).unwrap().configurations.is_empty() && plain.contains("command (program)"), "{plain}");
        for word in ["Ruby", "ruby", "Rails", "rails", "rake", "gem", "rdbg"] { assert!(!plain.contains(word), "{word}: {plain}") }
    }
}
