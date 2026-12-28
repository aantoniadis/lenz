//! Python's frameworks: a script or a module, Django's server and pytest, run with the project's own Python.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use super::{Aid, Begin, Configuration, Debugger, Kind, Origin, Value, Way, debuggers::plain_names, environment::{Environment, Look, Server, Takes, set_var}, frameworks::{CWD, ENV, Env, Field, Framework, Group, Icon, Input, Made, NAME, NewTests, OpenFile, Part, Place, Source, Tests, Tool, args, runner}, quote_arg};
use crate::{semantics::provider::{Settings, find_executable, path_in}, test_run::{Plan, Report, Selector, Target}, test_scaffold::NewTest};
use lenz_content::highlight::{Language, TestStyle};
use serde_json::json;

mod pytest;
mod unittest;

pub use pytest::PYTEST;
pub use unittest::{DJANGO_TEST, UNITTEST};

pub static GROUP: Group = Group {
    name: "Python",
    frameworks: &[&PYTHON, &DJANGO, &PYTEST, &UNITTEST, &DJANGO_TEST],
    manifests: &["pyproject.toml", "manage.py", "setup.py", "setup.cfg", "requirements.txt", "Pipfile", "pytest.ini", "tox.ini"],
    file: |path| path.ends_with(".py"),
    test_path: |path| test_file(path) || path == "conftest.py" || path.ends_with("/conftest.py") || path.ends_with(".py") && path.split('/').rev().skip(1).any(|f| TEST_FOLDERS.contains(&f)),
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Python).then_some(&PYTEST),
    runner: Some(pytest::runner),
    new_test: Some(Made::File(&NewTests { named: collected, refusal: "A Python test's name is test_….py or …_test.py", propose: new_test, placed: None })),
    tool: Some(Tool { program: "python3", provider: "pyright", own: Some(crate::semantics::python::interpreter) }),
    environment: Some(&ENVIRONMENT),
    debugger: Some(&DEBUGPY),
};

pub static ENVIRONMENT: Environment = Environment {
    row: "Python",
    key: "python",
    file: "a.py",
    programs: &["python3", "python"],
    version: &["--version"],
    home: None,
    home_first: false,
    managed: &["MISE_PYTHON_VERSION", "ASDF_PYTHON_VERSION"],
    of_project: Some(about),
    installed,
    adds: |home, _, vars| {
        if home.folder.join("pyvenv.cfg").is_file() { set_var(vars, "VIRTUAL_ENV", home.folder.to_string_lossy()) }
        None
    },
    // Pyright runs in Node: its own, not one that a conda environment holds.
    server: Some(Server { provider: "pyright", takes: Takes::Setting("pythonPath") }),
};

/// The environments of the project: its own folders, those that Poetry and Pipenv made for it, and conda's.
fn installed(look: &Look) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = look.folders().flat_map(|d| [d.join(".venv"), d.join("venv")]).collect();
    let folders: Vec<PathBuf> = look.folders().filter_map(|d| std::fs::canonicalize(d).ok()).collect();
    let poetry = match (look.var)("POETRY_CACHE_DIR") {
        Some(dir) => vec![PathBuf::from(dir)],
        None => vec![look.folder("XDG_CACHE_HOME", ".cache").join("pypoetry"), look.home.join("Library/Caches/pypoetry")],
    };
    let marks: Vec<String> = folders.iter().map(|d| format!("-{}-py", poetry_hash(d))).collect();
    found.extend(poetry.into_iter().flat_map(|d| look.versions(d.join("virtualenvs"))).filter(|env| marks.iter().any(|m| env.file_name().is_some_and(|n| n.to_string_lossy().contains(m.as_str())))));
    let pipenv = (look.var)("WORKON_HOME").map_or_else(|| look.data("virtualenvs"), PathBuf::from);
    found.extend(look.versions(pipenv).into_iter().filter(|env| {
        let project = lenz_content::theme::read_bounded(&env.join(".project")).unwrap_or_default();
        folders.iter().any(|d| std::fs::canonicalize(String::from_utf8_lossy(&project).trim()).is_ok_and(|p| p == *d))
    }));
    let conda = lenz_content::theme::read_bounded(&look.home.join(".conda/environments.txt")).unwrap_or_default();
    found.extend(String::from_utf8_lossy(&conda).lines().map(PathBuf::from).filter(|p| p.is_absolute()));
    found
}

/// What Poetry puts in the name of a folder's environment: the start of its path's SHA-256, in base64 for URLs.
pub(super) fn poetry_hash(folder: &Path) -> String {
    use sha2::Digest;
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let digest = sha2::Sha256::digest(folder.as_os_str().as_encoded_bytes());
    let bits = digest.iter().take(6).fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
    (0..8).rev().filter_map(|i| LETTERS.get((bits >> (i * 6) & 63) as usize)).map(|b| *b as char).collect()
}

/// Who made an environment, where its name does not say it, and its Python's version.
fn about(folder: &Path) -> String {
    let numbered = |v: &str| v.split('.').take(3).collect::<Vec<_>>().join(".");
    let (from, version) = match std::fs::read_to_string(folder.join("pyvenv.cfg")) {
        Ok(cfg) => (super::environment::title(folder).1, cfg.lines().find_map(|l| l.split_once('=').filter(|(k, _)| matches!(k.trim(), "version" | "version_info")).map(|(_, v)| numbered(v.trim())))),
        Err(_) => ("conda".into(), std::fs::read_dir(folder.join("conda-meta")).ok().and_then(|entries| {
            entries.filter_map(Result::ok).find_map(|e| {
                let name = e.file_name();
                let version = name.to_str()?.strip_prefix("python-")?.split('-').next()?;
                version.starts_with(|c: char| c.is_ascii_digit()).then(|| numbered(version))
            })
        })),
    };
    [from, version.unwrap_or_default()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// debugpy, from the project's own environment.
pub static DEBUGPY: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "debugpy",
        begin: "launch",
        launch: |paths| {
            // Its names for what Python adds to every object and module, left out of the variables.
            let shown = json!({"special": "hide", "function": "hide", "class": "hide", "protected": "inline"});
            let mut args = json!({"console": "integratedTerminal", "subProcess": false, "redirectOutput": false, "justMyCode": false, "variablePresentation": shown});
            // A module is found by its real path, whatever the folder was opened as.
            if paths.opened != paths.real { args["pathMappings"] = json!([{"localRoot": paths.opened.to_string_lossy(), "remoteRoot": paths.real.to_string_lossy()}]) }
            args
        },
        // Lenz lists no running Python programs to attach to.
        attach: || json!({}),
        lingers: true,
        name: "debugpy",
        update: "update it (python -m pip install -U debugpy)",
        threads: "it is running",
        terminal: true,
        // How programs, tests and tasks end that did not fail.
        no_errors: Some(&["SystemExit", "Skipped", "SkipTest", "XFailed", "CancelledError"]), one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    },
    languages: &[Language::Python],
    templates: &[],
    exceptions: Ok(&["userUnhandled"]),
    always: &[],
    scripts: false,
    any_command: false,
    // Not the letters before a string (`f"…"`).
    names: |line| plain_names(line, "#", "\"'").into_iter().filter(|(at, _)| !line.get(at.end..).is_some_and(|rest| rest.starts_with(['"', '\'']))).collect(),
    asked: |_| false,
    fence: "python",
    // debugpy says it.
    expression: |_, _| None,
    tidy: false,
    library,
    hint: " (`x = 1` changes a variable)",
    way: Way::Adapter { begin, missing, ends: true },
};

