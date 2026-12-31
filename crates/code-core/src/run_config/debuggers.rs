//! The debuggers Lenz knows, by language: what each stops in, how it is started and what it is told.

use std::{ffi::OsString, ops::Range, path::{Path, PathBuf}, time::Duration};

use lenz_content::highlight::{self, Language};

use super::{COMPOUND, Configuration, Contents, Found, GROUPS, Group, Kind, Origin, frameworks::group_of};
use crate::{semantics::provider::Settings, session::PaneRow, test_run::Plan};

/// The names a line of a language reads, in order, with their byte ranges.
pub type Names = fn(&str) -> Vec<(Range<usize>, &str)>;

/// One debugger, which speaks the Debug Adapter Protocol and which Lenz starts with the program.
pub struct Debugger {
    pub adapter: debug_core::Adapter,
    /// The languages whose files take breakpoints; a click on a line number there sets one.
    pub languages: &'static [Language],
    /// Extensions of templates that hold code: they take breakpoints with Toggle Breakpoint.
    pub templates: &'static [&'static str],
    /// The exception filters Stop on Exceptions turns on, or why it has no say.
    pub exceptions: Result<&'static [&'static str], &'static str>,
    /// Those it always has.
    pub always: &'static [&'static str],
    /// Runs scripts: a Command's program, and files whose name says no language (`bin/worker`).
    pub scripts: bool,
    /// Runs a command as it is, whatever it begins with: tests too that another beginning starts.
    pub any_command: bool,
    pub names: Names,
    /// Of those, the ones no scope lists: they are asked for one by one.
    pub asked: fn(&str) -> bool,
    /// Its language in Markdown.
    pub fence: &'static str,
    /// What reads the variable of a row, where the debugger does not say it.
    pub expression: fn(&[PaneRow], usize) -> Option<String>,
    /// Its values are shown without object addresses and runs of blanks.
    pub tidy: bool,
    /// What a file outside the project belongs to.
    pub library: fn(&str) -> Option<String>,
    /// What Evaluate says after its own hint.
    pub hint: &'static str,
    pub way: Way,
}

/// How a program comes under its debugger.
pub enum Way {
    /// The debugger runs in the program's tab, starts the program there and serves on a socket of Lenz's.
    Server {
        /// How long the socket may take to appear, while its program runs.
        wait: Duration,
        /// A plan under it, waiting for Lenz on the socket, in the opened folder.
        start: fn(Plan, &Path, &Path, &Settings) -> Result<Plan, String>,
    },
    /// Lenz starts the debugger's adapter, which asks for the program's tab.
    Adapter {
        begin: fn(&Plan, &Aid) -> Result<Begin, String>,
        /// What helps against what it said (last) before it went without asking for a tab, when Lenz knows.
        missing: fn(&Plan, &str) -> Option<String>,
        /// Told to end the program, it does. Else Lenz ends what runs in the tab.
        ends: bool,
    },
    /// The program's own tool builds and starts it in its tab. A script of Lenz's holds it there until the adapter, which
    /// Lenz starts then, asks for it.
    Held {
        /// Puts this script before the program that the plan builds.
        hold: fn(&mut Plan, &Path) -> Result<(), String>,
        /// As above; what it is told has no `program` yet.
        begin: fn(&Plan, &Aid) -> Result<Begin, String>,
        /// Why the script never had a program, though the plan ended well.
        none: &'static str,
    },
    /// The language's server holds the debugger. Once that is ready, the program starts and connects to it by itself.
    LanguageServer {
        /// Makes the plan's program connect to this port of the computer.
        under: fn(&mut Plan, u16),
    },
}

/// What an adapter's start can use of Lenz's.
pub struct Aid<'a> {
    /// This session's own folder, which only the user can open: for sockets and pipes. It goes with the session.
    pub folder: &'a Path,
    /// Where Lenz keeps the scripts it ships.
    pub cache: &'a Path,
    pub settings: &'a Settings,
}

/// An adapter's start for a plan, in the plan's folder.
pub struct Begin {
    /// `None`: the plan's own.
    pub program: Option<OsString>,
    pub args: Vec<OsString>,
    /// The variables it starts without: they are for the program.
    pub without: &'static [&'static str],
    /// What it is told of the program.
    pub launch: serde_json::Value,
}

impl PartialEq for Debugger {
    fn eq(&self, other: &Self) -> bool { self.adapter.id == other.adapter.id }
}

impl Eq for Debugger {}

