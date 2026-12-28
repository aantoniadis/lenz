//! RubyMine's (IntelliJ's) run configurations, read into Lenz's for Import RubyMine Run Configurations.
//!
//! RubyMine keeps shared configurations one per file in `.run/*.run.xml` (or the older `.idea/runConfigurations/`)
//! and the rest in `.idea/workspace.xml`. Every Ruby kind writes its settings as `<TAG NAME="…" VALUE="…"/>`, the
//! tag naming the kind (`RAILS_SERVER_CONFIG_SETTINGS_ID`); shell scripts use `<option name value/>`. Templates and
//! temporary configurations (the ones RubyMine makes for each test run) are left out. What Lenz has no counterpart
//! for is listed with the reason instead of being guessed at.

use std::path::{Path, PathBuf};

use super::{COMMAND, Configuration, Kind, Value, from_cwd, normal, ruby, split_args};

/// The largest configuration file read (`.run/*.run.xml`, `.idea/runConfigurations/*.xml`).
const MAX_FILE: u64 = 1 << 20;
/// The largest `.idea/workspace.xml` read: RubyMine keeps editor state and history there too, so it grows to megabytes;
/// only its run configurations are parsed.
const MAX_WORKSPACE: u64 = 64 << 20;
/// How deep `.run` is searched.
const RUN_DEPTH: usize = 4;
/// RubyMine's old way to start a script, before the script's own arguments.
const LEGACY_RUBY_ARGS: &str = "-e $stdout.sync=true;$stderr.sync=true;load($0=ARGV.shift)";

/// What a project's RubyMine files hold, as Lenz configurations.
#[derive(Debug, Default)]
pub struct Found {
    pub configurations: Vec<Configuration>,
    /// The configurations left out: name, and why.
    pub skipped: Vec<(String, String)>,
    /// Temporary configurations left out (RubyMine's per-run ones).
    pub temporary: usize,
    /// The files read.
    pub files: usize,
}

/// The files RubyMine keeps run configurations in, under `root`.
pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    run_files(&root.join(".run"), RUN_DEPTH, &mut found);
    found.sort();
    let mut legacy: Vec<PathBuf> = std::fs::read_dir(root.join(".idea/runConfigurations")).into_iter().flatten().flatten()
        .map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "xml") && p.is_file()).collect();
    legacy.sort();
    found.extend(legacy);
    let workspace = root.join(".idea/workspace.xml");
    if workspace.is_file() { found.push(workspace) }
    found
}

fn run_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() && depth > 0 { run_files(&path, depth - 1, out) }
        else if kind.is_file() && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".run.xml")) { out.push(path) }
    }
}

/// The run configurations of the RubyMine project at `root`.
pub fn find(root: &Path) -> Found {
    let mut found = Found::default();
    for path in sources(root) {
        let workspace = path.file_name().is_some_and(|n| n == "workspace.xml");
        let limit = if workspace { MAX_WORKSPACE } else { MAX_FILE };
        let text = match std::fs::metadata(&path) {
            Ok(m) if m.len() > limit => { found.skipped.push((shown(root, &path), format!("larger than {} MiB", limit >> 20))); continue }
            Ok(_) => match std::fs::read_to_string(&path) { Ok(t) => t, Err(e) => { found.skipped.push((shown(root, &path), e.to_string())); continue } },
            Err(e) => { found.skipped.push((shown(root, &path), e.to_string())); continue }
        };
        // The workspace: its run configurations' components alone, so the rest of a large file is neither parsed nor
        // able to make it unreadable.
        let text = if workspace { run_components(&text) } else { text };
        found.files += 1;
        if let Err(e) = read(root, &text, &mut found) { found.skipped.push((shown(root, &path), format!("not readable XML: {e}"))) }
    }
    found
}