/// A package's name, or the module's of Python's own library (`…/python3.14/json/decoder.py` is `json`).
fn library(path: &str) -> Option<String> {
    let installed = || ["/site-packages/", "/dist-packages/"].iter().find_map(|dir| path.rsplit_once(dir)).map(|(_, rest)| rest);
    let own = || path.rsplit_once("/lib/python3.").and_then(|(_, rest)| rest.split_once('/')).map(|(_, rest)| rest);
    let name = installed().or_else(own)?.split('/').next()?;
    Some(name.strip_suffix(".py").unwrap_or(name).to_owned())
}

/// Starts debugpy's adapter without the port it opens for other programs, which asks for no password. It must not read
/// modules of the project's folder in place of Python's own.
const ADAPTER: &str = include_str!("debugpy_adapter.py");

/// The adapter's start, and what it is told of `plan`: never the variables, which another program could read there.
fn begin(plan: &Plan, _: &Aid) -> Result<Begin, String> {
    let text = |a: &OsString| a.to_string_lossy().into_owned();
    let python: Vec<String> = std::iter::once(&plan.program).chain(plan.args.iter().take(plan.own)).map(text).collect();
    let mut rest = plan.args.iter().skip(plan.own);
    let first = rest.next();
    let module = first.is_some_and(|a| a == "-m");
    let name = if module { rest.next().map(text).unwrap_or_default() } else { plan.cwd.join(first.map(PathBuf::from).unwrap_or_default()).to_string_lossy().into_owned() };
    let mut args: Vec<String> = rest.map(text).collect();
    // Django's reloader runs the server in a child, where nothing stops.
    let serves = args.first().is_some_and(|a| a == "runserver") && (name == "django" || Path::new(&name).ends_with("manage.py"));
    if serves && !args.iter().any(|a| a == "--noreload") { args.push("--noreload".into()) }
    let launch = json!({"python": python, if module { "module" } else { "program" }: name, "args": args, "cwd": plan.cwd.to_string_lossy()});
    Ok(Begin { program: None, args: vec!["-c".into(), ADAPTER.into()], without: &[], launch })
}

/// What to install when `said`, the adapter's last words, names what is missing.
fn missing(plan: &Plan, said: &str) -> Option<String> {
    if said.contains("has no attribute 'serve'") || said.contains("cannot import name 'clients'") { return Some(debug_core::OPEN_PORT.into()) }
    if !said.contains("No module named 'debugpy'") { return None }
    // The project's own, as the run names it.
    let Some(python) = plan.from.as_deref().and_then(|f| f.strip_prefix("Python: ")).filter(|p| !p.contains(ON_PATH)) else {
        return Some("Debugging Python needs debugpy in an environment of the project: run python3 -m venv .venv, then .venv/bin/python -m pip install debugpy".into());
    };
    // A chosen one is named by its version there.
    let program = plan.program.to_string_lossy();
    let python = if program.ends_with(python) { python } else { &program };
    let uv = Path::new(&plan.program).ancestors().nth(3).is_some_and(|project| project.join("uv.lock").is_file()) || plan.cwd.join("uv.lock").is_file();
    Some(format!("Debugging Python needs debugpy: run {}", if uv { "uv add --dev debugpy".to_owned() } else { format!("{} -m pip install debugpy", quote_arg(python)) }))
}

/// How a run names a Python that is not the project's.
const ON_PATH: &str = " on PATH";

/// Whether pytest finds tests in a file of this name, or Django's own runner does.
fn test_file(rel: &str) -> bool {
    let name = rel.rsplit_once('/').map_or(rel, |(_, name)| name);
    name.strip_suffix(".py").is_some_and(|stem| stem.starts_with("test_") || stem.ends_with("_test") || stem == "tests")
}

/// Whether pytest itself does, without settings that name others.
fn collected(rel: &str) -> bool {
    test_file(rel) && rel != "tests.py" && !rel.ends_with("/tests.py")
}

