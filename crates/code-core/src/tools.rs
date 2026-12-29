//! What each language needs of tools that are not Lenz's: its language server and its debugger, whether they are there, and
//! how they get there. The rows are what Lenz would start, found by the same lookups; no program is started to fill them.
//! Reads files: call off the UI thread.

use std::{ffi::OsString, path::{Path, PathBuf}};

use lenz_content::highlight::{self, Language};

use crate::{
    run_config::{self, environment::{Takes, of_server, title}},
    semantics::{installer::{self, recipes::{Form, Recipe, recipe}}, provider::{self, Chosen, PROVIDERS, Program, Settings, find_executable}, runtime::shown_path},
};

/// A language server's id, or a debugger's name.
pub type ToolId = &'static str;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role { Server, Debugger }

impl Role {
    pub fn label(self) -> &'static str { match self { Self::Server => "Server", Self::Debugger => "Debugger" } }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    pub id: ToolId,
    pub name: &'static str,
    pub role: Role,
    pub about: &'static str,
    /// How the user installs it where Lenz cannot, when nothing else says it: a server's [`provider::Provider::setup`], or
    /// what a session without the debugger says.
    pub how: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Group {
    pub name: &'static str,
    pub languages: &'static [Language],
    /// The entry of the settings that its debugger is in, and its programs' environment.
    pub provider: &'static str,
    pub tools: &'static [ToolId],
}

/// In the order of the README's table.
pub static GROUPS: &[Group] = &[
    Group { name: "Python", languages: &[Language::Python], provider: "pyright", tools: &["pyright"] },
    Group { name: "JavaScript, TypeScript", languages: &[Language::JavaScript, Language::TypeScript, Language::Tsx], provider: "typescript-language-server", tools: &["typescript-language-server", "js-debug"] },
    Group { name: "Java", languages: &[Language::Java], provider: "jdtls", tools: &["jdtls", "java-debug"] },
    Group { name: "Kotlin", languages: &[Language::Kotlin], provider: "jdtls", tools: &["kotlin-lsp", "java-debug"] },
    Group { name: "Go", languages: &[Language::Go], provider: "gopls", tools: &["gopls", "delve"] },
    Group { name: "Ruby", languages: &[Language::Ruby], provider: "ruby-lsp", tools: &["ruby-lsp"] },
    Group { name: "C, C++", languages: &[Language::C, Language::Cpp], provider: "cpp", tools: &["lldb"] },
    Group { name: "Rust", languages: &[Language::Rust], provider: "rust-analyzer", tools: &["rust-analyzer", "lldb"] },
    Group { name: "Blood", languages: &[Language::Blood], provider: "blood", tools: &["blood", "lldb"] },
    Group { name: "Shell scripts", languages: &[Language::Bash], provider: "bash-language-server", tools: &["bash-language-server"] },
    Group { name: "HTML", languages: &[Language::Html], provider: "vscode-html", tools: &["vscode-html"] },
    Group { name: "CSS", languages: &[Language::Css], provider: "vscode-css", tools: &["vscode-css"] },
    Group { name: "YAML", languages: &[Language::Yaml], provider: "yaml-language-server", tools: &["yaml-language-server"] },
];

const fn server_tool(id: ToolId, name: &'static str, about: &'static str) -> Tool { Tool { id, name, role: Role::Server, about, how: "" } }

static TOOLS: &[Tool] = &[
    server_tool("pyright", "Pyright", "suggestions, navigation and problems in Python"),
    server_tool("typescript-language-server", "typescript-language-server", "suggestions, navigation and problems in JavaScript and TypeScript"),
    server_tool("typescript-go", "TypeScript 7", "suggestions, navigation and problems in JavaScript and TypeScript, by TypeScript's own server"),
    server_tool("jdtls", "Eclipse JDT LS", "suggestions, navigation and problems in Java, and what debugs Java and Kotlin runs in it"),
    server_tool("kotlin-lsp", "Kotlin LSP", "suggestions, navigation and problems in Kotlin"),
    server_tool("gopls", "gopls", "suggestions, navigation and problems in Go"),
    server_tool("ruby-lsp", "Ruby LSP", "suggestions, navigation and problems in Ruby"),
    server_tool("rust-analyzer", "rust-analyzer", "suggestions, navigation and problems in Rust"),
    server_tool("blood", "Blood", "the language itself, whose own server gives navigation and problems"),
    server_tool("bash-language-server", "bash-language-server", "suggestions and navigation in shell scripts"),
    server_tool("vscode-html", "VS Code HTML", "suggestions and navigation in HTML"),
    server_tool("vscode-css", "VS Code CSS", "suggestions, navigation and problems in CSS"),
    server_tool("yaml-language-server", "yaml-language-server", "suggestions and problems in YAML"),
    Tool {
        id: "js-debug", name: "js-debug", role: Role::Debugger, about: "debugs JavaScript and TypeScript in Node.js",
        how: "Download js-debug-dap from https://github.com/microsoft/vscode-js-debug/releases, unpack it, and name its src/dapDebugServer.js as `debugger` for typescript-language-server in providers.json",
    },
    Tool {
        id: "java-debug", name: "java-debug", role: Role::Debugger, about: "debugs Java and Kotlin, in Eclipse JDT LS",
        how: "Download com.microsoft.java.debug.plugin from https://repo1.maven.org/maven2/com/microsoft/java/com.microsoft.java.debug.plugin/ and name the jar as `debugger` for jdtls in providers.json",
    },
    Tool { id: "delve", name: "Delve", role: Role::Debugger, about: "debugs Go programs and tests", how: "Run go install github.com/go-delve/delve/cmd/dlv@latest" },
    Tool { id: "lldb", name: "LLDB", role: Role::Debugger, about: "debugs programs that a compiler built", how: "" },
    Tool { id: "gdb", name: "GDB", role: Role::Debugger, about: "debugs programs that a compiler built", how: "" },
];

pub fn tool(id: &str) -> Option<&'static Tool> { TOOLS.iter().find(|tool| tool.id == id) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolState {
    /// In line, and running with this much of the download here: only a session knows of these two.
    Waiting,
    Installing(u64),
    /// The program that the user set by hand.
    Own(PathBuf),
    /// The folder of the version that the project chose, which brings it.
    Chosen(PathBuf),
    /// Lenz installed an older one than it knows.
    Update,
    Installed,
    /// The program, where Lenz looks for it.
    Found(PathBuf),
    /// It cannot be installed without this.
    Needs(String),
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolButton { Install, Update, Cancel, Retry, HowTo, Runtime }

impl ToolButton {
    pub fn label(self) -> &'static str {
        match self { Self::Install => "Install", Self::Update => "Update", Self::Cancel => "Cancel", Self::Retry => "Retry", Self::HowTo => "How to install", Self::Runtime => "Choose Runtime" }
    }
}

