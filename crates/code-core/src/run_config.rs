//! Run Configurations: what Run and Debug start, read from the project, and the command each becomes.
//!
//! A Rails app (an executable `bin/rails`) offers **Rails server** and **Rails console** without any setup. More are
//! written by hand in the project's `.lenz/run.toml` (**Edit Run Configurations** creates it with the detected ones
//! as an example); a configuration there with a detected one's name replaces it. Run starts the command in a
//! terminal tab. Debug starts it under Ruby's `debug` gem (`rdbg --open`), which Lenz connects to as a Debug Adapter
//! Protocol client: the program runs until a breakpoint, then waits.
//!
//! The run's Ruby is the one the project's Ruby LSP selects, as for test runs ([`crate::test_run`]).

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::test_run::Plan;

pub mod rubymine;

/// The project file of hand-written configurations.
pub const FILE: &str = ".lenz/run.toml";
/// The largest configuration file read.
const MAX_FILE: u64 = 256 << 10;

/// What a configuration starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// `bin/rails server`.
    #[default]
    RailsServer,
    /// `bin/rails console`.
    RailsConsole,
    /// A Rake task (`task`).
    Rake,
    /// A Ruby script (`script`, relative to the project).
    Ruby,
    /// Any program (`program`); Debug needs it to run Ruby.
    Command,
    /// RSpec: a spec file or folder (`path`; all specs without), one example by name (`example`).
    Rspec,
    /// Minitest (Test::Unit): a test file or folder (`path`), one test by name (`example`).
    Minitest,
}

impl Kind {
    pub const ALL: [Self; 7] = [Self::RailsServer, Self::RailsConsole, Self::Rake, Self::Ruby, Self::Rspec, Self::Minitest, Self::Command];

    /// Its name in [`FILE`] (`kind = "rails-server"`).
    pub fn slug(self) -> &'static str {
        match self {
            Self::RailsServer => "rails-server",
            Self::RailsConsole => "rails-console",
            Self::Rake => "rake",
            Self::Ruby => "ruby",
            Self::Command => "command",
            Self::Rspec => "rspec",
            Self::Minitest => "minitest",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.slug() == slug)
    }

    /// The field naming what it runs (`task`, `script`, `program`, `path`), for the kinds that take one, with its
    /// label.
    pub fn target_field(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Rake => Some(("task", "Task")),
            Self::Ruby => Some(("script", "Script")),
            Self::Command => Some(("program", "Program")),
            Self::Rspec => Some(("path", "Spec file or folder")),
            Self::Minitest => Some(("path", "Test file or folder")),
            Self::RailsServer | Self::RailsConsole => None,
        }
    }

    /// Whether it cannot run without its target (a spec or test run without one runs them all).
    pub fn target_required(self) -> bool {
        matches!(self, Self::Rake | Self::Ruby | Self::Command)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RailsServer => "Rails server",
            Self::RailsConsole => "Rails console",
            Self::Rake => "Rake task",
            Self::Ruby => "Ruby script",
            Self::Command => "Command",
            Self::Rspec => "RSpec",
            Self::Minitest => "Minitest",
        }
    }
}

/// Where a configuration came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// Offered for the project as it is (a Rails app's server and console).
    Detected,
    /// Written in [`FILE`].
    #[default]
    File,
    /// The Ruby file open in the editor, run as a script.
    CurrentFile,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Configuration {
    pub name: String,
    pub kind: Kind,
    /// The task, script or program, for the kinds that take one.
    pub target: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The folder it runs in, relative to the project (the project itself when absent).
    pub cwd: Option<String>,
    /// Rails server: the address it listens on (`-b`) and its port (`-p`).
    pub host: Option<String>,
    pub port: Option<u16>,
    /// The Rails environment (`-e` for the server and console, `RAILS_ENV` for the rest).
    pub environment: Option<String>,
    /// Options for Ruby itself, through `RUBYOPT` (`-W0`, `-rprofile`).
    pub ruby_args: Vec<String>,
    /// RSpec: one example by name (`-e`); Minitest: one test by name (`-n`).
    pub example: Option<String>,
    pub origin: Origin,
}

impl Configuration {
    /// What a menu row says beside its name: the command it starts.
    pub fn detail(&self) -> String {
        let target = self.target.as_deref().map(|t| format!(" {t}")).unwrap_or_default();
        let args = self.args.iter().map(|a| format!(" {}", quote_arg(a))).collect::<String>();
        let what = match self.kind {
            Kind::RailsServer => "bin/rails server".to_owned(),
            Kind::RailsConsole => "bin/rails console".to_owned(),
            Kind::Rake => format!("rake{target}"),
            Kind::Ruby => format!("ruby{target}"),
            Kind::Command => target.trim_start().to_owned(),
            Kind::Rspec => format!("rspec{target}"),
            Kind::Minitest => format!("rails test{target}"),
        };
        let mut flags = String::new();
        if let Some(h) = &self.host { flags.push_str(&format!(" -b {h}")) }
        if let Some(p) = self.port { flags.push_str(&format!(" -p {p}")) }
        if let (Some(e), Kind::RailsServer | Kind::RailsConsole) = (&self.environment, self.kind) { flags.push_str(&format!(" -e {e}")) }
        if let Some(x) = &self.example { flags.push_str(&format!(" {} {}", if self.kind == Kind::Rspec { "-e" } else { "-n" }, quote_arg(x))) }
        format!("{what}{flags}{args}")
    }
}