/// The run configurations' `<component>` elements of a RubyMine workspace's `text`, in a `<project>` of their own.
fn run_components(text: &str) -> String {
    let mut out = String::from("<project>");
    // Components do not nest: each runs from `<component ` to its own `/>` or the first `</component>` after it.
    for piece in text.split("<component ").skip(1) {
        let tag = piece.split_once('>').map_or(piece, |(t, _)| t);
        let wanted = ["\"RunManager\"", "\"ProjectRunConfigurationManager\""].iter().any(|name| tag.contains(&format!("name={name}")));
        if !wanted { continue }
        let body = if tag.ends_with('/') { format!("{tag}>") } else { piece.split_once("</component>").map_or_else(|| piece.to_owned(), |(b, _)| format!("{b}</component>")) };
        out.push_str("<component ");
        out.push_str(&body);
    }
    out.push_str("</project>");
    out
}

fn shown(_root: &Path, path: &Path) -> String {
    let home = lenz_content::dirs::home().map(PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The configurations in one RubyMine file's `text`, added to `found`.
pub fn read(root: &Path, text: &str, found: &mut Found) -> Result<(), roxmltree::Error> {
    let doc = roxmltree::Document::parse(text)?;
    let managers = doc.descendants().filter(|n| n.has_tag_name("component")
        && matches!(n.attribute("name"), Some("ProjectRunConfigurationManager" | "RunManager")));
    for manager in managers {
        for c in manager.children().filter(|n| n.has_tag_name("configuration")) {
            let name = c.attribute("name").unwrap_or_default().trim();
            if c.attribute("default") == Some("true") || name.is_empty() || name == "<template>" { continue }
            if c.attribute("temporary") == Some("true") { found.temporary += 1; continue }
            match convert(root, c) {
                Ok(mut config) => {
                    // A file can hold two configurations of one name (a merge's result): the later one is renamed.
                    let base = config.name.clone();
                    let mut n = 2;
                    while found.configurations.iter().any(|f| f.name == config.name) { config.name = format!("{base} ({n})"); n += 1 }
                    found.configurations.push(config);
                }
                Err(why) => found.skipped.push((name.to_owned(), why)),
            }
        }
    }
    Ok(())
}

/// One configuration's settings: `NAME`/`VALUE` pairs of any tag, and `<option name value/>`.
struct Settings<'a> {
    pairs: Vec<(&'a str, &'a str)>,
}

impl<'a> Settings<'a> {
    fn of(c: roxmltree::Node<'a, 'a>) -> Self {
        let pairs = c.children().filter(roxmltree::Node::is_element).filter_map(|n| match (n.attribute("NAME"), n.attribute("VALUE")) {
            (Some(k), Some(v)) => Some((k, v)),
            _ if n.has_tag_name("option") => Some((n.attribute("name")?, n.attribute("value")?)),
            _ => None,
        }).collect();
        Self { pairs }
    }

    fn get(&self, key: &str) -> &'a str {
        self.pairs.iter().rev().find(|(k, _)| *k == key).map_or("", |(_, v)| v.trim())
    }
}