/// One tool of a language, or of a folder that has chosen its own version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub group: &'static Group,
    pub folder: Option<String>,
    pub tool: &'static Tool,
    pub state: ToolState,
    /// The one that is there, else the one that Lenz would install.
    pub version: Option<String>,
    /// What it still lacks to run.
    pub note: Option<String>,
    /// Why its last install in this session failed, or why it does not run.
    pub failed: Option<String>,
    /// What the user does where Lenz cannot install it.
    pub how: Option<String>,
    /// Where it is, or where an install takes it from and puts it.
    pub source: String,
}

impl Row {
    pub fn heading(&self) -> String {
        self.folder.as_ref().map_or_else(|| self.group.name.to_owned(), |folder| format!("{folder} · {}", self.group.name))
    }

    pub fn button(&self) -> Option<ToolButton> {
        match self.state {
            ToolState::Waiting | ToolState::Installing(_) => Some(ToolButton::Cancel),
            ToolState::Missing if self.how.is_some() => Some(ToolButton::HowTo),
            ToolState::Missing | ToolState::Update if self.failed.is_some() => Some(ToolButton::Retry),
            ToolState::Missing => Some(ToolButton::Install),
            ToolState::Update => Some(ToolButton::Update),
            ToolState::Needs(_) => installer::node_package(self.tool.id).map(|_| ToolButton::Runtime),
            // It is there, and the Java it runs on is not, or is too old.
            ToolState::Installed | ToolState::Found(_) if self.tool.id == "jdtls" && self.note.as_ref().is_some_and(|note| note.contains("Java")) => Some(ToolButton::Runtime),
            // It is there and does not run: Lenz's own copy may.
            ToolState::Found(_) if self.failed.is_some() && installable(self.tool.id) => Some(ToolButton::Install),
            ToolState::Own(_) | ToolState::Chosen(_) | ToolState::Installed | ToolState::Found(_) => None,
        }
    }

    pub fn says(&self) -> String {
        let state = match &self.state {
            ToolState::Waiting => "Waiting".into(),
            ToolState::Installing(bytes) if bytes >> 20 == 0 => "Installing…".into(),
            ToolState::Installing(bytes) => format!("Installing… {} MiB", bytes >> 20),
            ToolState::Own(path) => format!("Your own: {}", shown_path(path)),
            ToolState::Chosen(folder) => format!("From the chosen {} {}", self.group.name, title(folder).0),
            ToolState::Update => format!("Update to {}", recipe(self.tool.id).map_or("", Recipe::version)),
            ToolState::Installed => "Installed by Lenz".into(),
            ToolState::Found(path) => format!("Found: {}", shown_path(path.parent().unwrap_or(path))),
            ToolState::Needs(what) => what.clone(),
            ToolState::Missing => "Missing".into(),
        };
        match &self.note { Some(note) => format!("{state}. {note}"), None => state }
    }

    /// All there is to say about it; `output` is that of its last install in this session.
    pub fn detail(&self, output: &str) -> String {
        // What an install brings, of whatever version is there.
        let comes = self.how.is_none() && matches!(self.state, ToolState::Waiting | ToolState::Installing(_) | ToolState::Update | ToolState::Missing);
        let new = recipe(self.tool.id).filter(|_| comes);
        let version = new.map(Recipe::version).or(self.version.as_deref()).map(|v| format!(" {v}")).unwrap_or_default();
        let mut text = format!("{}{version}: {}.", self.tool.name, self.tool.about);
        if let Some(release) = new.and_then(Recipe::release) { text.push_str(&format!(" {} MiB.", (release.bytes + (1 << 19)) >> 20)) }
        for more in [self.note.as_ref(), Some(&self.source), self.how.as_ref()].into_iter().flatten().filter(|more| !more.is_empty()) { text.push('\n'); text.push_str(more) }
        for more in [self.failed.as_deref().unwrap_or_default(), output.trim_end()].into_iter().filter(|more| !more.is_empty()) { text.push_str("\n\n"); text.push_str(more) }
        text
    }
}