impl std::fmt::Debug for Debugger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.adapter.id) }
}

impl Debugger {
    /// Whether it ends its program when it is told to.
    pub fn ends(&self) -> bool { matches!(self.way, Way::Server { .. } | Way::Adapter { ends: true, .. } | Way::Held { .. }) }

    /// Whether it reads files of `language`.
    fn speaks(&self, language: Option<Language>) -> bool {
        language.is_some_and(|l| self.languages.contains(&l))
    }

    fn template(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| self.templates.iter().any(|t| e == *t))
    }

    /// Whether it is sent the breakpoints of `path`, by its name.
    pub fn takes(&self, path: &Path) -> bool {
        let language = highlight::detect(path, "");
        self.scripts && language.is_none() || self.speaks(language) || self.template(path)
    }
}

fn all() -> impl Iterator<Item = &'static Debugger> {
    GROUPS.iter().filter_map(|g| g.debugger)
}

/// Whether a debugger reads `language`, so that its files show the breakpoints' column.
pub fn debugged(language: Option<Language>) -> bool {
    all().any(|d| d.speaks(language))
}

/// The debugger that stops in `path`, a file of `language` (its name's when `None`), or why none does.
pub fn for_file(path: &Path, language: Option<Language>) -> Result<&'static Debugger, &'static str> {
    let language = language.or_else(|| highlight::detect(path, ""));
    all().find(|d| d.speaks(language) || d.template(path)).ok_or("Lenz has no debugger for this kind of file")
}

/// Why no debugger is sent the breakpoints of `path`, if none is.
pub fn unused(path: &Path) -> Option<&'static str> {
    if all().any(|d| d.takes(path)) { None } else { for_file(path, None).err() }
}

/// The debugger of configurations of `kind`, or why there is none: a command is debugged as the project's language.
pub fn for_kind(kind: Kind, found: &Found) -> Result<&'static Debugger, &'static str> {
    if super::shell::is(kind) { return Err(super::shell::NO_DEBUGGER) }
    if super::dbt::is(kind) { return Err(super::dbt::NO_DEBUGGER) }
    match group_of(kind).filter(|g| !g.manifests.is_empty()) {
        Some(g) => g.debugger.ok_or(if g.name == super::rattle::GROUP.name { super::rattle::UNDEBUGGED } else { "Lenz has no debugger for this yet" }),
        None => GROUPS.iter().filter(|g| found.has(g)).find_map(|g| g.debugger.filter(|d| d.scripts)).ok_or("Lenz cannot tell what language a command runs, so it cannot debug it here"),
    }
}

/// What the settings call GDB and LLDB.
pub const GDB: &str = "gdb";
pub const LLDB: &str = "lldb";

/// Those with a second one that the user may choose, and the entry of the settings that says so.
static TWO: &[(&Debugger, &str, &Debugger)] = &[(&super::rust::debug::LLDB, "rust-analyzer", &super::gdb::RUST), (&super::cpp::debug::LLDB, "cpp", &super::gdb::C)];

/// For a language with two debuggers on this computer: the entry of the settings that says which, and both, the one that
/// Automatic takes first. macOS lets no GDB debug.
pub fn both(group: &Group) -> Option<(&'static str, [&'static Debugger; 2])> {
    let first = group.debugger.filter(|_| cfg!(target_os = "linux"))?;
    TWO.iter().find(|(d, ..)| *d == first).map(|&(d, entry, second)| (entry, [d, second]))
}