fn convert(root: &Path, c: roxmltree::Node<'_, '_>) -> Result<Configuration, String> {
    let kind = c.attribute("type").unwrap_or_default();
    let s = Settings::of(c);
    let x = |text: &str| expand(root, text);
    let env: Vec<(String, String)> = c.children().filter(|n| n.has_tag_name("envs")).flat_map(|e| e.children())
        .filter(|n| n.has_tag_name("env")).filter_map(|n| Some((n.attribute("name")?.to_owned(), x(n.attribute("value").unwrap_or_default()))))
        .filter(|(k, _)| !k.is_empty()).collect();
    let words = |text: &str| split_args(&x(text)).map_err(|why| format!("its arguments: {why}"));
    let mut ruby_args = x(s.get("RUBY_ARGS"));
    if let Some(rest) = ruby_args.trim().strip_prefix(LEGACY_RUBY_ARGS) { ruby_args = rest.trim().to_owned() }
    let mut cwd = s.get("WORK DIR");
    if kind == "ShConfigurationType" { cwd = s.get("SCRIPT_WORKING_DIRECTORY") }
    let cwd = match relative(root, &x(cwd)) {
        Where::Project => None,
        Where::Inside(rel) => Some(rel),
        Where::Outside(_) => return Err("its working folder is outside the project".into()),
    };
    let name = c.attribute("name").unwrap_or_default().trim().to_owned();
    let mut ruby_args = words(&ruby_args)?;
    // A framework's configuration, with the fields given that are not empty.
    let make = |kind: Kind, own: Vec<(&'static str, Option<String>)>, args: Vec<String>| {
        let mut c = Configuration::new(name.clone(), kind);
        c.values.extend(own.into_iter().filter_map(|(key, v)| Some((key, Value::Text(v.filter(|v| !v.is_empty())?)))));
        c.args = args;
        c
    };
    // A path as Lenz has it: read from the configuration's folder.
    let path_of = |key: &str| {
        let given = x(s.get(key));
        if given.trim().is_empty() { return None }
        match relative(root, &given) {
            Where::Project => Some(from_cwd(cwd.as_deref(), "")).filter(|p| !p.is_empty()),
            Where::Inside(p) => Some(from_cwd(cwd.as_deref(), &p)).filter(|p| !p.is_empty()),
            Where::Outside(p) => Some(p),
        }
    };
    let text = |key: &str| Some(x(s.get(key))).filter(|v| !v.is_empty());
    let mut config = match kind {
        "RailsRunConfigurationType" => {
            let mut c = make(&ruby::RAILS_SERVER, vec![("host", text("IP")), ("environment", text("ENVIRONMENT_TYPE"))], words(s.get("SCRIPT_ARGS"))?);
            let port = s.get("PORT");
            if !port.is_empty() { c = c.with("port", Value::Number(port.parse().map_err(|_| format!("its port {port} is not a number"))?)) }
            c
        }
        "IrbRunConfigurationType" => {
            let script = s.get("SCRIPT_PATH");
            let mut args = words(s.get("SCRIPT_ARGS"))?;
            if s.get("CONSOLE_TYPE") == "RAILS" || s.get("IS_RAILS_CONSOLE") == "true" || script.ends_with("/rails") {
                if args.first().is_some_and(|a| a == "console" || a == "c") { args.remove(0); }
                // The old form named the environment alone: `console development`.
                let mut environment = None;
                if let [env] = args.as_slice() && !env.starts_with('-') { environment = Some(env.clone()); args.clear(); }
                make(&ruby::RAILS_CONSOLE, vec![("environment", environment)], args)
            } else {
                make(&COMMAND, vec![("program", Some("irb".into()))], args)
            }
        }
        "RubyRunConfigurationType" => {
            let script = path_of("SCRIPT_PATH").ok_or("it names no script")?;
            make(&ruby::RUBY, vec![("script", Some(script))], words(s.get("SCRIPT_ARGS"))?)
        }
        "RakeRunConfigurationType" => {
            let task = s.get("RAKE_TASK_NAME");
            if task.is_empty() { return Err("it names no task".into()) }
            let task_args = x(s.get("RAKE_TASK_ARGS"));
            let task = if task_args.is_empty() { task.to_owned() } else { format!("{task}[{task_args}]") };
            let flags = [("RAKE_TASK_OPTION_TRACE", "--trace"), ("RAKE_TASK_OPTION_DRYRUN", "--dry-run"), ("RAKE_TASK_OPTION_PREREQS", "--prereqs")];
            make(&ruby::RAKE, vec![("task", Some(task))], flags.iter().filter(|(key, _)| s.get(key) == "true").map(|(_, flag)| (*flag).to_owned()).collect())
        }
        "RSpecRunConfigurationType" => {
            let one = s.get("TEST_TEST_TYPE") == "TEST_SCRIPT";
            let path = path_of(if one { "TEST_SCRIPT_PATH" } else { "TESTS_FOLDER_PATH" });
            if one && path.is_none() { return Err("it names no spec file".into()) }
            let mask = s.get("TEST_FILE_MASK");
            let mut args = Vec::new();
            if !one && !mask.is_empty() && mask != "**/*_spec.rb" { args.extend(["--pattern".to_owned(), mask.to_owned()]) }
            args.extend(words(s.get("SPEC_ARGS"))?);
            make(&ruby::RSPEC, vec![("path", path), ("test", text("SPEC_EXAMPLE_NAME"))], args)
        }
        "TestUnitRunConfigurationType" => {
            let one = s.get("TEST_TEST_TYPE") == "TEST_SCRIPT";
            let path = path_of(if one { "TEST_SCRIPT_PATH" } else { "TESTS_FOLDER_PATH" });
            if one && path.is_none() { return Err("it names no test file".into()) }
            let from = cwd.as_ref().map_or_else(|| root.to_path_buf(), |c| root.join(c));
            if super::nearest(&from, root, |d| crate::preferences::runnable(&d.join("bin/rails"))).is_none() && !path.as_deref().is_some_and(|t| from.join(t).is_file()) {
                return Err("a folder of tests outside a Rails app: use Run Tests in Directory".into());
            }
            // `-Itest` is what Lenz passes itself outside Rails; Rails loads its own.
            ruby_args.retain(|a| a != "-Itest");
            make(&ruby::MINITEST, vec![("path", path), ("test", text("TEST_METHOD_NAME"))], words(s.get("RUNNER_OPTIONS"))?)
        }
        "ShConfigurationType" => {
            let interpreter = x(s.get("INTERPRETER_PATH"));
            let script_text = s.get("SCRIPT_TEXT");
            if s.get("EXECUTE_SCRIPT_FILE") != "true" && !script_text.is_empty() {
                let shell = if interpreter.is_empty() { "sh".to_owned() } else { interpreter };
                make(&COMMAND, vec![("program", Some(shell))], vec!["-c".to_owned(), x(script_text)])
            } else {
                let script = match relative(root, &x(s.get("SCRIPT_PATH"))) {
                    Where::Project => return Err("it names no script".into()),
                    // A bare name would be looked up on PATH.
                    Where::Inside(p) => {
                        let p = from_cwd(cwd.as_deref(), &p);
                        if p.contains('/') { p } else { format!("./{p}") }
                    }
                    Where::Outside(p) => p,
                };
                let options = words(s.get("SCRIPT_OPTIONS"))?;
                if interpreter.is_empty() {
                    make(&COMMAND, vec![("program", Some(script))], options)
                } else {
                    let mut args = words(s.get("INTERPRETER_OPTIONS"))?;
                    args.push(script);
                    args.extend(options);
                    make(&COMMAND, vec![("program", Some(interpreter))], args)
                }
            }
        }
        t if t.contains("Remote") || c.children().any(|n| n.tag_name().name() == "RUBY_REMOTE_DEBUG_CONFIG") => {
            return Err("remote debugging: start the program with rdbg --open and use Debug › Attach to Debugger…".into());
        }
        "" => return Err("it has no type".into()),
        t => return Err(format!("RubyMine's {} configurations have no Lenz counterpart", t.trim_end_matches("ConfigurationType").trim_end_matches("RunConfigurationType"))),
    };
    config.env = env;
    config.cwd = cwd;
    if !ruby_args.is_empty() {
        // `irb` alone is a Command here, which has no field for them.
        if config.kind == &COMMAND { config.env.push(("RUBYOPT".into(), ruby_args.join(" "))) } else { config = config.with("ruby_args", Value::List(ruby_args)) }
    }
    config.check().map_err(str::to_owned)?;
    Ok(config)
}

enum Where {
    /// The project folder itself (or nothing given).
    Project,
    Inside(String),
    Outside(String),
}

/// `path` relative to the project when inside it.
fn relative(root: &Path, path: &str) -> Where {
    let path = path.trim();
    if path.is_empty() { return Where::Project }
    let p = Path::new(path);
    let p = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
    let normal = normal(&p);
    match normal.strip_prefix(root) {
        Ok(rel) if rel.as_os_str().is_empty() => Where::Project,
        Ok(rel) => Where::Inside(rel.to_string_lossy().into_owned()),
        Err(_) => Where::Outside(normal.to_string_lossy().into_owned()),
    }
}

/// `text` with RubyMine's path macros replaced: the project (`$PROJECT_DIR$`, `$MODULE_DIR$`) and home.
fn expand(root: &Path, text: &str) -> String {
    let project = root.to_string_lossy();
    let mut out = text.replace("$PROJECT_DIR$", &project).replace("$MODULE_DIR$", &project).replace("$ContentRoot$", &project);
    if out.contains("$USER_HOME$") && let Some(home) = lenz_content::dirs::home() {
        out = out.replace("$USER_HOME$", &PathBuf::from(home).to_string_lossy());
    }
    out
}