/// What rows are asked for.
#[derive(Clone, Debug)]
pub struct Ask {
    pub settings: Settings,
    /// The folder of Lenz's installs.
    pub home: PathBuf,
    /// The opened folder.
    pub root: Option<PathBuf>,
    /// `None`: all of them.
    pub languages: Option<Vec<Language>>,
    /// Folders in the opened one that have chosen a version of their own.
    pub folders: Vec<(Language, String)>,
}

/// The languages of `files`, by their names, that have a tool, in the order of [`GROUPS`].
pub fn languages<'a>(files: impl IntoIterator<Item = &'a str>) -> Vec<Language> {
    let mut left: Vec<Language> = GROUPS.iter().flat_map(|group| group.languages).copied().collect();
    let mut seen = left.clone();
    for file in files {
        if left.is_empty() { break }
        if let Some(language) = highlight::detect(Path::new(file), "") { left.retain(|l| *l != language) }
    }
    seen.retain(|language| !left.contains(language));
    seen
}

/// The folders in `root` that have chosen a version of their own which brings a server (Ruby, Rust), by their paths in it.
pub fn folders(settings: &Settings, root: &Path) -> Vec<(Language, String)> {
    // The settings name folders without links on the way.
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let brings: Vec<_> = GROUPS.iter().filter_map(|group| match of_server(group.provider)? {
        (environment, Takes::Program(_)) => Some((group.languages.first()?, environment)),
        _ => None,
    }).collect();
    let inside = settings.tools.as_object().into_iter().flatten().filter_map(|(folder, _)| Some(Path::new(folder)).filter(|f| f.starts_with(&real) && **f != real));
    let mut all: Vec<_> = inside.flat_map(|folder| {
        let chosen = brings.iter().filter(move |(_, environment)| matches!(settings.own_tools(environment.key, folder).environment, Some(Chosen::At(_))));
        chosen.filter_map(|(language, _)| Some((**language, folder.strip_prefix(&real).ok()?.display().to_string())))
    }).collect();
    all.sort_by(|(_, a), (_, b)| a.cmp(b));
    all
}

pub fn rows(ask: &Ask) -> Vec<Row> {
    // Kotlin is debugged through Java's server.
    let has = |language: &Language| ask.languages.as_ref().is_none_or(|all| all.contains(language) || *language == Language::Java && all.contains(&Language::Kotlin));
    let mut all = Vec::new();
    for group in GROUPS.iter().filter(|group| group.languages.iter().any(has)) {
        let tools = || group.tools.iter().filter_map(|id| tool(id));
        all.extend(tools().filter_map(|tool| match tool.role { Role::Server => server(ask, group, tool, None), Role::Debugger => debugger(ask, group) }));
        let folders = ask.folders.iter().filter(|(language, _)| group.languages.contains(language));
        all.extend(folders.flat_map(|(_, folder)| tools().filter(|tool| tool.role == Role::Server).filter_map(move |tool| server(ask, group, tool, Some(folder)))));
    }
    all
}

/// The row of the tool without which `with` did not start, as `why` says: its own, or the server's that loads it.
pub fn lacking(with: &'static run_config::Debugger, why: &str, ask: Ask) -> Option<Row> {
    let loaded = matches!(with.way, run_config::Way::LanguageServer { .. });
    if loaded && !crate::semantics::java_debug::lacks_tool(why) { return None }
    let of = |language: &Language| run_config::for_file(Path::new(""), Some(*language)).is_ok_and(|its| std::ptr::eq(run_config::chosen(its, &ask.settings), with));
    let language = GROUPS.iter().filter_map(|group| group.languages.first()).copied().find(of)?;
    rows(&Ask { languages: Some(vec![language]), ..ask }).into_iter()
        .find(|row| (loaded || row.tool.role == Role::Debugger) && matches!(row.state, ToolState::Missing | ToolState::Needs(_)))
}

/// What the lookup of a tool said, and what else its row is made from.
struct Looked<'a> {
    /// The program that Lenz would start, or why there is none.
    found: Result<PathBuf, String>,
    /// What the settings name.
    set: Option<&'a PathBuf>,
    /// The folder of the chosen version, when the program is that version's.
    chosen: Option<PathBuf>,
    /// Why an install would not help.
    blocked: Option<String>,
    note: Option<String>,
    how: &'a str,
}