/// A test in the folder of tests that the source's package has, else in the project's, else beside the source: a function, or
/// for a runner that does not run those a class.
fn new_test(source: &Source) -> Option<NewTest> {
    let project = Path::new(source.rel).ancestors().skip(1).filter_map(Path::to_str).find(|dir| GROUP.manifests.iter().any(|m| {
        source.files.iter().any(|f| if dir.is_empty() { **f == **m } else { f.strip_prefix(dir).and_then(|f| f.strip_prefix('/')) == Some(*m) })
    })).unwrap_or("");
    let project = if project.is_empty() { String::new() } else { format!("{project}/") };
    let inner = source.rel.strip_prefix(&*project)?.strip_suffix(".py")?;
    // `src` holds packages and is none itself.
    let (src, module) = inner.strip_prefix("src/").map_or(("", inner), |module| ("src/", module));
    // A package's own file is imported by the package's name.
    let package = module == "__init__" || module.ends_with("/__init__");
    let module = if package { module.strip_suffix("/__init__")? } else { module };
    let (above, name) = module.rsplit_once('/').unwrap_or(("", module));
    let folder = match if package { module } else { above } { "" => String::new(), dir => format!("{dir}/") };
    let holds = |dir: &str| source.files.iter().any(|f| f.starts_with(dir));
    let dir = TEST_FOLDERS.iter().map(|t| format!("{project}{src}{folder}{t}/")).find(|dir| !folder.is_empty() && holds(dir)).or_else(|| {
        let tests = TEST_FOLDERS.iter().map(|t| format!("{project}{t}/")).find(|dir| holds(dir))?;
        let flat = source.files.iter().filter_map(|f| f.strip_prefix(&*tests)).any(|f| !f.contains('/') && collected(f));
        let own = format!("{tests}{folder}");
        Some(if flat && !holds(&own) { tests } else { own })
    }).unwrap_or_else(|| format!("{project}{src}{folder}"));
    // `__main__` runs its package when it is imported.
    let import = match above {
        _ if name == "__main__" || !module.split('/').all(identifier) => String::new(),
        "" => format!("import {name}\n\n\n"),
        above => format!("from {} import {name}\n\n\n", above.replace('/', ".")),
    };
    let path = format!("{dir}test_{name}.py");
    let plain = name.replace(|c: char| !c.is_alphanumeric(), "_");
    let (before, after) = match runner(&PYTEST, &source.root.join(&path), Some(source.root), None, source.settings) {
        Ok(kind) if kind != &PYTEST => {
            let (first, base) = if kind == &DJANGO_TEST { ("from django.test import TestCase", "TestCase") } else { ("import unittest", "unittest.TestCase") };
            let words = plain.trim_start_matches(|c: char| c.is_numeric() || c == '_').split('_');
            let class: String = words.flat_map(|w| { let mut letters = w.chars(); letters.next().into_iter().flat_map(char::to_uppercase).chain(letters) }).collect();
            (format!("{first}\n\n{}class {class}Test({base}):\n    def test_{plain}(self):", if import.is_empty() { "\n" } else { &import }), "\n        pass\n")
        }
        _ => (format!("{import}def test_{plain}():"), "\n    pass\n"),
    };
    Some(NewTest { path, caret: before.len(), text: before + after })
}

/// Whether Python takes `name` as a name.
fn identifier(name: &str) -> bool {
    const KEYWORDS: [&str; 35] = ["False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if",
        "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield"];
    !name.starts_with(|c: char| c.is_numeric()) && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !KEYWORDS.contains(&name)
}

/// Options for Python itself.
const PYTHON_ARGS: Field = Field::new("python_args", "Python arguments", "-X dev", Input::Args, Part::How);

pub static PYTHON: Framework = Framework {
    id: "python",
    label: "Python script or module",
    heading: "Python",
    icon: Icon::File,
    fields: &[NAME, Field::new("script", "Script", "scripts/seed.py", Input::Path, Part::What).or("module", "It needs a script or a module", "Give a script or a module, not both"),
        Field::new("module", "Module", "shop.worker", Input::Text, Part::What), args("Program arguments"), ENV, PYTHON_ARGS, CWD],
    line: |c| match c.text("module") {
        Some(module) => format!("python{} -m {module}", python_args(c)),
        None => format!("python{} {}", python_args(c), c.text("script").unwrap_or_default()),
    },
    plan: |c, place| {
        if let Some(module) = c.text("module") { return python(c, place, vec!["-m".into(), module.into()]) }
        let script = c.text("script").unwrap_or_default();
        if !place.file(script).is_file() { return Err(format!("“{}”: {script} does not exist", c.name)) }
        python(c, place, vec![script.into()])
    },
    tests: None,
};

pub static DJANGO: Framework = Framework {
    id: "django",
    label: "Django server",
    heading: "Django",
    icon: Icon::Server,
    fields: &[NAME, Field::new("host", "IP address", "127.0.0.1", Input::Text, Part::What), Field::new("port", "Port", "8000", Input::Port, Part::What), args("Server arguments"), ENV, PYTHON_ARGS, CWD],
    line: |c| format!("python{} manage.py runserver{}", python_args(c), address(c).map(|a| format!(" {a}")).unwrap_or_default()),
    plan: |c, place| {
        let Some(home) = place.nearest(|d| d.join("manage.py").is_file()) else {
            let place = c.cwd.as_ref().map_or_else(|| place.root.display().to_string(), |cwd| format!("{cwd} or above it"));
            return Err(format!("“{}” needs a manage.py in {place}", c.name));
        };
        // Beside it, as it is typed by hand; from a folder below, where it is.
        let manage = if home == place.cwd { "manage.py".into() } else { home.join("manage.py").into() };
        let mut args: Vec<OsString> = vec![manage, "runserver".into()];
        args.extend(address(c).map(Into::into));
        python(c, place, args)
    },
    tests: None,
};

/// Where the server listens, as Django takes it; its own default when neither field is filled.
fn address(c: &Configuration) -> Option<String> {
    let port = c.number("port");
    match c.text("host") {
        // An address of the newer kind stands in brackets before its port.
        Some(host) => Some(format!("{}:{}", if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_owned() }, port.unwrap_or(8000))),
        None => port.map(|p| p.to_string()),
    }
}

fn python_args(c: &Configuration) -> String {
    c.list("python_args").iter().map(|a| format!(" {}", quote_arg(a))).collect()
}

/// `args` run by the Python of `c`'s project, after the options `c` gives Python itself.
fn python(c: &Configuration, place: &Place, args: Vec<OsString>) -> Result<Plan, String> {
    let (program, from) = interpreter(&place.env, path_in(&c.env))?;
    let own = c.list("python_args");
    let args = own.iter().map(OsString::from).chain(args).collect();
    Ok(Plan { from: Some(from), own: own.len(), ..place.starts(c, program.into(), args) })
}

/// The run of `targets` from their project's folder `home`: `args`, for its Python, name them.
fn run_of(targets: &[Target], home: &Path, env: &Env, args: Vec<OsString>) -> Result<Plan, String> {
    let first = targets.first().ok_or("No tests to run")?;
    let what = match (targets, &first.selector) {
        ([_], Some(Selector::Method(name) | Selector::Class(name))) => name.clone(),
        ([_], _) => first.file.strip_prefix(home).unwrap_or(&first.file).to_string_lossy().into_owned(),
        _ if targets.iter().all(|t| t.selector.is_none()) => format!("{} files", targets.len()),
        _ => format!("{} tests", targets.len()),
    };
    let (program, from) = interpreter(env, None)?;
    let label = format!("{}: {what}", first.framework.label);
    Ok(Plan { cwd: home.to_path_buf(), program: program.into(), args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label, from: Some(from), tap: None, build: None, start: Some(2), own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None })
}