/// The debugger that the user has in place of `with`, on this computer and for all projects.
pub fn chosen(with: &'static Debugger, settings: &Settings) -> &'static Debugger {
    let gdb = |entry: &str| settings.providers.get(entry).is_some_and(|p| p.debugger_name.as_deref() == Some(GDB));
    TWO.iter().find(|(first, entry, _)| *first == with && cfg!(target_os = "linux") && gdb(entry)).map_or(with, |(_, _, second)| second)
}

/// The program of `with` that a session with this environment starts, or why there is none. `None`: it is the project's own
/// (debugpy, Ruby's debug gem, Bun).
pub fn program_of(with: &'static Debugger, env: &[(OsString, OsString)], settings: &Settings) -> Option<Result<PathBuf, String>> {
    use super::{gdb, go, rust::debug::lldb};
    Some(match with.adapter.id {
        "go" => go::delve(env, settings),
        "lldb-dap" => lldb(env, settings, ["rust-analyzer", "Rust"]),
        "lldb-c" => lldb(env, settings, ["cpp", "C and C++"]),
        "lldb-dap-blood" => lldb(env, settings, ["blood", "Blood"]),
        "gdb-c" => gdb::gdb(env, settings, "cpp"),
        "gdb-rust" => gdb::gdb(env, settings, "rust-analyzer"),
        "js-debug" => super::javascript::debug::server(settings),
        "java" => crate::semantics::java_debug::jar(settings),
        _ => return None,
    })
}

/// The names `text` reads: not a field or a call on something (`.count`), nor words in strings, which open and close with
/// one of `quotes`, or after `comment`. Whether each is a variable, the stopped frame says.
pub(crate) fn plain_names<'a>(text: &'a str, comment: &str, quotes: &str) -> Vec<(Range<usize>, &'a str)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut names = Vec::new();
    // A line inside a comment of several lines (` * the total`) cannot be told from code but by its star and space.
    let blocks = comment == "//";
    if blocks && text.trim_start().starts_with("* ") { return names }
    let (mut quote, mut before) = (None, ' ');
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if let Some(q) = quote {
            if c == '\\' && q != '`' { chars.next(); } else if c == q { quote = None }
        } else if quotes.contains(c) {
            quote = Some(c);
        } else if text.get(at..).is_some_and(|rest| rest.starts_with(comment)) {
            break;
        } else if blocks && text.get(at..).is_some_and(|rest| rest.starts_with("/*")) {
            // On to its end, if it has one on this line.
            let Some(end) = text.get(at..).and_then(|rest| rest.find("*/")) else { break };
            while chars.next_if(|(i, _)| *i < at + end + 2).is_some() {}
        } else if word(c) {
            let mut end = at + c.len_utf8();
            while let Some((i, w)) = chars.next_if(|(_, w)| word(*w)) { end = i + w.len_utf8() }
            // `...items` reads `items`.
            let field = before == '.' && !text.get(..at).is_some_and(|t| t.ends_with("..."));
            if !field && !c.is_numeric() && let Some(name) = text.get(at..end) { names.push((at..end, name)) }
        }
        before = c;
    }
    names
}

/// Why Stop on Exceptions changes nothing in this project: none of its debuggers leaves it the choice.
pub fn always_stops(found: &Found) -> Option<&'static str> {
    let mut all = GROUPS.iter().filter(|g| found.has(g)).filter_map(|g| g.debugger).peekable();
    let first = all.peek()?.exceptions.err()?;
    all.all(|d| d.exceptions.is_err()).then_some(first)
}

/// Where a debugger that builds the program itself puts it, beside its socket: Lenz deletes both.
pub fn built(socket: &Path) -> PathBuf {
    let mut path = socket.as_os_str().to_owned();
    path.push(".bin");
    path.into()
}

/// Why the tests that `kind` runs cannot be debugged, whatever is installed.
pub fn undebugged_tests(kind: Kind, found: &Found) -> Option<&'static str> {
    if kind == &super::blood::BLOOD_TEST { return Some(super::blood::UNDEBUGGED_TESTS) }
    for_kind(kind, found).err()
}

/// Why `c` cannot be debugged; `all` holds the configurations a compound lists.
pub fn undebuggable(c: &Configuration, all: &Contents, found: &Found) -> Option<&'static str> {
    if c.kind != &COMPOUND { return undebugged_tests(c.kind, found) }
    let one = |m: &Configuration| m.origin == Origin::File && m.starts_alone() && for_kind(m.kind, found).is_ok() && c.members().contains(&m.name);
    if all.configurations.iter().any(one) { None } else { Some("None of its configurations has a debugger") }
}