fn server(ask: &Ask, group: &'static Group, tool: &'static Tool, folder: Option<&str>) -> Option<Row> {
    let settings = &ask.settings;
    let root = ask.root.as_ref().map(|root| folder.map_or_else(|| root.clone(), |folder| root.join(folder)));
    let trusted = root.as_deref().zip(ask.root.as_deref()).and_then(|(root, bound)| provider::trusted_bound(root, bound, settings));
    let usual = PROVIDERS.iter().position(|p| p.id == tool.id)?;
    let provider = PROVIDERS.get(root.as_deref().map_or(usual, |root| provider::serving(usual, root, settings, ask.root.as_deref(), trusted.as_deref())))?;
    let root = root.unwrap_or_default();
    let launch = settings.launch_in(provider, &root, trusted.as_deref());
    let mut version = None;
    let found = provider::program(provider, &root, &launch).map(|program| match program {
        Program::At(path) => path,
        Program::Bundled { script, version: its, .. } => { version = Some(its); script }
    });
    let brings = match of_server(provider.id) { Some((environment, Takes::Program(_))) => settings.chosen(environment, &root), _ => Ok(None) };
    let recipe = recipe(provider.id);
    // Of a toolchain without one, Lenz's copy will do; the gem of another Ruby will not.
    let blocked = brings.as_ref().err().or(launch.lacks.as_ref().filter(|_| !matches!(recipe, Some(Recipe::Download(_))))).cloned();
    let own = |path: &PathBuf| found.as_ref().is_ok_and(|p| p.starts_with(path) || matches!(recipe, Some(Recipe::Gem { .. })));
    let chosen = brings.ok().flatten().map(|home| home.folder).filter(own);
    let on_path = |name: &str| find_executable(Path::new(name), launch.path()).is_some();
    let note = if provider.id == "jdtls" {
        let lacks: Vec<_> = [(installer::java(&launch).is_some(), "Java 21 or newer"), (on_path("python3"), "Python 3")].into_iter().filter(|(there, _)| !there).map(|(_, what)| what).collect();
        (!lacks.is_empty()).then(|| format!("Needs {}", lacks.join(" and ")))
    } else {
        version.as_ref().map(|_| "Part of VS Code".to_owned())
    };
    let set = settings.providers.get(provider.id).and_then(|p| p.executable.as_ref()).filter(|p| *p != Path::new(provider.executable));
    let mut row = row(ask, &root, group, self::tool(provider.id)?, Looked { found, set, chosen, blocked, note, how: provider.setup });
    row.folder = folder.map(str::to_owned);
    row.version = row.version.or(version);
    Some(row)
}

fn debugger(ask: &Ask, group: &'static Group) -> Option<Row> {
    let settings = &ask.settings;
    let with = run_config::chosen(run_config::for_file(Path::new(""), group.languages.first().copied()).ok()?, settings);
    // LLDB and GDB are each one program, for whatever language.
    let tool = tool(match with.adapter.id { "go" => "delve", "java" => "java-debug", "js-debug" => "js-debug", "gdb-c" | "gdb-rust" => "gdb", _ => "lldb" })?;
    let root = ask.root.clone().unwrap_or_default();
    let provider = PROVIDERS.iter().find(|p| p.id == group.provider);
    let env = provider.map_or_else(|| provider::provider_env(settings, group.provider), |p| settings.launch_in(p, &root, None).env);
    let env: Vec<(OsString, OsString)> = env.into_iter().map(|(name, value)| (name.into(), value.into())).collect();
    let found = run_config::program_of(with, &env, settings)?;
    let path = env.iter().rev().find(|(name, _)| name == "PATH").map(|(_, path)| path.as_os_str());
    let no_server = tool.id == "java-debug" && provider.is_some_and(|p| provider::program(p, &root, &settings.launch_in(p, &root, None)).is_err());
    let needs = if no_server { Some("Needs Eclipse JDT LS") } else if tool.id == "delve" && find_executable(Path::new("go"), path).is_none() { Some("Needs Go") } else { None };
    let why = found.as_ref().err().cloned().unwrap_or_default();
    let how = if tool.how.is_empty() { why.as_str() } else { tool.how };
    let set = settings.providers.get(group.provider).and_then(|p| p.debugger.as_ref());
    let mut row = row(ask, &root, group, tool, Looked { found, set, chosen: None, blocked: None, note: needs.map(str::to_owned), how });
    // It is loaded by the server, so that comes first.
    if no_server && row.state == ToolState::Missing {
        row = Row { state: ToolState::Needs("Needs Eclipse JDT LS".into()), note: None, how: Some("Install Eclipse JDT LS first: java-debug runs in it".into()), source: String::new(), ..row };
    }
    Some(row)
}

fn row(ask: &Ask, root: &Path, group: &'static Group, tool: &'static Tool, looked: Looked) -> Row {
    let recipe = recipe(tool.id);
    let newest = recipe.map(|recipe| recipe.version().to_owned());
    let set = looked.set.filter(|path| !installer::kept(tool.id, path));
    let blank = Row { group, folder: None, tool, state: ToolState::Missing, version: None, note: looked.note, failed: None, how: None, source: String::new() };
    let offer = || installer::offer(tool.id, &ask.settings, &ask.home, Some(root));
    let there = match looked.found {
        Ok(path) => path,
        Err(_) => {
            if let Some(own) = set {
                let (key, provider) = if tool.role == Role::Debugger { ("debugger", group.provider) } else { ("executable", tool.id) };
                let how = format!("providers.json names {} as `{key}` for {provider}: correct the path, or remove it for what Lenz finds or installs", shown_path(own));
                return Row { state: ToolState::Own(own.clone()), note: Some("There is no such file".into()), how: Some(how), ..blank }
            }
            if let Some(why) = looked.blocked { return Row { how: Some(why), ..blank } }
            let how = Some(looked.how.to_owned());
            if !installable(tool.id) { return Row { how, ..blank } }
            let offer = offer();
            return match (offer.needs, offer.disabled) {
                (Some(needs), why) => Row { state: ToolState::Needs(format!("Needs {needs}")), version: newest, note: None, how: why, ..blank },
                (None, Some(why)) => Row { how: Some(why), ..blank },
                (None, None) => Row { version: newest, source: source(ask, tool, offer.command), ..blank },
            };
        }
    };
    let source_of = |path: &Path| format!("At      {}", shown_path(path));
    let blank = Row { source: source_of(&there), ..blank };
    if set.is_some_and(|own| *own == there || own.components().count() == 1) { return Row { state: ToolState::Own(there), ..blank } }
    if installer::kept(tool.id, &there) {
        let version = installer::installed_version(tool.id, &there);
        let offer = (numbers(version.as_deref()) < numbers(newest.as_deref())).then(offer).filter(|offer| offer.disabled.is_none());
        return match offer {
            Some(offer) => Row { state: ToolState::Update, version, source: source(ask, tool, offer.command), ..blank },
            None => Row { state: ToolState::Installed, version, ..blank },
        };
    }
    Row { state: looked.chosen.map_or(ToolState::Found(there), ToolState::Chosen), ..blank }
}