/// What a run's variables `vars`, else Lenz's own, give `name`; it is taken out of them.
fn take(vars: &mut Vec<(OsString, OsString)>, name: &str) -> Option<OsString> {
    let mut set = None;
    vars.retain(|(k, v)| k != name || { set = Some(v.clone()); false });
    set.or_else(|| std::env::var_os(name)).filter(|v| !v.is_empty())
}

/// Has a run import from `folders` too, before those it is told of already.
pub(super) fn import_from(vars: &mut Vec<(OsString, OsString)>, folders: Vec<PathBuf>) -> Result<(), String> {
    if folders.is_empty() { return Ok(()) }
    let more = take(vars, "PYTHONPATH");
    let path = std::env::join_paths(folders.into_iter().chain(more.iter().flat_map(std::env::split_paths))).map_err(|e| e.to_string())?;
    vars.push(("PYTHONPATH".into(), path));
    Ok(())
}

/// Installs a part of a reporter and returns its folder. One whose path `PYTHONPATH` cannot hold is refused.
fn part(report: &Report, part: (&str, &str)) -> Result<PathBuf, String> {
    let file = crate::test_report::install(&report.cache, part, |b| *b == if cfg!(windows) { b';' } else { b':' }).map_err(|e| e.to_string())?;
    Ok(file.parent().map(Path::to_path_buf).unwrap_or_default())
}

/// Whether one of the options that `plan` gives Python itself is among `letters`, which stand alone or together.
fn has_option(plan: &Plan, letters: &[char]) -> bool {
    plan.args.iter().take(plan.own).any(|a| a.to_str().and_then(|a| a.strip_prefix('-')).is_some_and(|a| !a.starts_with(['-', 'W', 'X']) && a.contains(letters)))
}

/// The Python to run and how a message names it: the project's own, else the first on `path`, the run's own `PATH` when it sets
/// one, or on the `PATH` it is given.
fn interpreter(env: &Env, path: Option<&std::ffi::OsStr>) -> Result<(PathBuf, String), String> {
    if let Some(own) = &env.own {
        let own = own.clone()?;
        return Ok((own.program, format!("Python: {}", own.shown)));
    }
    let on = path.or_else(|| path_in(&env.vars));
    let found = ["python3", "python"].iter().find_map(|name| Some((find_executable(Path::new(name), on)?, *name)));
    let (program, name) = found.ok_or("Python is not on PATH. Install it, or set PATH in the environment of providers.pyright")?;
    let from = GROUP.from(env).filter(|_| path.is_none()).unwrap_or_else(|| format!("Python: {name}{ON_PATH}"));
    Ok((program, from))
}

/// What a project offers: Django's server, and its tests when it has some that their runner finds.
fn offers(dir: &Path, root: &Path, settings: &Settings) -> Vec<Configuration> {
    let found = |kind: super::Kind| Configuration { origin: Origin::Detected, ..Configuration::new(kind.label, kind) };
    let django = is_django(dir);
    let tests = GROUP.chosen_runner(settings, dir).unwrap_or_else(|| pytest::usual(dir, root, settings).0);
    let has = tests == &DJANGO_TEST && django || pytest::has_tests(dir);
    django.then_some(&DJANGO as Kind).into_iter().chain(has.then_some(tests)).map(found).collect()
}

/// Whether the folder `dir` has Django's `manage.py`.
fn is_django(dir: &Path) -> bool { head(&dir.join("manage.py")).is_some_and(|text| text.contains("django")) }

const TEST_FOLDERS: [&str; 2] = ["tests", "test"];

/// The start of a file: enough to find a section or a name in.
fn head(path: &Path) -> Option<String> { super::head(path, 64 << 10) }