/// `plan` under `d`, which serves on `socket`.
#[cfg(test)]
pub(super) fn under_server(d: &Debugger, plan: Plan, root: &Path, socket: &Path) -> Result<Plan, String> {
    let Way::Server { start, .. } = d.way else { panic!("{} serves on no socket", d.adapter.name) };
    start(plan, root, socket, &Settings::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Found, go, java, python, ruby, COMMAND, find};

    #[test]
    fn a_file_belongs_to_the_debugger_of_its_language_or_says_why_to_none() {
        let named = |p: &str| for_file(Path::new(p), None).map(|d| d.adapter.id);
        for p in ["a.rb", "Rakefile", "Gemfile", "config.ru", "lib/tasks/x.rake", "app/views/show.html.erb", "app/views/show.html.haml", "show.json.jbuilder", "feed.xml.builder", "show.html.slim", "show.html.arb", "show.json.rabl"] { assert_eq!(named(p), Ok("rdbg"), "{p}") }
        assert_eq!(for_file(Path::new("bin/worker"), Some(Language::Ruby)).map(|d| d.adapter.id), Ok("rdbg"), "read as Ruby by its first line");
        for p in ["main.go", "store/cart_test.go"] { assert_eq!(named(p), Ok("go"), "{p}") }
        assert_eq!(named("a.py"), Ok("debugpy"));
        assert_eq!(named("A.java"), Ok("java"));
        for p in ["a.js", "a.ts", "a.tsx"] { assert_eq!(named(p), Ok("js-debug"), "{p}") }
        assert_eq!(named("a.rs"), Ok("lldb-dap"));
        for p in ["README.md", "notes.txt", "bin/worker"] { assert_eq!(named(p), Err("Lenz has no debugger for this kind of file"), "{p}") }
    }

    #[test]
    fn a_debuggers_program_is_lenz_s_to_find_or_the_projects() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("gdb"), "").unwrap();
        let env = [("PATH".into(), d.path().into()), ("HOME".into(), d.path().into()), ("GOBIN".into(), d.path().into()), ("GOPATH".into(), d.path().into())];
        let of = |with| program_of(with, &env, &Settings::default());
        for own in all().filter(|d| ["debugpy", "rdbg", "bun"].contains(&d.adapter.id)) { assert_eq!(of(own), None) }
        for with in all().chain([&super::super::gdb::RUST]).filter(|d| !["debugpy", "rdbg", "bun"].contains(&d.adapter.id)) { assert!(of(with).is_some(), "{with:?}") }
        assert_eq!(of(&go::DLV).unwrap(), Err("Debugging Go needs Delve".into()));
        assert_eq!(of(&super::super::gdb::RUST).unwrap(), Ok(d.path().join("gdb")));
    }

    #[test]
    fn a_debugger_takes_the_breakpoints_of_its_files_and_of_those_whose_name_says_nothing() {
        for p in ["app/x.rb", "bin/worker", "show.html.erb"] { assert!(ruby::RDBG.takes(Path::new(p)), "{p}"); assert_eq!(unused(Path::new(p)), None) }
        for p in ["main.go", "README.md"] { assert!(!ruby::RDBG.takes(Path::new(p)), "{p}") }
        assert!(go::DLV.takes(Path::new("main.go")));
        for p in ["app/x.rb", "bin/worker", "show.html.erb", "go.mod"] { assert!(!go::DLV.takes(Path::new(p)), "{p}") }
        assert!(python::DEBUGPY.takes(Path::new("main.py")) && !python::DEBUGPY.takes(Path::new("bin/worker")));
        assert!(java::JAVA_DEBUG.takes(Path::new("Main.java")) && !java::JAVA_DEBUG.takes(Path::new("pom.xml")));
        assert_eq!(unused(Path::new("main.lua")), Some("Lenz has no debugger for this kind of file"));
    }

    #[test]
    fn a_command_is_debugged_as_the_projects_language() {
        let d = tempfile::tempdir().unwrap();
        let why = "Lenz cannot tell what language a command runs, so it cannot debug it here";
        assert_eq!(for_kind(&COMMAND, &Found::default()).map(|d| d.adapter.id), Err(why));
        assert_eq!(for_kind(&COMMAND, &find(d.path(), ["lib/a.rb"], &Settings::default())).map(|d| d.adapter.id), Ok("rdbg"));
        std::fs::write(d.path().join("go.mod"), "module x\n").unwrap();
        assert_eq!(for_kind(&COMMAND, &find(d.path(), ["go.mod", "main.go"], &Settings::default())).map(|d| d.adapter.id), Err(why), "Go runs none");
        assert_eq!(for_kind(&COMMAND, &find(d.path(), ["go.mod", "main.go", "lib/a.rb"], &Settings::default())).map(|d| d.adapter.id), Ok("rdbg"));
        assert_eq!(for_kind(&go::GO, &Found::default()).map(|d| d.adapter.id), Ok("go"));
        assert_eq!(for_kind(&ruby::RSPEC, &Found::default()).map(|d| d.adapter.id), Ok("rdbg"));
        assert_eq!(for_kind(&python::PYTEST, &Found::default()).map(|d| d.adapter.id), Ok("debugpy"));
    }
}