/// Whether Lenz has something to install for `tool` on this system.
fn installable(tool: ToolId) -> bool { cfg!(unix) && recipe(tool).is_some_and(|recipe| !matches!(recipe, Recipe::Download(_)) || recipe.release().is_some()) }

/// A version to compare: `1.128.0` is after `1.28.0`. One that is no version is before all.
fn numbers(version: Option<&str>) -> Option<Vec<u32>> { version?.split(['.', '-']).map(|part| part.parse().ok()).collect() }

/// Where an install takes `tool` from and puts it, or the `command` that does so.
fn source(ask: &Ask, tool: &Tool, command: String) -> String {
    let Some((Recipe::Download(download), release)) = recipe(tool.id).and_then(|recipe| Some((recipe, recipe.release()?))) else {
        // Without the manual instructions under it.
        return command.split("\n\n").next().unwrap_or_default().to_owned();
    };
    let folder = ask.home.join(tool.id);
    let to = if download.form == Form::File { folder } else { folder.join(download.version) };
    format!("From    {}\nTo      {}\nSHA-256 {}", release.url, shown_path(&to), release.sha256)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_config::environment::tests::Scratch, semantics::{installer, provider::{self, PROVIDERS, Program}}};
    use serde_json::json;

    const OF: [&str; 14] = ["pyright", "typescript-language-server", "typescript-go", "jdtls", "kotlin-lsp", "gopls", "ruby-lsp", "cpp", "rust-analyzer", "blood", "bash-language-server", "vscode-html", "vscode-css", "yaml-language-server"];

    /// A home of its own, where only the programs in `bin` are found.
    fn ask(s: &Scratch, languages: Option<&[Language]>) -> Ask {
        s.programs(&["config/providers.json"]);
        std::fs::create_dir_all(s.path("bin")).unwrap();
        let env = json!({ "PATH": s.path("bin"), "HOME": s.path("home"), "GOPATH": s.path("go"), "GOBIN": s.path("go/bin"), "RUSTUP_HOME": s.path("home/.rustup"), "JAVA_HOME": "" });
        let mut settings = Settings::default();
        for id in OF { settings.providers.insert(id.into(), serde_json::from_value(json!({ "env": env })).unwrap()); }
        Ask { settings, home: s.path("config/servers"), root: Some(s.path("shop")), languages: languages.map(<[_]>::to_vec), folders: Vec::new() }
    }
    fn set(ask: &mut Ask, provider: &str, debugger: bool, path: PathBuf) {
        let own = ask.settings.providers.get_mut(provider).unwrap();
        if debugger { own.debugger = Some(path) } else { own.executable = Some(path) }
    }
    fn row(ask: &Ask, id: &str) -> Row { rows(ask).into_iter().find(|r| r.tool.id == id).unwrap() }
    /// What `curl` is needed for is installable.
    fn curl(s: &Scratch) { s.programs(&["bin/curl"]) }

    #[test]
    fn each_state_has_its_words_and_button() {
        let row = |tool: &str, state, how: Option<&str>| Row { group: &GROUPS[4], folder: None, tool: super::tool(tool).unwrap(), state, version: None, note: None, failed: None, how: how.map(str::to_owned), source: String::new() };
        use ToolButton as B;
        for (row, says, button) in [
            (row("delve", ToolState::Waiting, None), "Waiting", Some(B::Cancel)),
            (row("delve", ToolState::Installing(0), None), "Installing…", Some(B::Cancel)),
            (row("delve", ToolState::Installing(31 << 20 | 5), None), "Installing… 31 MiB", Some(B::Cancel)),
            (row("delve", ToolState::Own("/opt/x".into()), None), "Your own: /opt/x", None),
            (Row { group: &GROUPS[5], ..row("ruby-lsp", ToolState::Chosen("/home/me/.rbenv/versions/3.4.1".into()), None) }, "From the chosen Ruby 3.4.1", None),
            (row("delve", ToolState::Update, None), "Update to 1.28.0", Some(B::Update)),
            (row("delve", ToolState::Installed, None), "Installed by Lenz", None),
            (row("delve", ToolState::Found("/usr/bin/dlv".into()), None), "Found: /usr/bin", None),
            (row("pyright", ToolState::Needs("Needs Node.js and npm".into()), None), "Needs Node.js and npm", Some(B::Runtime)),
            (row("gopls", ToolState::Needs("Needs Go".into()), None), "Needs Go", None),
            (row("delve", ToolState::Missing, None), "Missing", Some(B::Install)),
            (row("lldb", ToolState::Missing, Some("Install it")), "Missing", Some(B::HowTo)),
            (Row { note: Some("Needs Go".into()), ..row("delve", ToolState::Installed, None) }, "Installed by Lenz. Needs Go", None),
            (Row { note: Some("Needs Java 21 or newer".into()), ..row("jdtls", ToolState::Installed, None) }, "Installed by Lenz. Needs Java 21 or newer", Some(B::Runtime)),
            (Row { failed: Some("No network".into()), ..row("delve", ToolState::Missing, None) }, "Missing", Some(B::Retry)),
            (Row { failed: Some("No network".into()), ..row("delve", ToolState::Update, None) }, "Update to 1.28.0", Some(B::Retry)),
        ] {
            assert_eq!((row.says().as_str(), row.button()), (says, button));
        }
        assert_eq!([B::Install, B::Update, B::Cancel, B::Retry, B::HowTo, B::Runtime].map(ToolButton::label), ["Install", "Update", "Cancel", "Retry", "How to install", "Choose Runtime"]);
        assert_eq!([Role::Server, Role::Debugger].map(Role::label), ["Server", "Debugger"]);
    }

    #[test]
    fn the_languages_of_a_project_come_in_the_order_of_the_groups() {
        assert_eq!(languages(["main.go", "go.mod"]), [Language::Go]);
        assert_eq!(languages(["a/b.css", "web/app.tsx", "x.rs", "tool.py", "README.md", "y.rs", "c.h"]), [Language::Python, Language::Tsx, Language::Cpp, Language::Rust, Language::Css]);
        for group in GROUPS { for id in group.tools { assert!(tool(id).is_some(), "{id}") } }
    }

    #[cfg(unix)]
    #[test]
    fn a_go_project_without_tools() {
        let s = Scratch::new();
        curl(&s);
        let ask = ask(&s, Some(&languages(["main.go", "go.mod"])));
        let shown = || rows(&ask).iter().map(|r| (r.heading(), r.tool.name, r.version.clone(), r.says(), r.button())).collect::<Vec<_>>();
        let version = |v: &str| Some(v.to_owned());
        assert_eq!(shown(), [
            ("Go".into(), "gopls", version("0.24.0"), "Needs Go".into(), None),
            ("Go".into(), "Delve", version("1.28.0"), "Missing. Needs Go".into(), Some(ToolButton::Install))]);
        s.programs(&["bin/go"]);
        assert_eq!(shown(), [
            ("Go".into(), "gopls", version("0.24.0"), "Missing".into(), Some(ToolButton::Install)),
            ("Go".into(), "Delve", version("1.28.0"), "Missing".into(), Some(ToolButton::Install))]);

        let release = installer::recipes::recipe("delve").unwrap().release().unwrap();
        let text = row(&ask, "delve").detail("");
        assert_eq!(text, format!("Delve 1.28.0: debugs Go programs and tests. {} MiB.\nFrom    {}\nTo      {}/config/servers/delve/1.28.0\nSHA-256 {}", (release.bytes + (1 << 19)) >> 20, release.url, s.path("").display().to_string().trim_end_matches('/'), release.sha256));
        let text = row(&ask, "gopls").detail("");
        assert!(text.contains("'golang.org/x/tools/gopls@v0.24.0'") && text.contains("Destination: "), "{text}");
        let failed = Row { failed: Some("No network".into()), ..row(&ask, "gopls") }.detail("dial tcp: no route\n");
        assert!(failed.starts_with("gopls 0.24.0: ") && failed.ends_with("\n\nNo network\n\ndial tcp: no route"), "{failed}");
    }

    #[cfg(unix)]
    #[test]
    fn what_a_row_finds_is_what_starts() {
        let s = Scratch::new();
        s.programs(&["bin/pyright-langserver", "bin/typescript-language-server", "bin/jdtls", "bin/kotlin-lsp", "bin/gopls", "bin/dlv", "bin/ruby-lsp", "bin/lldb-dap", "bin/rust-analyzer", "bin/blood", "bin/bash-language-server",
            "bin/vscode-html-language-server", "bin/vscode-css-language-server", "bin/yaml-language-server", "config/servers/java-debug/com.microsoft.java.debug.plugin-0.53.1.jar", "config/servers/js-debug/1.151.0/js-debug/src/dapDebugServer.js"]);
        let mut ask = ask(&s, None);
        set(&mut ask, "jdtls", true, s.path("config/servers/java-debug/com.microsoft.java.debug.plugin-0.53.1.jar"));
        set(&mut ask, "typescript-language-server", true, s.path("config/servers/js-debug/1.151.0/js-debug/src/dapDebugServer.js"));
        let (root, all) = (s.path("shop"), rows(&ask));
        assert_eq!(all.len(), GROUPS.iter().map(|g| g.tools.len()).sum::<usize>());
        for row in all {
            let (language, settings) = (row.group.languages.first().copied(), &ask.settings);
            let starts = if row.tool.role == Role::Server {
                let provider = PROVIDERS.iter().find(|p| p.id == row.tool.id).unwrap();
                match provider::program(provider, &root, &settings.launch_in(provider, &root, None)).unwrap() { Program::At(p) => p, Program::Bundled { script, .. } => script }
            } else {
                let env: Vec<_> = provider::provider_env(settings, row.group.provider).into_iter().map(|(k, v)| (k.into(), v.into())).collect();
                run_config::program_of(run_config::for_file(Path::new(""), language).unwrap(), &env, settings).unwrap().unwrap()
            };
            match &row.state {
                ToolState::Found(found) => assert_eq!(*found, starts, "{}", row.tool.id),
                ToolState::Installed => assert!(starts.starts_with(&ask.home), "{}", row.tool.id),
                other => panic!("{} of {}: {other:?}", row.tool.id, row.group.name),
            }
            assert!(row.detail("").contains(&crate::semantics::runtime::shown_path(&starts)), "{}", row.detail(""));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_deleted_install_is_missing() {
        let s = Scratch::new();
        curl(&s);
        s.programs(&["bin/go", "bin/ruby", "bin/gem"]);
        let mut ask = ask(&s, None);
        set(&mut ask, "gopls", true, s.path("config/servers/delve/1.28.0/dlv"));
        set(&mut ask, "gopls", false, s.path("config/servers/gopls/bin/gopls"));
        set(&mut ask, "rust-analyzer", false, s.path("config/servers/rust-analyzer/2026-12-28/rust-analyzer"));
        set(&mut ask, "ruby-lsp", false, s.path("config/servers/ruby-lsp/bin/ruby-lsp"));
        for id in ["delve", "gopls", "rust-analyzer", "ruby-lsp"] {
            let row = row(&ask, id);
            assert_eq!((&row.state, row.button(), &row.how), (&ToolState::Missing, Some(ToolButton::Install), &None), "{id}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_older_install_offers_its_update() {
        let s = Scratch::new();
        curl(&s);
        s.programs(&["bin/go", "config/servers/delve/1.27.0/dlv", "config/servers/delve/1.28.0/dlv", "config/servers/delve/1.128.0/dlv"]);
        let mut ask = ask(&s, Some(&[Language::Go]));
        let mut of = |version: &str| {
            set(&mut ask, "gopls", true, s.path("config/servers/delve").join(version).join("dlv"));
            let row = row(&ask, "delve");
            (row.version.clone().unwrap(), row.says(), row.button())
        };
        assert_eq!(of("1.27.0"), ("1.27.0".into(), "Update to 1.28.0".into(), Some(ToolButton::Update)));
        assert_eq!(of("1.28.0"), ("1.28.0".into(), "Installed by Lenz".into(), None));
        assert_eq!(of("1.128.0"), ("1.128.0".into(), "Installed by Lenz".into(), None), "a newer Lenz installed it");
        // What it is installed with is gone: it still works as it is.
        std::fs::remove_file(s.path("bin/curl")).unwrap();
        assert_eq!(of("1.27.0"), ("1.27.0".into(), "Installed by Lenz".into(), None));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_set_by_hand_is_the_users_own() {
        let s = Scratch::new();
        curl(&s);
        s.programs(&["bin/go", "own/dlv", "own/lldb-dap"]);
        let mut ask = ask(&s, None);
        set(&mut ask, "gopls", false, "/own/gopls".into());
        set(&mut ask, "gopls", true, s.path("own/dlv"));
        set(&mut ask, "cpp", true, s.path("own/lldb-dap"));
        let (server, debugger, lldb) = (row(&ask, "gopls"), row(&ask, "delve"), row(&ask, "lldb"));
        assert_eq!((&server.state, server.says().as_str(), server.button()), (&ToolState::Own("/own/gopls".into()), "Your own: /own/gopls. There is no such file", None));
        assert_eq!((&debugger.state, &debugger.note, debugger.button()), (&ToolState::Own(s.path("own/dlv")), &None, None));
        assert!(server.detail("").contains("\nproviders.json names /own/gopls as `executable` for gopls: correct the path"), "{}", server.detail(""));
        set(&mut ask, "gopls", true, "/own/dlv".into());
        let gone = row(&ask, "delve").detail("");
        assert!(gone.contains("\nproviders.json names /own/dlv as `debugger` for gopls: correct the path"), "{gone}");
        assert_eq!((&lldb.state, lldb.button()), (&ToolState::Own(s.path("own/lldb-dap")), None));
    }

    #[cfg(unix)]
    #[test]
    fn rustups_stand_in_is_not_found() {
        let s = Scratch::new();
        curl(&s);
        s.programs(&["bin/rustup", "home/.rustup/toolchains/stable/bin/cargo"]);
        s.link("bin/rust-analyzer", "rustup");
        let row = row(&ask(&s, Some(&[Language::Rust])), "rust-analyzer");
        assert_eq!((&row.state, row.version.as_deref(), row.button()), (&ToolState::Missing, Some("2026-12-28"), Some(ToolButton::Install)));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_with_its_own_ruby_has_its_own_row() {
        let s = Scratch::new();
        s.programs(&["bin/ruby-lsp", "home/.rbenv/versions/3.4.1/bin/ruby", "home/.rbenv/versions/3.4.1/bin/ruby-lsp", "shop/api/Gemfile"]);
        let mut ask = ask(&s, Some(&[Language::Ruby]));
        ask.folders = vec![(Language::Ruby, "api".into())];
        ask.settings.tools[s.path("shop/api").to_str().unwrap()]["ruby"]["environment"] = json!(s.path("home/.rbenv/versions/3.4.1"));
        let shown: Vec<_> = rows(&ask).iter().map(|r| (r.heading(), r.says())).collect();
        assert_eq!(shown, [("Ruby".into(), format!("Found: {}", s.path("bin").display())), ("api · Ruby".into(), "From the chosen Ruby 3.4.1".into())]);
        assert_eq!(folders(&ask.settings, &s.path("shop")), ask.folders);
        assert_eq!(folders(&ask.settings, &s.path("shop/api")), [], "its own row is the language's");
        // Rust's row for a folder comes after the debugger, and another language's folder has none.
        ask.languages = Some(vec![Language::Rust]);
        ask.folders.push((Language::Rust, "core".into()));
        assert_eq!(rows(&ask).iter().map(|r| (r.heading(), r.tool.id)).collect::<Vec<_>>(), [("Rust".to_owned(), "rust-analyzer"), ("Rust".into(), "lldb"), ("core · Rust".into(), "rust-analyzer")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_chosen_ruby_without_ruby_lsp_says_the_command() {
        let s = Scratch::new();
        s.programs(&["bin/ruby", "bin/gem", "home/.rbenv/versions/3.4.1/bin/ruby", "shop/api/Gemfile"]);
        let mut ask = ask(&s, Some(&[Language::Ruby]));
        ask.folders = vec![(Language::Ruby, "api".into())];
        ask.settings.tools[s.path("shop/api").to_str().unwrap()]["ruby"]["environment"] = json!(s.path("home/.rbenv/versions/3.4.1"));
        let all = rows(&ask);
        assert_eq!((&all[0].state, all[0].button()), (&ToolState::Missing, Some(ToolButton::Install)));
        assert_eq!((all[1].heading().as_str(), &all[1].state, all[1].button()), ("api · Ruby", &ToolState::Missing, Some(ToolButton::HowTo)));
        assert!(all[1].detail("").contains("bin/gem install ruby-lsp"), "{}", all[1].detail(""));
        // A chosen toolchain without rust-analyzer takes the copy that Lenz installs; one that is gone takes nothing.
        s.programs(&["bin/curl", "home/.rustup/toolchains/1.90.0/bin/cargo"]);
        ask.languages = Some(vec![Language::Rust]);
        let mut of = |path: &str| {
            ask.settings.tools[s.path("shop").to_str().unwrap()]["rust"]["environment"] = json!(s.path(path));
            row(&ask, "rust-analyzer")
        };
        assert_eq!(of("home/.rustup/toolchains/1.90.0").button(), Some(ToolButton::Install));
        let gone = of("home/.rustup/toolchains/1.70.0");
        assert_eq!(gone.button(), Some(ToolButton::HowTo));
        assert!(gone.detail("").contains("is gone. Choose another"), "{}", gone.detail(""));
    }

    #[cfg(unix)]
    #[test]
    fn java_missing_does_not_block_its_server() {
        let s = Scratch::new();
        curl(&s);
        let ask = ask(&s, Some(&[Language::Kotlin]));
        // Kotlin is debugged through Java's server.
        let shown: Vec<_> = rows(&ask).iter().map(|r| (r.heading(), r.tool.name, r.says(), r.button())).collect();
        assert_eq!(shown[..2], [
            ("Java".into(), "Eclipse JDT LS", "Missing. Needs Java 21 or newer and Python 3".to_owned(), Some(ToolButton::Install)),
            ("Java".into(), "java-debug", "Needs Eclipse JDT LS".into(), None)]);
        assert!(rows(&ask)[0].detail("").contains("Needs Java 21 or newer and Python 3"), "what the row may cut is in the text under it");
        assert_eq!((shown[3].0.as_str(), shown[3].2.as_str()), ("Kotlin", "Needs Eclipse JDT LS"));
        s.programs(&["bin/java", "bin/python3", "bin/jdtls"]);
        assert_eq!(rows(&ask)[..2].iter().map(Row::says).collect::<Vec<_>>(), [format!("Found: {}", s.path("bin").display()), "Missing".into()]);
    }

    #[test]
    fn kotlin_and_lldb_say_how() {
        let s = Scratch::new();
        let mut ask = ask(&s, None);
        for (id, says) in [("kotlin-lsp", "https://github.com/Kotlin/kotlin-lsp/releases"), ("lldb", "install the package lldb")] {
            let row = row(&ask, id);
            assert_eq!((&row.state, &row.version, row.button()), (&ToolState::Missing, &None, Some(ToolButton::HowTo)), "{id}");
            assert!(row.detail("").contains(says), "{}", row.detail(""));
        }
        ask.settings.providers.get_mut("rust-analyzer").unwrap().debugger_name = Some("gdb".into());
        ask.languages = Some(vec![Language::Rust]);
        let debugger = rows(&ask).remove(1);
        if cfg!(target_os = "linux") { assert_eq!((debugger.tool.name, debugger.button()), ("GDB", Some(ToolButton::HowTo))); assert!(debugger.detail("").contains("install GDB 14 or newer")); }
    }

    #[cfg(not(unix))]
    #[test]
    fn nothing_is_installed_off_unix() {
        let s = Scratch::new();
        for row in rows(&ask(&s, None)).iter().filter(|r| r.state == ToolState::Missing) { assert_eq!(row.button(), Some(ToolButton::HowTo), "{}", row.tool.id) }
    }
}