/// A file runs as a script, and a package's `__main__.py` as its package. One that holds tests runs only when it says how.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    let stem = file.path.strip_suffix(".py")?;
    if test_file(file.path) && !file.text.contains("__main__") { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    let name = |part: &str| !part.is_empty() && !part.starts_with(|c: char| c.is_numeric()) && part.chars().all(|c| c.is_alphanumeric() || c == '_');
    let package = stem.strip_suffix("/__main__").filter(|dir| dir.split('/').all(name) && !dir.starts_with("src/"));
    let c = Configuration::new("", &PYTHON);
    Some(Ok(match package {
        Some(dir) => c.with("module", Value::Text(dir.replace('/', "."))),
        None => c.with("script", Value::Text(file.path.to_owned())),
    }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use super::pytest::{TESTS, test_plan};
    use super::super::{env, find, frameworks::Own, open_file, parse, plan};
    use crate::semantics::provider::ProviderSettings;
    use serde_json::json;

    pub(super) fn put(root: &Path, file: &str, text: &str) {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    pub(super) fn strings(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    pub(super) fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, &'static str)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.kind.id)).collect()
    }

    /// An environment whose Python is a file that holds nothing.
    pub(super) fn venv(root: &Path, dir: &str) {
        put(root, &format!("{dir}/pyvenv.cfg"), "version = 3.14.0\n");
        put(root, &format!("{dir}/bin/python"), "");
        std::fs::create_dir_all(root.join(dir).join("lib/python3.14/site-packages")).unwrap();
    }

    pub(in crate::run_config) fn own(program: &str) -> Env {
        Env { vars: Vec::new(), own: Some(Ok(Own { program: program.into(), shown: ".venv/bin/python".into() })), ..Env::default() }
    }

    #[test]
    fn a_django_project_offers_its_server_and_its_tests() {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("backend/manage.py", "import os\nfrom django.core.management import execute_from_command_line\n"), ("backend/pytest.ini", "[pytest]\n"), ("backend/shop/tests.py", "")] { put(d.path(), file, text) }
        assert_eq!(found(d.path(), &["backend/manage.py", "backend/pytest.ini"]), [("backend: Django server".into(), Some("backend".into()), "django"), ("backend: pytest".into(), Some("backend".into()), "pytest")]);
        // Django's own runner finds `tests.py`; pytest does not.
        std::fs::remove_file(d.path().join("backend/pytest.ini")).unwrap();
        assert_eq!(found(d.path(), &["backend/manage.py"]).len(), 1);
        put(d.path(), "backend/manage.py", "print('mine')\n");
        assert_eq!(found(d.path(), &["backend/manage.py"]), []);
    }

    #[test]
    fn pytest_is_found_from_its_settings_or_its_files() {
        for (file, text, offered) in [
            ("pytest.ini", "", true), ("pyproject.toml", "[project]\n[tool.pytest.ini_options]\naddopts = \"-q\"\n", true), ("setup.cfg", "[metadata]\n[tool:pytest]\n", true), ("tox.ini", "[pytest]\n", true),
            ("conftest.py", "", true), ("tests/conftest.py", "", true), ("test_cart.py", "", true), ("tests/test_cart.py", "", true), ("tests/unit/cart_test.py", "", true),
            ("pyproject.toml", "[project]\nname = \"x\"\n# [tool.pytest]\n", false), ("tests/tests.py", "", false), ("tests/helper.py", "", false), ("shop/cart.py", "", false),
        ] {
            let d = tempfile::tempdir().unwrap();
            put(d.path(), file, text);
            assert_eq!(found(d.path(), &[file]), if offered { vec![("pytest".to_owned(), None, "pytest")] } else { vec![] }, "{file}");
        }
    }

    #[test]
    fn python_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        for file in ["api/manage.py", "api/scripts/seed.py"] { put(d.path(), file, "") }
        let at = |kind: &str, fields: &str| parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\ncwd = \"api\"\n{fields}")).unwrap().configurations.remove(0);
        let run = |c: &Configuration| { let p = plan(c, d.path(), &own("/v/bin/python"), Path::new("")).unwrap(); assert_eq!((p.program.to_str(), p.cwd), (Some("/v/bin/python"), d.path().join("api"))); (strings(&p.args), p.own, c.detail()) };
        let ran = |args: &[&str], own: usize, detail: &str| (args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>(), own, detail.to_owned());
        let all = "args = [\"--size\", \"2 0\"]\nenv = { A = \"b\" }\npython_args = [\"-X\", \"dev\"]\n";
        assert_eq!(run(&at("python", &format!("script = \"scripts/seed.py\"\n{all}"))), ran(&["-X", "dev", "scripts/seed.py", "--size", "2 0"], 2, "python -X dev scripts/seed.py --size '2 0'"));
        assert_eq!(run(&at("python", "module = \"shop.worker\"\n")), ran(&["-m", "shop.worker"], 0, "python -m shop.worker"));
        assert_eq!(run(&at("django", "")), ran(&["manage.py", "runserver"], 0, "python manage.py runserver"));
        assert_eq!(run(&at("django", "port = 8001\n")), ran(&["manage.py", "runserver", "8001"], 0, "python manage.py runserver 8001"));
        assert_eq!(run(&at("django", "host = \"::1\"\n")).0, ["manage.py", "runserver", "[::1]:8000"]);
        assert_eq!(run(&at("django", &format!("host = \"0.0.0.0\"\nport = 80\n{all}"))), ran(&["-X", "dev", "manage.py", "runserver", "0.0.0.0:80", "--size", "2 0"], 2, "python -X dev manage.py runserver 0.0.0.0:80 --size '2 0'"));
        assert_eq!(run(&at("pytest", "")), ran(&["-m", "pytest"], 0, "python -m pytest"));
        assert_eq!(run(&at("pytest", &format!("path = \"tests/test_cart.py\"\ntest = \"TestCart::test_total\"\n{all}"))).0, ["-X", "dev", "-m", "pytest", "tests/test_cart.py::TestCart::test_total", "--size", "2 0"]);
        assert_eq!(run(&at("pytest", "path = \"tests\"\ntest = \"total and not tax\"\n")), ran(&["-m", "pytest", "tests", "-k", "total and not tax"], 0, "python -m pytest tests -k 'total and not tax'"));
        let refused = |c: Configuration| plan(&c, d.path(), &own("/v/bin/python"), Path::new("")).unwrap_err();
        assert_eq!(refused(at("python", "script = \"gone.py\"\n")), "“x”: gone.py does not exist");
        assert_eq!(refused(Configuration { cwd: None, ..at("django", "") }), format!("“x” needs a manage.py in {}", d.path().display()));
        for c in [at("python", &format!("module = \"m\"\n{all}")), at("django", &format!("host = \"h\"\nport = 1\n{all}")), at("pytest", &format!("path = \"p\"\ntest = \"t\"\n{all}"))] {
            assert_eq!(parse(&c.entry()).unwrap().configurations, [c]);
        }
    }

    #[test]
    fn a_python_configuration_needs_a_script_or_a_module() {
        let why = |fields: &str| parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"python\"\n{fields}")).unwrap().broken.remove(0).why;
        assert_eq!(why(""), "It needs a script or a module");
        assert_eq!(why("script = \"a.py\"\nmodule = \"a\"\n"), "Give a script or a module, not both");
        assert_eq!(why("script = \"../a.py\"\n"), "The path must stay inside the project");
    }

    /// Pyright's settings, with these variables and this `python` section.
    fn settings(vars: &[(&str, &str)], section: serde_json::Value) -> Settings {
        let env = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        Settings { providers: [("pyright".to_owned(), ProviderSettings { env, settings: Some(section), ..Default::default() })].into(), ..Default::default() }
    }

    #[test]
    fn the_projects_own_python_runs() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "tools/python3", "");
        put(root, "tools/named/python3.12", "");
        put(root, "api/app.py", "");
        put(root, "api/pyproject.toml", "[project]\nname = \"api\"\n");
        let tools = root.join("tools").to_string_lossy().into_owned();
        let app = Configuration { cwd: Some("api".into()), ..Configuration::new("x", &PYTHON).with("script", Value::Text("app.py".into())) };
        let run = |c: &Configuration, settings: &Settings| {
            let p = plan(c, root, &env(c.kind, &Default::default(), settings, root, &c.folder(root), &c.env).unwrap(), Path::new("")).unwrap();
            let last = |name: &str| p.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.to_string_lossy().into_owned());
            (PathBuf::from(&p.program).strip_prefix(root).unwrap().to_string_lossy().into_owned(), p.from.clone().unwrap(), last("PATH"), last("VIRTUAL_ENV"))
        };
        let plain = settings(&[("PATH", &tools)], serde_json::Value::Null);
        // On the PATH of the settings, or the configuration's own.
        assert_eq!(run(&app, &plain), ("tools/python3".into(), format!("Python from providers.pyright: {tools}/python3"), Some(tools.clone()), None));
        let own = Configuration { env: vec![("PATH".into(), tools.clone())], ..app.clone() };
        assert_eq!(run(&own, &Settings::default()).1, "Python: python3 on PATH");
        // The nearest environment, activated.
        venv(root, "venv");
        assert_eq!(run(&app, &plain), ("venv/bin/python".into(), "Python: venv/bin/python".into(), Some(format!("{}:{tools}", root.join("venv/bin").display())), Some(root.join("venv").to_string_lossy().into_owned())));
        venv(root, "api/.venv");
        assert_eq!(run(&app, &plain).1, "Python: api/.venv/bin/python");
        assert_eq!(run(&own, &plain).2, Some(tools.clone()), "its own variables win");
        assert_eq!(run(&Configuration { cwd: None, ..app.clone().with("script", Value::Text("api/app.py".into())) }, &plain).1, "Python: venv/bin/python");
        // The one configured for Pyright comes first, whatever its name.
        venv(root, "api/envs/dev");
        put(root, "api/pyproject.toml", "[tool.pyright]\nvenvPath = \"envs\"\nvenv = \"dev\"\n");
        assert_eq!(run(&app, &plain).1, "Python: api/envs/dev/bin/python");
        put(root, "api/pyproject.toml", "");
        let named = root.join("tools/named/python3.12").to_string_lossy().into_owned();
        assert_eq!(run(&app, &settings(&[], serde_json::json!({"pythonPath": named}))).0, "tools/named/python3.12");
    }

    #[test]
    fn a_missing_environment_is_said_and_no_other_python_runs() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "tools/python3", "");
        put(root, "app.py", "");
        put(root, "pyproject.toml", "[tool.pyright]\nvenvPath = \".\"\nvenv = \"gone\"\n");
        let tools = root.join("tools").to_string_lossy().into_owned();
        let app = Configuration::new("x", &PYTHON).with("script", Value::Text("app.py".into()));
        let refused = |settings: &Settings| plan(&app, root, &env(app.kind, &Default::default(), settings, root, root, &[]).unwrap(), Path::new("")).unwrap_err();
        let plain = settings(&[("PATH", &tools)], serde_json::Value::Null);
        let gone = root.join("gone");
        assert_eq!(refused(&plain), format!("The configured Python environment {} does not exist (venv \"gone\" with venvPath \".\" in {}). Create it (for example `python3 -m venv {}`) or correct the setting", gone.display(), root.join("pyproject.toml").display(), gone.display()));
        // Its Python was updated away.
        put(root, "pyproject.toml", "");
        venv(root, ".venv");
        std::fs::remove_file(root.join(".venv/bin/python")).unwrap();
        assert_eq!(refused(&plain), ".venv/bin/python does not exist. Create this Python environment again");
        std::fs::remove_dir_all(root.join(".venv")).unwrap();
        assert_eq!(refused(&settings(&[("PATH", "/none")], serde_json::Value::Null)), "Python is not on PATH. Install it, or set PATH in the environment of providers.pyright");
        // A command of the project's runs in the environment, and without one all the same, whatever else is on its PATH.
        put(root, "tools/ruby", "");
        put(root, "tools/go", "");
        put(root, "pyproject.toml", "[tool.pyright]\nvenvPath = \".\"\nvenv = \"gone\"\n");
        let command = Configuration::new("C", &super::super::COMMAND).with("program", Value::Text("true".into()));
        let given = |settings: &Settings| env(command.kind, &find(root, ["app.py"], &Settings::default()), settings, root, root, &[]).unwrap();
        assert!(plan(&command, root, &given(&plain), Path::new("")).is_ok());
        put(root, "pyproject.toml", "");
        venv(root, ".venv");
        let p = plan(&command, root, &given(&plain), Path::new("")).unwrap();
        assert!(p.env.contains(&("VIRTUAL_ENV".into(), root.join(".venv").into())) && p.from == Some("Python: .venv/bin/python".into()), "{p:?}");
    }

    /// What Lenz asks debugpy's adapter for `plan`, without what every program gets.
    fn asked(plan: &Plan) -> serde_json::Value {
        let super::super::Way::Adapter { begin, .. } = &DEBUGPY.way else { panic!("an adapter") };
        let begin = begin(plan, &Aid { folder: Path::new("/none"), cache: Path::new("/none"), settings: &Settings::default() }).unwrap();
        assert_eq!(strings(&begin.args), ["-c", ADAPTER]);
        begin.launch
    }

    #[test]
    fn a_python_lines_names_are_found() {
        let names = |line| (DEBUGPY.names)(line).into_iter().map(|(at, name)| { assert_eq!(&line[at], name); name }).collect::<Vec<_>>();
        assert_eq!(names("total += price(item.name, \"total\") # sum"), ["total", "price", "item"]);
        assert_eq!(names("s = f\"{total} é\" + rb'x' + été[i2] + \"\"\"a\"\"\""), ["s", "été", "i2"], "a string's letters are no name");
        assert_eq!(names("f(b, r)"), ["f", "b", "r"]);
        assert!(!["total", "@total"].into_iter().any(DEBUGPY.asked));
    }

    #[test]
    fn python_is_debugged_under_debugpy() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        venv(root, ".venv");
        put(root, "api/scripts/seed.py", "");
        put(root, "api/manage.py", "");
        let python = root.join(".venv/bin/python").to_string_lossy().into_owned();
        let under = |c: Configuration| {
            let c = Configuration { cwd: Some("api".into()), env: vec![("TOKEN".into(), "secret".into())], ..c };
            asked(&plan(&c, root, &env(c.kind, &Default::default(), &Default::default(), root, &c.folder(root), &c.env).unwrap(), Path::new("")).unwrap())
        };
        let text = |t: &str| Value::Text(t.into());
        let dev = Value::List(vec!["-X".into(), "dev".into()]);
        let cwd = root.join("api").to_string_lossy().into_owned();
        // Its variables are not in it: another program could read them there.
        assert_eq!(under(Configuration { args: vec!["--all".into()], ..Configuration::new("Seed", &PYTHON).with("script", text("scripts/seed.py")).with("python_args", dev) }),
            json!({"python": [python, "-X", "dev"], "program": format!("{cwd}/scripts/seed.py"), "args": ["--all"], "cwd": cwd}));
        assert_eq!(under(Configuration::new("Worker", &PYTHON).with("module", text("shop.worker"))), json!({"python": [python], "module": "shop.worker", "args": [], "cwd": cwd}));
        // Django's reloader runs the server in a child, where nothing stops.
        assert_eq!(under(Configuration::new("Web", &DJANGO).with("port", Value::Number(8001))), json!({"python": [python], "program": format!("{cwd}/manage.py"), "args": ["runserver", "8001", "--noreload"], "cwd": cwd}));
        assert_eq!(under(Configuration { args: vec!["--noreload".into()], ..Configuration::new("Web", &DJANGO) })["args"], json!(["runserver", "--noreload"]));
        assert_eq!(under(Configuration { args: vec!["runserver".into()], ..Configuration::new("Seed", &PYTHON).with("script", text("scripts/seed.py")) })["args"], json!(["runserver"]));
        let caret = Target { file: root.join("api/tests/test_cart.py"), line: Some(3), framework: &PYTEST, selector: Some(Selector::Method("TestCart::test_total".into())), lines: Vec::new() };
        let tests = test_plan(&[caret], &root.join("api"), &own(&python)).unwrap();
        assert_eq!(asked(&tests), json!({"python": [python], "module": "pytest", "args": ["tests/test_cart.py::TestCart::test_total"], "cwd": cwd}));

        // What every program gets.
        let paths = |real: &str| debug_core::Paths { opened: "/opened".into(), real: real.into() };
        let always = json!({"console": "integratedTerminal", "subProcess": false, "redirectOutput": false, "justMyCode": false,
            "variablePresentation": {"special": "hide", "function": "hide", "class": "hide", "protected": "inline"}});
        assert_eq!((DEBUGPY.adapter.launch)(&paths("/opened")), always);
        assert_eq!((DEBUGPY.adapter.launch)(&paths("/real"))["pathMappings"], json!([{"localRoot": "/opened", "remoteRoot": "/real"}]));
    }

    #[test]
    fn a_missing_debugpy_says_what_installs_it() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "tools/python3", "");
        put(root, "app.py", "");
        let tools = root.join("tools").to_string_lossy().into_owned();
        let missing = |said: &str| {
            let app = Configuration::new("x", &PYTHON).with("script", Value::Text("app.py".into()));
            let plan = plan(&app, root, &env(app.kind, &Default::default(), &settings(&[("PATH", &tools)], serde_json::Value::Null), root, root, &[]).unwrap(), Path::new("")).unwrap();
            let super::super::Way::Adapter { missing, .. } = &DEBUGPY.way else { panic!("an adapter") };
            missing(&plan, said)
        };
        let none = "Traceback (most recent call last):\n  File \"<string>\", line 4, in <module>\nModuleNotFoundError: No module named 'debugpy'\n";
        assert_eq!(missing(none).unwrap(), "Debugging Python needs debugpy in an environment of the project: run python3 -m venv .venv, then .venv/bin/python -m pip install debugpy");
        venv(root, ".venv");
        assert_eq!(missing(none).unwrap(), "Debugging Python needs debugpy: run .venv/bin/python -m pip install debugpy");
        put(root, "uv.lock", "");
        assert_eq!(missing(none).unwrap(), "Debugging Python needs debugpy: run uv add --dev debugpy");
        // A version that Lenz cannot keep closed.
        for gone in ["AttributeError: module 'debugpy.adapter.clients' has no attribute 'serve'", "ImportError: cannot import name 'clients' from 'debugpy.adapter' (/x/__init__.py)"] { assert_eq!(missing(gone).as_deref(), Some(debug_core::OPEN_PORT)) }
        assert_eq!(missing("MemoryError"), None);
    }

    #[test]
    fn a_result_alone_says_what_runs_it_again() {
        let failed = |file: &str, name: &str| Target { file: PathBuf::from(file), line: Some(1), framework: &PYTEST, selector: (TESTS.named)(name), lines: Vec::new() };
        let run = |targets: &[Target]| (TESTS.plan)(targets, Path::new("/m"), &own("/v/bin/python")).map(|p| (strings(&p.args), p.label)).unwrap();
        let several = [failed("/m/tests/test_cart.py", "test_prices[one: a[b]]"), failed("/m/tests/test_cart.py", "TestCart::test_total"), Target::whole("/m/tests/test_tax.py".into(), &PYTEST)];
        assert_eq!(run(&several), (["-m", "pytest", "tests/test_cart.py::test_prices[one: a[b]]", "tests/test_cart.py::TestCart::test_total", "tests/test_tax.py"].map(str::to_owned).to_vec(), "pytest: 3 tests".into()));
        assert_eq!(run(&several[..1]).1, "pytest: test_prices[one: a[b]]");
        assert_eq!((TESTS.plan)(&[], Path::new("/m"), &Env::default()), Err("No tests to run".into()));
    }

    #[test]
    fn run_current_file_runs_a_python_file() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "api/pyproject.toml", "");
        let of = |file: &str, text: &str| open_file(d.path(), &d.path().join(file), text).map(|c| (c.name.clone(), c.cwd.clone(), c.detail()));
        assert_eq!(of("api/scripts/seed.py", ""), Ok(("Python: api/scripts/seed.py".into(), Some("api".into()), "python scripts/seed.py".into())));
        assert_eq!(of("tools/x.py", ""), Ok(("Python: tools/x.py".into(), None, "python tools/x.py".into())));
        for (file, line) in [("api/shop/worker/__main__.py", "python -m shop.worker"), ("api/__main__.py", "python __main__.py"), ("api/src/shop/__main__.py", "python src/shop/__main__.py"), ("api/my-tool/__main__.py", "python my-tool/__main__.py")] { assert_eq!(of(file, "").unwrap().2, line) }
        for file in ["api/tests/test_cart.py", "api/shop/tests.py", "api/cart_test.py"] {
            assert_eq!(of(file, "def test_a(): pass\n"), Err("This file holds tests: Run Tests in File runs them"), "{file}");
            assert!(of(file, "if __name__ == '__main__':\n    unittest.main()\n").is_ok());
        }
    }

    /// Where the test of `rel` goes among these files, and what it holds up to the caret.
    fn proposed(rel: &str, files: &[&str]) -> Option<(String, String)> {
        let files: Vec<std::sync::Arc<str>> = files.iter().chain([&rel]).map(|f| (*f).into()).collect();
        let new = (GROUP.new_test?.file()?.propose)(&Source { root: Path::new("/none"), rel, text: "", files: &files, settings: &Settings::default() })?;
        assert_eq!(&new.text[new.caret..], "\n    pass\n");
        Some((new.path, new.text[..new.caret].to_owned()))
    }

    #[test]
    fn create_test_makes_a_python_test_where_the_project_keeps_them() {
        let at = |rel: &str, files: &[&str]| proposed(rel, files).unwrap().0;
        let own = "from shop import cart\n\n\ndef test_cart():";
        assert_eq!(proposed("shop/cart.py", &[]), Some(("shop/test_cart.py".into(), own.into())));
        // The package's own tests, then the project's: by folder, or side by side as they are there.
        assert_eq!(at("shop/cart.py", &["shop/tests/__init__.py", "tests/test_a.py"]), "shop/tests/test_cart.py");
        assert_eq!(at("shop/cart.py", &["tests/conftest.py"]), "tests/shop/test_cart.py");
        assert_eq!(at("shop/cart.py", &["test/api/test_a.py"]), "test/shop/test_cart.py");
        assert_eq!(at("shop/cart.py", &["tests/test_a.py"]), "tests/test_cart.py");
        assert_eq!(at("shop/cart.py", &["tests/test_a.py", "tests/shop/test_b.py"]), "tests/shop/test_cart.py");
        assert_eq!(at("cart.py", &["tests/conftest.py"]), "tests/test_cart.py");
        // `src` holds the packages: it is no part of their names, nor of the folders of tests.
        assert_eq!(proposed("src/shop/cart.py", &["tests/conftest.py"]), Some(("tests/shop/test_cart.py".into(), own.into())));
        assert_eq!(proposed("src/shop/cart.py", &[]), Some(("src/shop/test_cart.py".into(), own.into())));
        assert_eq!(at("src/shop/cart.py", &["src/shop/tests/test_a.py"]), "src/shop/tests/test_cart.py");
        // Each project of a folder has tests of its own.
        assert_eq!(proposed("api/shop/cart.py", &["api/pyproject.toml", "api/tests/conftest.py", "tests/test_a.py"]), Some(("api/tests/shop/test_cart.py".into(), own.into())));
        assert_eq!(proposed("shop/api/cart.py", &[]).unwrap().1, "from shop.api import cart\n\n\ndef test_cart():");
        assert_eq!(proposed("cart.py", &[]), Some(("test_cart.py".into(), "import cart\n\n\ndef test_cart():".into())));
        assert_eq!(proposed("shop/__init__.py", &["tests/test_a.py"]), Some(("tests/test_shop.py".into(), "import shop\n\n\ndef test_shop():".into())));
        assert_eq!(proposed("shop/api/__init__.py", &[]), Some(("shop/api/test_api.py".into(), "from shop import api\n\n\ndef test_api():".into())));
        assert_eq!(proposed("__init__.py", &[]), None);
        // What cannot be imported, or runs when it is, is left to the user.
        assert_eq!(proposed("my-script.py", &[]), Some(("test_my-script.py".into(), "def test_my_script():".into())));
        for rel in ["my-shop/cart.py", "lambda/cart.py", "2024/cart.py"] { assert_eq!(proposed(rel, &[]).unwrap().1, "def test_cart():", "{rel}") }
        assert_eq!(proposed("shop/__main__.py", &[]).unwrap().1, "def test___main__():");
    }

    #[test]
    fn create_test_writes_a_test_case_for_unittest_and_django() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "manage.py", "import django\n");
        let made = |rel: &str, id: &str| {
            let folders = json!({d.path().to_string_lossy(): {"python": {"runner": id}}});
            let settings = Settings { tools: folders.as_object().map(|f| f.clone().into()).unwrap(), ..Default::default() };
            let new = (GROUP.new_test.unwrap().file().unwrap().propose)(&Source { root: d.path(), rel, text: "", files: &["tests/conftest.py".into(), rel.into()], settings: &settings }).unwrap();
            assert_eq!(&new.text[new.caret..], "\n        pass\n");
            (new.path, new.text[..new.caret].to_owned())
        };
        assert_eq!(made("shop/my_cart.py", "unittest"), ("tests/shop/test_my_cart.py".into(), "import unittest\n\nfrom shop import my_cart\n\n\nclass MyCartTest(unittest.TestCase):\n    def test_my_cart(self):".into()));
        assert_eq!(made("shop/cart.py", "django-test").1, "from django.test import TestCase\n\nfrom shop import cart\n\n\nclass CartTest(TestCase):\n    def test_cart(self):");
        assert_eq!(made("my-script.py", "unittest").1, "import unittest\n\n\nclass MyScriptTest(unittest.TestCase):\n    def test_my_script(self):");
    }

    #[test]
    fn a_file_that_helps_the_tests_needs_none() {
        for rel in ["conftest.py", "tests/base.py", "shop/tests/factories.py", "shop/tests.py", "test_a.py"] { assert!((GROUP.test_path)(rel), "{rel}") }
        for rel in ["shop/cart.py", "shop/testing.py", "tests/data.json", "latest/cart.py"] { assert!(!(GROUP.test_path)(rel), "{rel}") }
    }

    #[test]
    fn the_installed_pytest_runs_the_test_that_was_made() {
        let Some(python) = std::env::var_os("LENZ_PYTHON_TESTS") else { return };
        for files in [&["shop/cart.py"][..], &["src/shop/cart.py", "tests/conftest.py"], &["shop/cart.py", "shop/tests/__init__.py", "shop/__init__.py"], &["my-script.py"], &["shop/cart.py", "tests/__init__.py", "tests/test_a.py"], &["shop/__init__.py"]] {
            let d = tempfile::tempdir().unwrap();
            for file in files { put(d.path(), file, "") }
            put(d.path(), "pytest.ini", "[pytest]\npythonpath = src\n");
            let listed: Vec<std::sync::Arc<str>> = files.iter().map(|f| (*f).into()).collect();
            let new = (GROUP.new_test.unwrap().file().unwrap().propose)(&Source { root: d.path(), rel: files[0], text: "", files: &listed, settings: &Settings::default() }).unwrap();
            put(d.path(), &new.path, &new.text);
            let out = std::process::Command::new(&python).args(["-m", "pytest", "-p", "no:cacheprovider", &new.path]).current_dir(d.path()).output().unwrap();
            assert!(out.status.success(), "{}: {}", new.path, String::from_utf8_lossy(&out.stdout));
        }
    }
}