/// A project's configurations: those in [`FILE`] first, then the detected ones it does not replace. `Err` holds why
/// the file could not be read, beside the detected ones.
pub fn all(root: &Path) -> (Vec<Configuration>, Option<String>) {
    let (mut list, error) = match read(root) {
        Ok(list) => (list, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    for d in detect(root) {
        if !list.iter().any(|c| c.name == d.name) { list.push(d) }
    }
    (list, error)
}

/// What the project offers without a file: a Rails app's server and console.
pub fn detect(root: &Path) -> Vec<Configuration> {
    if !crate::preferences::runnable(&root.join("bin/rails")) { return Vec::new() }
    let c = |name: &str, kind| Configuration { name: name.into(), kind, origin: Origin::Detected, ..Configuration::default() };
    vec![c("Rails server", Kind::RailsServer), c("Rails console", Kind::RailsConsole)]
}

/// The Ruby script `file` as a configuration (Run or Debug Current File).
pub fn current_file(root: &Path, file: &Path) -> Configuration {
    let rel = file.strip_prefix(root).unwrap_or(file).to_string_lossy().into_owned();
    Configuration { name: format!("Ruby: {rel}"), kind: Kind::Ruby, target: Some(rel), origin: Origin::CurrentFile, ..Configuration::default() }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FileFormat {
    #[serde(default)]
    configuration: Vec<Entry>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    kind: Kind,
    task: Option<String>,
    script: Option<String>,
    program: Option<String>,
    path: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    cwd: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    environment: Option<String>,
    #[serde(default)]
    ruby_args: Vec<String>,
    example: Option<String>,
}

/// The configurations in `root`'s [`FILE`]; none without one.
pub fn read(root: &Path) -> Result<Vec<Configuration>, String> {
    let path = root.join(FILE);
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    if meta.len() > MAX_FILE { return Err(format!("{FILE} is larger than {} KiB", MAX_FILE >> 10)) }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{FILE}: {e}"))?;
    parse(&text)
}

/// Parse the text of a [`FILE`].
pub fn parse(text: &str) -> Result<Vec<Configuration>, String> {
    let file: FileFormat = toml::from_str(text).map_err(|e| format!("{FILE}: {}", e.message()))?;
    let mut list: Vec<Configuration> = Vec::new();
    for e in file.configuration {
        let name = e.name.trim().to_owned();
        if name.is_empty() { return Err(format!("{FILE}: a configuration has no name")) }
        if list.iter().any(|c| c.name == name) { return Err(format!("{FILE}: two configurations are named “{name}”")) }
        let value = match e.kind {
            Kind::Rake => e.task,
            Kind::Ruby => e.script,
            Kind::Command => e.program,
            Kind::Rspec | Kind::Minitest => e.path,
            Kind::RailsServer | Kind::RailsConsole => None,
        };
        let target = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        if let Some((field, _)) = e.kind.target_field() && target.is_none() && e.kind.target_required() {
            return Err(format!("{FILE}: “{name}” ({}) needs `{field}`", e.kind.label()));
        }
        let text = |v: Option<String>| v.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let c = Configuration {
            name, kind: e.kind, target, args: e.args, env: e.env.into_iter().collect(), cwd: e.cwd, host: text(e.host), port: e.port,
            environment: text(e.environment), ruby_args: e.ruby_args, example: text(e.example), origin: Origin::File,
        };
        match c.check() {
            Ok(()) => list.push(c),
            Err(why) => return Err(format!("{FILE}: “{}”: {why}", c.name)),
        }
    }
    Ok(list)
}

impl Configuration {
    /// Why it cannot be written to [`FILE`] as it is, if it cannot (its name's uniqueness is the file's to check).
    pub fn check(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty() { return Err("It needs a name") }
        if self.kind.target_required() && self.target.as_deref().is_none_or(|t| t.trim().is_empty()) {
            return Err(match self.kind { Kind::Rake => "A Rake task needs its task", Kind::Ruby => "A Ruby script needs its script", _ => "A command needs its program" });
        }
        if let Some(cwd) = &self.cwd && (Path::new(cwd).is_absolute() || Path::new(cwd).components().any(|c| matches!(c, std::path::Component::ParentDir))) {
            return Err("The working folder must stay inside the project");
        }
        if self.env.iter().any(|(k, _)| !env_name(k)) { return Err("A variable's name is letters, digits and _") }
        Ok(())
    }

    /// Its `[[configuration]]` table in [`FILE`].
    pub fn entry(&self) -> String {
        let mut out = format!("[[configuration]]\nname = {}\nkind = \"{}\"\n", toml_string(&self.name), self.kind.slug());
        if let (Some((field, _)), Some(t)) = (self.kind.target_field(), &self.target) { out.push_str(&format!("{field} = {}\n", toml_string(t))) }
        if !self.args.is_empty() { out.push_str(&format!("args = [{}]\n", self.args.iter().map(|a| toml_string(a)).collect::<Vec<_>>().join(", "))) }
        if !self.env.is_empty() {
            let pairs: Vec<String> = self.env.iter().map(|(k, v)| format!("{} = {}", if env_name(k) { k.clone() } else { toml_string(k) }, toml_string(v))).collect();
            out.push_str(&format!("env = {{ {} }}\n", pairs.join(", ")));
        }
        if let Some(h) = &self.host { out.push_str(&format!("host = {}\n", toml_string(h))) }
        if let Some(p) = self.port { out.push_str(&format!("port = {p}\n")) }
        if let Some(e) = &self.environment { out.push_str(&format!("environment = {}\n", toml_string(e))) }
        if let Some(x) = &self.example { out.push_str(&format!("example = {}\n", toml_string(x))) }
        if !self.ruby_args.is_empty() { out.push_str(&format!("ruby_args = [{}]\n", self.ruby_args.iter().map(|a| toml_string(a)).collect::<Vec<_>>().join(", "))) }
        if let Some(cwd) = &self.cwd { out.push_str(&format!("cwd = {}\n", toml_string(cwd))) }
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

fn quote_arg(a: &str) -> String {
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

/// Write `c` into `root`'s [`FILE`] in place of the configuration named `replacing` (`None` deletes that one), or
/// after the others when the file has none by that name. The rest of the file (comments, other configurations) stays
/// as it was; the result is read back and compared before it replaces the file.
pub fn save(root: &Path, replacing: Option<&str>, c: Option<&Configuration>) -> Result<(), String> {
    let path = root.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => template(&[]),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    let before = parse(&text)?;
    let new = edited(&text, replacing, c)?;
    let after = parse(&new).map_err(|e| format!("Lenz could not edit {FILE} safely ({e}); edit it by hand"))?;
    let mut expected: Vec<Configuration> = before.into_iter().filter(|b| Some(b.name.as_str()) != replacing).collect();
    if let Some(c) = c {
        let at = after.iter().position(|a| a.name == c.name).unwrap_or(expected.len()).min(expected.len());
        expected.insert(at, Configuration { origin: Origin::File, ..c.clone() });
    }
    let same = |a: &[Configuration], b: &[Configuration]| a.len() == b.len() && a.iter().all(|x| b.contains(x));
    if !same(&after, &expected) { return Err(format!("Lenz could not edit {FILE} safely; edit it by hand")) }
    write_file(&path, new.as_bytes()).map_err(|e| format!("{FILE}: {e}"))
}

/// Add `list` after the configurations in `root`'s [`FILE`], creating it if needed; the rest stays as it was.
pub fn add(root: &Path, list: &[Configuration]) -> Result<(), String> {
    let path = root.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => template(&[]),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    let mut expected = parse(&text)?;
    let mut new = text;
    for c in list {
        new = edited(&new, None, Some(c))?;
        expected.push(Configuration { origin: Origin::File, ..c.clone() });
    }
    let after = parse(&new).map_err(|e| format!("Lenz could not edit {FILE} safely ({e}); edit it by hand"))?;
    if after != expected { return Err(format!("Lenz could not edit {FILE} safely; edit it by hand")) }
    write_file(&path, new.as_bytes()).map_err(|e| format!("{FILE}: {e}"))
}

/// `text` with the `[[configuration]]` table named `replacing` replaced by `c`'s (or removed), or `c`'s appended.
fn edited(text: &str, replacing: Option<&str>, c: Option<&Configuration>) -> Result<String, String> {
    // Tables start at lines opening with `[`; a configuration's ends where the next table starts.
    let mut starts: Vec<usize> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') { starts.push(at) }
        at += line.len();
    }
    let ends: Vec<usize> = starts.iter().skip(1).copied().chain([text.len()]).collect();
    let found = replacing.and_then(|name| starts.iter().zip(&ends).find(|&(&s, &e)| {
        let part = text.get(s..e).unwrap_or_default();
        part.trim_start().starts_with("[[configuration]]") && toml::from_str::<FileFormat>(part).ok()
            .is_some_and(|f| f.configuration.first().is_some_and(|x| x.name.trim() == name))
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

/// A new [`FILE`]'s text: how to write one, with `detected` as working examples.
pub fn template(detected: &[Configuration]) -> String {
    let mut out = String::from(
        "# Lenz Run Configurations: Run → Run… and Debug… list these, then the ones Lenz finds itself.\n\
         # kind: rails-server, rails-console, rake (task = \"db:seed\"), ruby (script = \"bin/x.rb\"),\n\
         #       rspec and minitest (path = \"spec/models\", example = \"is valid\"), command (program = \"bin/dev\").\n\
         # Optional: args = [...], env = { KEY = \"value\" }, cwd = \"sub/folder\", environment = \"development\",\n\
         #           ruby_args = [\"-W0\"]; a Rails server also host = \"127.0.0.1\", port = 3000.\n\
         # Debug runs the command under Ruby's debug gem (`rdbg`), which the bundle must include.\n",
    );
    for c in detected {
        let kind = c.kind.slug();
        out.push_str(&format!("\n[[configuration]]\nname = \"{}\"\nkind = \"{kind}\"\n", c.name.replace('"', "\\\"")));
        if c.kind == Kind::RailsServer { out.push_str("# args = [\"-p\", \"3000\"]\n# env = { RAILS_ENV = \"development\" }\n") }
    }
    if detected.is_empty() {
        out.push_str("\n# [[configuration]]\n# name = \"Seed the database\"\n# kind = \"rake\"\n# task = \"db:seed\"\n");
    }
    out
}

fn bundled(root: &Path) -> bool {
    crate::semantics::provider::gemfile_in(root).is_some()
}

/// The command `c` runs in `root`, in the Ruby environment `ruby` (laid under the configuration's own variables).
pub fn plan(c: &Configuration, root: &Path, ruby: &[(String, String)]) -> Result<Plan, String> {
    let cwd = match &c.cwd { Some(rel) => root.join(rel), None => root.to_path_buf() };
    if !cwd.is_dir() { return Err(format!("“{}”: its folder {} does not exist", c.name, cwd.display())) }
    let target = c.target.as_deref().unwrap_or_default();
    let rails = root.join("bin/rails");
    let has_rails = crate::preferences::runnable(&rails);
    let mut args: Vec<OsString> = Vec::new();
    let mut env: Vec<(OsString, OsString)> = ruby.iter().map(|(k, v)| (k.into(), v.into())).collect();
    let program: OsString = match c.kind {
        Kind::RailsServer | Kind::RailsConsole => {
            if !has_rails { return Err(format!("“{}” needs an executable bin/rails in {}", c.name, root.display())) }
            args.push(if c.kind == Kind::RailsServer { "server" } else { "console" }.into());
            // A field the arguments set themselves (`-b 'ssl://…'`) is not passed a second time.
            let given = |short: &str, long: &str| c.args.iter().any(|a| a == short || a == long || a.starts_with(&format!("{long}=")) || a.len() > 2 && a.starts_with(short) && !a.starts_with("--"));
            if let Some(h) = c.host.as_ref().filter(|_| !given("-b", "--binding")) { args.extend(["-b".into(), h.into()]) }
            if let Some(p) = c.port.filter(|_| !given("-p", "--port")) { args.extend(["-p".into(), p.to_string().into()]) }
            if let Some(e) = c.environment.as_ref().filter(|_| !given("-e", "--environment")) { args.extend(["-e".into(), e.into()]) }
            // Spring's preloaded server would not run under this process's environment (or debugger).
            env.push(("DISABLE_SPRING".into(), "1".into()));
            rails.into()
        }
        Kind::Rake => {
            args.push(target.into());
            if crate::preferences::runnable(&root.join("bin/rake")) { root.join("bin/rake").into() }
            else if bundled(root) { args.insert(0, "rake".into()); args.insert(0, "exec".into()); "bundle".into() }
            else { "rake".into() }
        }
        Kind::Ruby => {
            if !root.join(target).is_file() { return Err(format!("“{}”: {target} does not exist", c.name)) }
            args.push(root.join(target).into());
            if bundled(root) { args.insert(0, "ruby".into()); args.insert(0, "exec".into()); "bundle".into() } else { "ruby".into() }
        }
        Kind::Command => {
            // A path (`bin/dev`) is the project's; a bare name is looked up on the run's PATH.
            if target.contains('/') { root.join(target).into() } else { target.into() }
        }
        Kind::Rspec => {
            if !target.is_empty() { args.push(target.into()) }
            if let Some(x) = &c.example { args.extend(["-e".into(), x.into()]) }
            if crate::preferences::runnable(&root.join("bin/rspec")) { root.join("bin/rspec").into() }
            else if bundled(root) { args.splice(0..0, ["exec".into(), "rspec".into()]); "bundle".into() }
            else { "rspec".into() }
        }
        Kind::Minitest => {
            if has_rails {
                // `bin/rails test` takes files, folders and `-n`; without a path it runs them all.
                args.push("test".into());
                if !target.is_empty() { args.push(target.into()) }
                if let Some(x) = &c.example { args.extend(["-n".into(), x.into()]) }
                rails.into()
            } else {
                if target.is_empty() || !root.join(target).is_file() { return Err(format!("“{}”: outside a Rails app, a Minitest configuration runs one test file", c.name)) }
                args.extend(["-Itest".into(), target.into()]);
                if let Some(x) = &c.example { args.extend(["-n".into(), x.into()]) }
                if bundled(root) { args.splice(0..0, ["exec".into(), "ruby".into()]); "bundle".into() } else { "ruby".into() }
            }
        }
    };
    // Rake, specs and tests take the environment from RAILS_ENV; the server and console from `-e`.
    if let (Some(e), Kind::Rake | Kind::Rspec | Kind::Minitest | Kind::Ruby | Kind::Command) = (&c.environment, c.kind) {
        env.push(("RAILS_ENV".into(), e.into()));
    }
    if !c.ruby_args.is_empty() {
        let mut opt: OsString = ruby.iter().rev().find(|(k, _)| k == "RUBYOPT").map(|(_, v)| OsString::from(format!("{v} "))).unwrap_or_default();
        opt.push(c.ruby_args.join(" "));
        env.push(("RUBYOPT".into(), opt));
    }
    args.extend(c.args.iter().map(OsString::from));
    env.extend(c.env.iter().map(|(k, v)| (k.into(), v.into())));
    let ruby = env.iter().rev().find(|(k, _)| k == "PATH").and_then(|(_, path)| std::env::split_paths(path).map(|d| d.join("ruby")).find(|r| r.is_file()));
    Ok(Plan { cwd, program, args, env, label: c.name.clone(), ruby })
}

/// A Ruby program serving the debug gem on a socket (started with `rdbg --open` or `RUBY_DEBUG_OPEN=true`), for
/// Attach to Debugger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Debuggable {
    pub socket: PathBuf,
    pub pid: u32,
    /// Its command line where the system says it (Linux), else its process id.
    pub what: String,
}

/// The folders the debug gem puts its sockets in, the first that exists being the gem's own choice:
/// `RUBY_DEBUG_SOCK_DIR`, `XDG_RUNTIME_DIR`, `<tmp>/rdbg-<uid>`, `~/.rdbg-sock`.
fn socket_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["RUBY_DEBUG_SOCK_DIR", "XDG_RUNTIME_DIR"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    dirs.push(std::env::temp_dir().join(format!("rdbg-{}", rustix::process::getuid().as_raw())));
    if let Some(home) = std::env::var_os("HOME") { dirs.push(PathBuf::from(home).join(".rdbg-sock")) }
    dirs
}

/// The programs waiting for (or serving) a debugger on this machine, newest first.
pub fn debuggable() -> Vec<Debuggable> {
    debuggable_in(&socket_dirs())
}

pub(crate) fn debuggable_in(dirs: &[PathBuf]) -> Vec<Debuggable> {
    let mut found: Vec<Debuggable> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(pid) = name.strip_prefix("rdbg-").and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok()) else { continue };
            #[cfg(unix)]
            {
                use std::os::unix::fs::FileTypeExt;
                if !e.file_type().is_ok_and(|t| t.is_socket()) { continue }
            }
            let proc_dir = PathBuf::from(format!("/proc/{pid}"));
            // A socket left by a program that ended.
            if cfg!(target_os = "linux") && !proc_dir.exists() { continue }
            let what = std::fs::read(proc_dir.join("cmdline")).ok()
                .map(|b| String::from_utf8_lossy(&b).replace('\0', " ").trim().chars().take(120).collect::<String>())
                .filter(|w| !w.is_empty()).unwrap_or_else(|| format!("process {pid}"));
            let socket = e.path();
            if !found.iter().any(|f| f.socket == socket) { found.push(Debuggable { socket, pid, what }) }
        }
    }
    found.sort_by_key(|d| std::cmp::Reverse(d.pid));
    found
}

/// Whether the project's bundle can be debugged: its lockfile lists the `debug` gem. `Ok` without a bundle (the
/// `rdbg` on PATH is used).
pub fn debug_gem(root: &Path) -> Result<(), String> {
    let Some(gemfile) = crate::semantics::provider::gemfile_in(root) else { return Ok(()) };
    let lock = PathBuf::from(format!("{}.lock", gemfile.display()));
    let text = std::fs::read_to_string(&lock).map_err(|_| format!("Debugging needs the bundle installed: run `bundle install` in {}", root.display()))?;
    let listed = text.lines().any(|l| {
        let t = l.trim_start();
        l.starts_with("    debug (") || (l.starts_with("  debug") && (t == "debug" || t.starts_with("debug ") || t.starts_with("debug!")))
    });
    if listed { Ok(()) } else {
        Err("Debugging needs Ruby's debug gem in the bundle: add `gem \"debug\"` to the Gemfile's development group, then run `bundle install`".into())
    }
}

/// `plan` under the debug gem, listening on `socket`: the program waits for Lenz to connect, then runs until a
/// breakpoint. In a bundle `rdbg` is the bundle's (`bundle exec rdbg`), else the one on the run's PATH.
pub fn debug(plan: Plan, root: &Path, socket: &Path) -> Result<Plan, String> {
    debug_gem(root)?;
    let mut args: Vec<OsString> = Vec::new();
    let program: OsString = if bundled(root) { args.extend(["exec".into(), "rdbg".into()]); "bundle".into() } else { "rdbg".into() };
    let mut sock = OsString::from("--sock-path=");
    sock.push(socket);
    args.extend(["--open".into(), sock, "-c".into(), "--".into(), plan.program]);
    args.extend(plan.args);
    let mut env = plan.env;
    // The program's own output stays in the terminal tab; the debugger's goes over the socket without colours.
    env.push(("RUBY_DEBUG_NO_COLOR".into(), "1".into()));
    Ok(Plan { program, args, env, label: format!("Debug {}", plan.label), ..plan })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn strings(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_rails_app_offers_its_server_and_console() {
        let app = rails_app();
        let names: Vec<String> = all(app.path()).0.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Rails server", "Rails console"]);
        assert!(detect(tempfile::tempdir().unwrap().path()).is_empty());
    }

    #[test]
    fn the_project_file_comes_first_and_replaces_a_detected_name() {
        let app = rails_app();
        std::fs::create_dir_all(app.path().join(".lenz")).unwrap();
        std::fs::write(app.path().join(FILE), "[[configuration]]\nname = \"Rails server\"\nkind = \"rails-server\"\nargs = [\"-p\", \"4000\"]\n\n\
            [[configuration]]\nname = \"Seed\"\nkind = \"rake\"\ntask = \"db:seed\"\nenv = { VERBOSE = \"1\" }\n").unwrap();
        let (list, error) = all(app.path());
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
            ("[[configuration]]\nname = \"x\"\nkind = \"rake\"\n", "needs `task`"),
            ("[[configuration]]\nname = \"x\"\nkind = \"jump\"\n", "jump"),
            ("[[configuration]]\nname = \"x\"\nkind = \"rails-server\"\ncolour = 1\n", "colour"),
            ("[[configuration]]\nname = \"a\"\nkind = \"rails-server\"\n[[configuration]]\nname = \"a\"\nkind = \"rails-console\"\n", "two configurations"),
            ("[[configuration]]\nname = \"x\"\nkind = \"command\"\nprogram = \"y\"\ncwd = \"../out\"\n", "inside the project"),
        ] {
            std::fs::write(app.path().join(FILE), text).unwrap();
            let (list, error) = all(app.path());
            assert!(error.as_deref().is_some_and(|e| e.contains(says)), "{text}: {error:?}");
            assert_eq!(list.len(), 2);
        }
    }

    #[test]
    fn plans_use_the_projects_executables_and_the_ruby_environment() {
        let app = rails_app();
        let root = app.path();
        let ruby = [("PATH".to_owned(), "/rubies/3.3/bin".to_owned())];
        let server = plan(&detect(root)[0], root, &ruby).unwrap();
        assert_eq!((PathBuf::from(&server.program), strings(&server.args)), (root.join("bin/rails"), vec!["server".to_owned()]));
        assert!(server.env.contains(&("DISABLE_SPRING".into(), "1".into())));
        assert_eq!(server.env[0], ("PATH".into(), "/rubies/3.3/bin".into()));
        let rake = Configuration { name: "Seed".into(), kind: Kind::Rake, target: Some("db:seed".into()), args: vec!["X=1".into()], env: vec![("A".into(), "b".into())], cwd: None, origin: Origin::File, ..Configuration::default() };
        let p = plan(&rake, root, &[]).unwrap();
        assert_eq!((p.program.to_string_lossy().into_owned(), strings(&p.args)), ("bundle".into(), vec!["exec".into(), "rake".into(), "db:seed".into(), "X=1".into()]));
        assert_eq!(p.env.last().unwrap(), &("A".into(), "b".into()));
        std::fs::write(root.join("script.rb"), "puts 1\n").unwrap();
        let script = plan(&current_file(root, &root.join("script.rb")), root, &[]).unwrap();
        assert_eq!(strings(&script.args), ["exec", "ruby", &root.join("script.rb").to_string_lossy()]);
        assert!(plan(&current_file(root, &root.join("gone.rb")), root, &[]).unwrap_err().contains("does not exist"));
        let mut elsewhere = detect(root)[0].clone();
        elsewhere.cwd = Some("missing".into());
        assert!(plan(&elsewhere, root, &[]).is_err());
        let not_rails = tempfile::tempdir().unwrap();
        assert!(plan(&detect(root)[1], not_rails.path(), &[]).unwrap_err().contains("bin/rails"));
    }

    #[test]
    fn structured_fields_become_flags_and_variables() {
        let app = rails_app();
        let root = app.path();
        let ruby = [("RUBYOPT".to_owned(), "-W0".to_owned())];
        let server = Configuration { name: "Web".into(), host: Some("127.0.0.1".into()), port: Some(3443), environment: Some("staging".into()), args: vec!["--pid".into(), "x.pid".into()], ruby_args: vec!["-rprofile".into()], ..Configuration::default() };
        let p = plan(&server, root, &ruby).unwrap();
        assert_eq!(strings(&p.args), ["server", "-b", "127.0.0.1", "-p", "3443", "-e", "staging", "--pid", "x.pid"]);
        assert_eq!(p.env.iter().rev().find(|(k, _)| k == "RUBYOPT").unwrap().1, "-W0 -rprofile");
        assert!(!p.env.iter().any(|(k, _)| k == "RAILS_ENV"), "the server takes -e");
        // What the arguments give themselves is not given twice (RubyMine's SSL binding: `-b 'ssl://…'`).
        let ssl = Configuration { args: vec!["-b".into(), "ssl://app.dev:3443?key=k".into(), "--port=4000".into()], ..server.clone() };
        let p = plan(&ssl, root, &[]).unwrap();
        assert_eq!(strings(&p.args), ["server", "-e", "staging", "-b", "ssl://app.dev:3443?key=k", "--port=4000"]);
        let specs = Configuration { name: "Specs".into(), kind: Kind::Rspec, target: Some("spec/models".into()), example: Some("is valid".into()), environment: Some("test".into()), ..Configuration::default() };
        let p = plan(&specs, root, &[]).unwrap();
        assert_eq!((p.program.to_string_lossy().into_owned(), strings(&p.args)), ("bundle".into(), vec!["exec".into(), "rspec".into(), "spec/models".into(), "-e".into(), "is valid".into()]));
        assert!(p.env.contains(&("RAILS_ENV".into(), "test".into())));
        let all = Configuration { name: "All".into(), kind: Kind::Minitest, ..Configuration::default() };
        assert!(all.check().is_ok(), "a test run without a path runs them all");
        let p = plan(&Configuration { target: Some("test/models/user_test.rb".into()), example: Some("test_valid".into()), ..all }, root, &[]).unwrap();
        assert_eq!((PathBuf::from(&p.program), strings(&p.args)), (root.join("bin/rails"), vec!["test".into(), "test/models/user_test.rb".into(), "-n".into(), "test_valid".into()]));
        let written = Configuration { name: "Web".into(), origin: Origin::File, ..server };
        assert_eq!(parse(&written.entry()).unwrap(), [written]);
    }

    #[test]
    fn debug_wraps_the_command_in_the_bundles_rdbg_and_needs_the_gem() {
        let app = rails_app();
        let root = app.path();
        let server = plan(&detect(root)[0], root, &[]).unwrap();
        let d = debug(server, root, Path::new("/run/lenz/dap.sock")).unwrap();
        assert_eq!(d.program, OsString::from("bundle"));
        assert_eq!(strings(&d.args), ["exec", "rdbg", "--open", "--sock-path=/run/lenz/dap.sock", "-c", "--", &root.join("bin/rails").to_string_lossy(), "server"]);
        assert_eq!(d.label, "Debug Rails server");
        assert_eq!(d.cwd, root);
        std::fs::write(root.join("Gemfile.lock"), "GEM\n  specs:\n    rails (8.1.0)\n\nDEPENDENCIES\n  rails\n").unwrap();
        assert!(debug_gem(root).unwrap_err().contains("gem \"debug\""));
        std::fs::remove_file(root.join("Gemfile.lock")).unwrap();
        assert!(debug_gem(root).unwrap_err().contains("bundle install"));
        // Outside a bundle, the rdbg on PATH.
        let plain = tempfile::tempdir().unwrap();
        std::fs::write(plain.path().join("a.rb"), "").unwrap();
        let p = plan(&current_file(plain.path(), &plain.path().join("a.rb")), plain.path(), &[]).unwrap();
        assert_eq!(debug(p, plain.path(), Path::new("/s")).unwrap().program, OsString::from("rdbg"));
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
        let found = debuggable_in(&[dir.path().to_path_buf(), dir.path().join("missing")]);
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
        let mut web = read(root).unwrap().remove(1);
        web.name = "Web \"main\"".into();
        web.args = vec!["-p".into(), "4000".into()];
        web.env = vec![("RAILS_ENV".into(), "development".into())];
        web.cwd = Some("app dir".into());
        save(root, Some("Web"), Some(&web)).unwrap();
        let after = std::fs::read_to_string(root.join(FILE)).unwrap();
        assert!(after.starts_with("# my notes\n\n[[configuration]]\nname = \"Seed\" # inline\nkind = \"rake\"\ntask = \"db:seed\"\n\n# about the server\n"), "{after}");
        assert_eq!(read(root).unwrap()[1], web);
        // Seed changed: its trailing comment stays for Web.
        let mut seed = read(root).unwrap().remove(0);
        seed.target = Some("db:reset".into());
        save(root, Some("Seed"), Some(&seed)).unwrap();
        let after = std::fs::read_to_string(root.join(FILE)).unwrap();
        assert!(after.contains("task = \"db:reset\"\n\n# about the server\n[[configuration]]\nname = \"Web \\\"main\\\"\""), "{after}");
        // A detected one saved is added; deleting removes only that table.
        let console = Configuration { name: "Rails console".into(), kind: Kind::RailsConsole, target: None, args: vec![], env: vec![], cwd: None, origin: Origin::Detected, ..Configuration::default() };
        save(root, Some("Rails console"), Some(&console)).unwrap();
        assert_eq!(read(root).unwrap().len(), 3);
        save(root, Some("Seed"), None).unwrap();
        let names: Vec<String> = read(root).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Web \"main\"", "Rails console"]);
        assert!(std::fs::read_to_string(root.join(FILE)).unwrap().starts_with("# my notes\n\n# about the server\n"));
        // A name another one has is refused, and so is an incomplete one; the file stays.
        let before = std::fs::read_to_string(root.join(FILE)).unwrap();
        let dup = Configuration { name: "Rails console".into(), ..console.clone() };
        assert!(save(root, Some("Web \"main\""), Some(&dup)).unwrap_err().contains("two configurations are named"));
        assert_eq!(Configuration { kind: Kind::Rake, ..console.clone() }.check(), Err("A Rake task needs its task"));
        assert_eq!(Configuration { cwd: Some("../x".into()), ..console.clone() }.check(), Err("The working folder must stay inside the project"));
        assert_eq!(std::fs::read_to_string(root.join(FILE)).unwrap(), before);
        // Adding to a project without the file creates it, with its instructions.
        let fresh = tempfile::tempdir().unwrap();
        add(fresh.path(), &[console.clone(), Configuration { name: "Seed".into(), kind: Kind::Rake, target: Some("db:seed".into()), ..console }]).unwrap();
        assert_eq!(read(fresh.path()).unwrap().len(), 2);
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
        assert_eq!((web.kind, web.args.clone(), web.env.clone(), web.cwd.clone()), (Kind::RailsServer, s(&["--pid", "tmp/pids/website.pid"]), vec![("REDIS_URL".into(), "redis://localhost:6379".into())], None));
        assert_eq!((web.host.as_deref(), web.port, web.environment.as_deref()), (Some("0.0.0.0"), Some(3000), Some("development")));
        assert_eq!(web.detail(), "bin/rails server -b 0.0.0.0 -p 3000 -e development --pid tmp/pids/website.pid");
        let migrate = c("migrate");
        assert_eq!((migrate.kind, migrate.target.as_deref(), migrate.args.clone(), migrate.env.clone()), (Kind::Rake, Some("db:migrate"), s(&["--trace"]), vec![]));
        assert_eq!(migrate.ruby_args, s(&["-W0"]));
        let console = c("Rails Console");
        assert_eq!((console.kind, console.args.clone()), (Kind::RailsConsole, s(&["--sandbox"])));
        let decrypt = c("decrypt");
        assert_eq!((decrypt.kind, decrypt.target.as_deref(), decrypt.args.clone(), decrypt.cwd.as_deref()), (Kind::Ruby, Some("bin/R3EXS"), s(&["-v", "decrypt", "./Game One.rgss3a"]), Some("lib")));
        let publish = c("publish");
        assert_eq!((publish.kind, publish.target.as_deref(), publish.args.clone()), (Kind::Command, Some("/bin/zsh"), s(&["-c", "./bin/publish --dry"])));
        let specs = c("all specs");
        assert_eq!((specs.kind, specs.target.as_deref(), specs.args.clone(), specs.env.clone()), (Kind::Rspec, Some("spec"), s(&["--fail-fast"]), vec![("RACK_ENV".into(), "test".into())]));
        let tests = c("tests");
        assert_eq!((tests.kind, tests.target.as_deref(), tests.example.as_deref(), tests.ruby_args.clone()), (Kind::Minitest, Some("test/models/user_test.rb"), Some("test_valid"), vec![]));
        assert_eq!(found.configurations.len(), 7, "{:?}", found.configurations);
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
            assert_eq!(parse(&text).unwrap()[0], *config, "{text}");
        }
    }

    #[test]
    fn the_template_parses_and_lists_the_detected_configurations() {
        let app = rails_app();
        let text = template(&detect(app.path()));
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed.iter().map(|c| c.kind).collect::<Vec<_>>(), [Kind::RailsServer, Kind::RailsConsole]);
        assert!(parse(&template(&[])).unwrap().is_empty());
    }
}
