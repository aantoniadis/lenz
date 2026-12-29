//! Go's frameworks: a program (`go run`) and tests (`go test`), found from a module's `go.mod`.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use super::{Starts, Configuration, Debugger, Origin, Value, Way, built, debuggers::plain_names, environment::{Environment, Server, Takes}, frameworks::{CWD, ENV, Env, Field, Framework, Group, Icon, Input, Made, NAME, NewTests, OpenFile, Part, Place, Source, Tests, Tool, args}, normal, quote_arg};
use crate::{semantics::provider::{Settings, find_executable, path_in}, test_report::{GoTap, Tap}, test_scaffold::NewTest, test_run::{Build, Plan, Report, Selector, Target, regex_escape}};
use lenz_content::highlight::{Language, TestStyle, go_test_prefix};
use serde_json::json;

pub static GROUP: Group = Group {
    name: "Go",
    frameworks: &[&GO, &GO_TEST],
    manifests: &["go.mod"],
    file: |path| path.ends_with(".go"),
    test_path: |path| path.ends_with(TEST_FILE),
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Go).then_some(&GO_TEST),
    runner: None,
    new_test: Some(Made::File(&NEW_TESTS)),
    tool: Some(Tool { program: "go", provider: "gopls", own: None }),
    environment: Some(&ENVIRONMENT),
    debugger: Some(&DLV),
};

pub static ENVIRONMENT: Environment = Environment {
    row: "Go",
    key: "go",
    file: "a.go",
    programs: &["go"],
    version: &["version"],
    // The compiler of one Go does not work with the library of another.
    home: Some(("GOROOT", &["src/runtime"])),
    home_first: false,
    managed: &["MISE_GO_VERSION", "ASDF_GOLANG_VERSION"],
    of_project: None,
    installed: |look| [look.mise("go"), look.asdf("golang"), look.versions(look.home.join("sdk")), vec![look.system.join("usr/local/go")]].concat(),
    adds: |_, _, _| None,
    server: Some(Server { provider: "gopls", takes: Takes::Variables }),
};

static NEW_TESTS: NewTests = NewTests { named: |path| path.ends_with(TEST_FILE), refusal: "A Go test's name ends with _test.go", propose: new_test, placed: None };

/// A test function in a file beside the source, of the same package.
fn new_test(source: &Source) -> Option<NewTest> {
    let package = clause(source.text).package?;
    let stem = source.rel.strip_suffix(".go")?;
    let (folder, name) = stem.rsplit_once('/').unwrap_or(("", stem));
    // `Test_cart` runs too, but Go's own tools write `TestCart`.
    let words = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| {
        let mut letters = w.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    });
    let name = format!("Test{}", words.collect::<String>());
    // One name twice in a package does not compile. `TestMain` is what runs the others.
    let mut taken = vec!["TestMain".to_owned()];
    for file in source.files.iter().filter(|f| f.ends_with(TEST_FILE) && f.rsplit_once('/').map_or("", |(dir, _)| dir) == folder) {
        taken.extend(test_functions(&std::fs::read_to_string(source.root.join(&**file)).unwrap_or_default()).into_iter().map(|(name, _)| name));
    }
    let name = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name}{n}"))).find(|n| !taken.contains(n))?;
    let before = format!("package {package}\n\nimport \"testing\"\n\nfunc {name}(t *testing.T) {{\n\t");
    Some(NewTest { path: format!("{stem}{TEST_FILE}"), caret: before.len(), text: format!("{before}\n}}\n") })
}

/// Delve. It builds the program, starts it and waits for Lenz, which then attaches.
pub static DLV: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "go",
        begin: "attach",
        launch: |paths| {
            let mut args = json!({"mode": "remote", "hideSystemGoroutines": true});
            // The program knows its files by their real paths.
            if paths.opened != paths.real { args["substitutePath"] = json!([{"from": paths.opened.to_string_lossy(), "to": paths.real.to_string_lossy()}]) }
            args
        },
        // Lenz lists no running Go programs to attach to.
        attach: || json!({"mode": "remote"}),
        lingers: true,
        name: "Delve",
        update: "update it (go install github.com/go-delve/delve/cmd/dlv@latest)",
        threads: "it is running",
        terminal: false,
        no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    },
    languages: &[Language::Go],
    templates: &[],
    exceptions: Err("Go always stops at a panic that ends the program"),
    always: &["unrecovered-panic", "runtime-fatal-throw"],
    scripts: false,
    any_command: false,
    names: |line| plain_names(line, "//", "\"'`"),
    asked: |_| false,
    fence: "go",
    // Delve says it, or there is none (`~r0`, a result without a name).
    expression: |_, _| None,
    tidy: false,
    library,
    hint: " (`call f(x)` runs a function)",
    // A first build may take minutes.
    way: Way::Server { wait: Duration::from_secs(60 * 60), start: debug },
};

/// `plan`'s program or tests, built and run by Delve, which listens on `socket`.
fn debug(plan: Plan, _: &Path, socket: &Path, settings: &Settings) -> Result<Plan, String> {
    let build = plan.build.clone().ok_or("Delve debugs only Go programs and tests")?;
    let package = build.package.ok_or("Delve debugs the tests of one package: name it in the configuration")?;
    let program = delve(&plan.env, settings)?;
    let of = |option: &str, path: &Path| { let mut all = OsString::from(option); all.push(path); all };
    let mut args: Vec<OsString> = vec![if build.test { "test" } else { "debug" }.into(), package.into(), "--headless".into(), of("--listen=unix:", socket), of("--output=", &built(socket))];
    if !build.flags.is_empty() { args.push(format!("--build-flags={}", build.flags.iter().map(|f| quoted(f)).collect::<Vec<_>>().join(" ")).into()) }
    args.push("--".into());
    args.extend(build.args);
    Ok(Plan { program: program.into(), args, label: format!("Debug {}", plan.label), ..plan })
}

/// A module's own name (`chi` of `github.com/go-chi/chi/v5@v5.0.1`), or the package of the standard library.
fn library(path: &str) -> Option<String> {
    if let Some((module, _)) = path.rsplit_once("/pkg/mod/").and_then(|(_, rest)| rest.split_once('@')) && module != "golang.org/toolchain" {
        let version = |part: &&str| part.strip_prefix('v').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        return module.rsplit('/').find(|part| !version(part)).map(str::to_owned);
    }
    path.rsplit_once("/src/")?.1.rsplit_once('/').map(|(package, _)| package.to_owned())
}

/// `flag` as Delve splits its build flags: by spaces, but not inside `'…'`.
fn quoted(flag: &str) -> String {
    if !flag.is_empty() && !flag.contains(|c: char| c.is_whitespace() || c == '\'' || c == '\\') { return flag.to_owned() }
    format!("'{}'", flag.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The `dlv` that the settings name, else the one of `env`: on its `PATH`, or where `go install` puts it.
pub(super) fn delve(env: &[(OsString, OsString)], settings: &Settings) -> Result<PathBuf, String> {
    if let Some(own) = settings.providers.get("gopls").and_then(|p| p.debugger.as_ref()).filter(|dlv| dlv.is_file()) { return Ok(own.clone()) }
    let var = |name: &str| env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| std::env::var_os(name)).filter(|v| !v.is_empty());
    let paths = var("GOPATH").unwrap_or_default();
    let installed = var("GOBIN").map(PathBuf::from).into_iter()
        .chain(std::env::split_paths(&paths).filter(|p| p.is_absolute()).map(|p| p.join("bin")))
        .chain(var("HOME").map(|home| Path::new(&home).join("go/bin")));
    find_executable(Path::new("dlv"), var("PATH").as_deref()).or_else(|| installed.map(|dir| dir.join("dlv")).find(|dlv| dlv.is_file()))
        .ok_or_else(|| "Debugging Go needs Delve: run go install github.com/go-delve/delve/cmd/dlv@latest".into())
}

/// The `flags` that build the tests, and those that are `go test`'s own as the tests themselves take them.
fn test_flags(flags: &[String]) -> (Vec<String>, Vec<OsString>) {
    let (mut build, mut tests) = (Vec::new(), Vec::new());
    let mut rest = flags.iter();
    while let Some(flag) = rest.next() {
        let own = flag.trim_start_matches('-');
        let (name, given) = own.split_once('=').map_or((own, false), |(name, _)| (name, true));
        let valued = ["count", "cpu", "parallel", "run", "shuffle", "skip", "timeout"].contains(&name);
        if !flag.starts_with('-') || !valued && !["failfast", "fullpath", "short", "v"].contains(&name) { build.push(flag.clone()); continue }
        let value = if valued && !given { rest.next() } else { None };
        // Delve's run has its own `-v`, and the time a program is stopped would count.
        if name == "timeout" || name == "v" { continue }
        tests.push(format!("-test.{own}").into());
        tests.extend(value.map(Into::into));
    }
    (build, tests)
}

/// Arguments for the `go` command itself.
const BUILD_ARGS: Field = Field::new("build_args", "Go arguments", "-race -tags=integration", Input::Args, Part::How);

pub static GO: Framework = Framework {
    id: "go",
    label: "Go program",
    heading: "Go",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("package", "Package", "./cmd/api", Input::Choice { usual: &["."], more: |place| programs(&place.cwd) }, Part::What).needed("A Go program needs its package"), args("Program arguments"), ENV, BUILD_ARGS, CWD],
    line: |c| format!("go run{} {}", build_args(c), c.text("package").unwrap_or_default()),
    plan: |c, place| {
        let mut args: Vec<OsString> = vec!["run".into()];
        args.extend(c.list("build_args").iter().map(Into::into));
        args.push(c.text("package").unwrap_or_default().into());
        let build = Build { test: false, package: c.text("package").map(str::to_owned), flags: c.list("build_args").to_vec(), args: c.args.iter().map(OsString::from).collect() };
        Ok(placed(Plan { build: Some(build), ..place.starts(c, go(c, place)?.into(), args) }))
    },
    tests: None,
};

pub static GO_TEST: Framework = Framework {
    id: "go-test",
    label: "go test",
    heading: "go test",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("package", "Package", ALL, Input::Choice { usual: &[ALL, "."], more: |_| Vec::new() }, Part::What),
        Field::new("test", "Test name", "TestTotal, or a pattern as -run takes it", Input::Text, Part::What), args("Test arguments"), ENV, BUILD_ARGS, CWD],
    line: |c| {
        let test = c.text("test").map(|t| format!(" -run {}", quote_arg(t))).unwrap_or_default();
        format!("go test{}{test} {}{}", build_args(c), package(c), if c.args.is_empty() { "" } else { " -args" })
    },
    plan: |c, place| {
        let mut args: Vec<OsString> = vec!["test".into(), VERBOSE.into()];
        args.extend(c.list("build_args").iter().map(Into::into));
        let (flags, own) = test_flags(c.list("build_args"));
        let mut build = Build { test: true, package: Some(package(c).to_owned()).filter(|p| !p.contains("...")), flags, args: vec![TEST_VERBOSE.into()] };
        build.args.extend(own);
        if let Some(t) = c.text("test") {
            args.extend(["-run".into(), t.into()]);
            build.args.extend(["-test.run".into(), t.into()]);
        }
        args.push(package(c).into());
        // What follows goes to the tests, not to `go`.
        if !c.args.is_empty() { args.push("-args".into()) }
        build.args.extend(c.args.iter().map(OsString::from));
        Ok(placed(Plan { build: Some(build), start: Some(1), ..place.starts(c, go(c, place)?.into(), args) }))
    },
    tests: Some(&GO_TESTS),
};

/// `plan` with the real name of its folder in `PWD`. Go believes that one, and the shell Lenz was started from may name the
/// folder through a link: the program would know its files by other paths than the debugger is told.
fn placed(mut plan: Plan) -> Plan {
    if let Ok(real) = plan.cwd.canonicalize() { plan.env.push(("PWD".into(), real.into())) }
    plan
}

static GO_TESTS: Tests = Tests {
    file: |rel| rel.ends_with(TEST_FILE),
    // As `./...` does.
    left_out: |rel| rel.split('/').any(|part| part == "testdata" || part.starts_with(['_', '.'])),
    home: |file, stop| {
        let own = file.parent().unwrap_or(file);
        own.ancestors().take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| d.join("go.mod").is_file()).unwrap_or(own).to_path_buf()
    },
    select: |_, test| Some(Selector::Method(test.item.name.clone())),
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    covers: |c| {
        let package = package(c);
        let (path, inside) = package.strip_suffix("/...").map_or((package, false), |p| (p, true));
        // Any other is a package by its name, which may be anywhere.
        (path == "." || path == ".." || path.starts_with("./") || path.starts_with("../")).then(|| (path.to_owned(), inside, c.text("test").map(str::to_owned)))
    },
    within: |name, of| crate::test_results::within(name, of, &['/']),
    exact: true,
    report: |plan, report| {
        plan.tap = Some(Tap::Go(tap(plan, report)));
        Ok(())
    },
    starts: Some(Starts { row: "go test starts with", shown: |_, _| Some("go test".to_owned()), beside: false }),
};

/// How the text of `plan`'s run becomes its report.
fn tap(plan: &Plan, report: &Report) -> GoTap {
    let home = plan.cwd.ancestors().find(|d| d.join("go.mod").is_file()).unwrap_or(&plan.cwd);
    // The packages come last, before what goes to the tests.
    let own: Vec<_> = plan.args.iter().take_while(|a| *a != "-args").map(|a| a.to_string_lossy()).collect();
    let module = module(home).unwrap_or_default();
    let folder = |a: &str| {
        if a.ends_with("/...") { return None }
        if a == "." || a.starts_with("./") || a.starts_with("../") { return Some(normal(&plan.cwd.join(a))) }
        let rest = a.strip_prefix(&module).filter(|_| !module.is_empty())?;
        if rest.is_empty() { Some(normal(home)) } else { rest.strip_prefix('/').map(|rest| normal(&home.join(rest))) }
    };
    let package = match own.as_slice() { [.., before, last] if folder(before).is_none() => folder(last), _ => None };
    GoTap { file: report.file.clone(), cwd: plan.cwd.clone(), home: home.to_path_buf(), module, package }
}

const TEST_FILE: &str = "_test.go";

/// The command that runs `targets` from the folder `home` of their module: the tests chosen, one file's, or for several files
/// all of their packages', which Go runs whole.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let first = targets.first().ok_or("No tests to run")?;
    let relative = |file: &Path| file.strip_prefix(home).unwrap_or(file).to_string_lossy().into_owned();
    let names: Vec<&str> = targets.iter().filter_map(|t| match &t.selector { Some(Selector::Method(name)) => Some(name.as_str()), _ => None }).collect();
    let any = |names: &[&str]| format!("^({})$", names.iter().map(|n| regex_escape(n)).collect::<Vec<_>>().join("|"));
    let mut packages: Vec<String> = Vec::new();
    for t in targets {
        let package = match relative(t.file.parent().unwrap_or(&t.file)) { p if p.is_empty() => ".".to_owned(), p => format!("./{p}") };
        if !packages.contains(&package) { packages.push(package) }
    }
    let (run, what) = match (targets, names.as_slice()) {
        _ if targets.iter().any(|t| t.selector == Some(Selector::Package)) => (None, packages.join(" ")),
        // A subtest by the names it is inside of.
        ([_], [name]) => (Some(name.split('/').map(|part| format!("^{}$", regex_escape(part))).collect::<Vec<_>>().join("/")), (*name).to_owned()),
        ([file], []) => {
            let text = std::fs::read_to_string(&file.file).map_err(|e| format!("{}: {e}", relative(&file.file)))?;
            let tests = test_functions(&text);
            if tests.is_empty() { return Err("No tests in this file".into()) }
            (Some(any(&tests.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>())), relative(&file.file))
        }
        (_, []) => (None, format!("{} files", targets.len())),
        // `-run` takes one pattern for every level, so several run with the whole tests they are in.
        (_, names) => {
            let mut outer: Vec<&str> = Vec::new();
            for name in names.iter().filter_map(|n| n.split('/').next()) { if !outer.contains(&name) { outer.push(name) } }
            (Some(any(&outer)), format!("{} tests", names.len()))
        }
    };
    // A test run by its button runs, though nothing changed since the last time.
    let mut args: Vec<OsString> = vec!["test".into(), VERBOSE.into(), "-count=1".into()];
    let mut build = Build { test: true, package: packages.first().filter(|_| packages.len() == 1).cloned(), flags: Vec::new(), args: vec![TEST_VERBOSE.into(), "-test.count=1".into()] };
    if let Some(run) = run {
        args.extend(["-run".into(), run.clone().into()]);
        build.args.extend(["-test.run".into(), run.into()]);
    }
    args.extend(packages.into_iter().map(OsString::from));
    let label = format!("{}: {what}", first.framework.label);
    Ok(placed(Plan { cwd: home.to_path_buf(), program: on_path(path_in(&env.vars))?.into(), args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label, from: GROUP.from(env), tap: None, build: Some(build), start: Some(1), own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None }))
}

/// Whether Go builds the file at `path` on this machine, by the system and the processor its name ends with
/// (`path_linux_arm64_test.go`).
// shortcut: its `//go:build` line is not read; read it when two files whose names say nothing define one test.
pub(crate) fn for_this_machine(path: &Path) -> bool {
    const SYSTEMS: &[&str] = &["aix", "android", "darwin", "dragonfly", "freebsd", "illumos", "ios", "js", "linux", "netbsd", "openbsd", "plan9", "solaris", "wasip1", "windows"];
    const PROCESSORS: &[&str] = &["386", "amd64", "arm", "arm64", "loong64", "mips", "mips64", "mips64le", "mipsle", "ppc64", "ppc64le", "riscv64", "s390x", "wasm"];
    let system = match std::env::consts::OS { "macos" => "darwin", other => other };
    let processor = match std::env::consts::ARCH { "x86_64" => "amd64", "aarch64" => "arm64", "x86" => "386", other => other };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut ends = name.strip_suffix(TEST_FILE).unwrap_or_default().split('_').skip(1).collect::<Vec<_>>().into_iter().rev().peekable();
    if let Some(named) = ends.next_if(|e| PROCESSORS.contains(e)) && named != processor { return false }
    ends.next_if(|e| SYSTEMS.contains(e)).is_none_or(|named| named == system)
}

/// The names of the functions of a test file's `text` that `go test` runs, each with its line (from 1), as they begin a line:
/// what is asked of files that are not open, so without a parse.
pub(crate) fn test_functions(text: &str) -> Vec<(String, u32)> {
    text.lines().zip(1..).filter_map(|(line, number)| {
        let (name, _) = line.strip_prefix("func ")?.split_once('(')?;
        let name = name.trim();
        go_test_prefix(name).filter(|_| name.chars().all(|c| c.is_alphanumeric() || c == '_'))?;
        Some((name.to_owned(), number))
    }).collect()
}

/// Every package of the module.
const ALL: &str = "./...";
/// Says each test's result, with a mark before the lines that are Go's own.
const VERBOSE: &str = "-v=test2json";
const TEST_VERBOSE: &str = "-test.v=test2json";

/// The package a `go test` configuration names: all of them when none.
fn package(c: &Configuration) -> &str {
    c.text("package").unwrap_or(ALL)
}

fn build_args(c: &Configuration) -> String {
    c.list("build_args").iter().map(|a| format!(" {}", quote_arg(a))).collect()
}

/// The `go` on the `PATH` that `c` runs with.
fn go(c: &Configuration, place: &Place) -> Result<PathBuf, String> {
    on_path(path_in(&c.env).or_else(|| path_in(&place.env.vars)))
}

/// The `go` on `path`, or on Lenz's own when it is `None`.
fn on_path(path: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    find_executable(Path::new("go"), path).ok_or_else(|| "Go is not on PATH. Install it, or set PATH in the environment of providers.gopls".to_owned())
}

/// What a module offers: the program beside its `go.mod`, those in its `cmd` folder, and all its tests.
fn offers(dir: &Path, _: &Path, _: &Settings) -> Vec<Configuration> {
    if !dir.join("go.mod").is_file() { return Vec::new() }
    let found = |name: &str, kind, package: &str| Configuration { origin: Origin::Detected, ..Configuration::new(name, kind).with("package", Value::Text(package.to_owned())) };
    let mut list = Vec::new();
    if dir.join("main.go").is_file() {
        let name = dir.file_name().map_or_else(|| "main".into(), |n| n.to_string_lossy());
        list.push(found(&name, &GO, "."));
    }
    list.extend(programs(dir).iter().map(|p| found(p.trim_start_matches("./cmd/"), &GO, p)));
    list.push(found("go test", &GO_TEST, ALL));
    list
}

/// The packages in `dir`'s `cmd` folder that hold a `main.go`.
fn programs(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("cmd")).into_iter().flatten().flatten()
        .filter(|e| e.path().join("main.go").is_file())
        .filter_map(|e| Some(format!("./cmd/{}", e.file_name().to_str()?))).collect();
    names.sort();
    names
}

/// A program's file runs its whole package, since it may need the others in its folder. One left out of the builds, or in no
/// module, runs alone.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    if !file.path.ends_with(".go") { return None }
    if file.path.ends_with("_test.go") { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    let clause = clause(file.text);
    if clause.package != Some("main") { return Some(Err("Only a Go file of package main can be run")) }
    let package = match file.path.rsplit_once('/') {
        _ if clause.ignored || !file.manifest => format!("./{}", file.path),
        Some((dir, _)) => format!("./{dir}"),
        None => ".".to_owned(),
    };
    Some(Ok(Configuration::new("", &GO).with("package", Value::Text(package))))
}

/// How a Go file begins.
struct Clause<'a> {
    /// The name in its `package` clause.
    package: Option<&'a str>,
    /// It says `//go:build ignore`, as a program run by hand does.
    ignored: bool,
}

/// `text`'s package clause, after the comments that may stand before it.
fn clause(text: &str) -> Clause<'_> {
    let mut rest = text.trim_start_matches('\u{feff}');
    let mut ignored = false;
    loop {
        rest = rest.trim_start();
        if let Some(comment) = rest.strip_prefix("//") {
            let (line, after) = comment.split_once('\n').unwrap_or((comment, ""));
            ignored |= line.trim_end() == "go:build ignore";
            rest = after;
        } else if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
        } else { break }
    }
    let name = rest.strip_prefix("package").filter(|r| r.starts_with(char::is_whitespace)).map(str::trim_start);
    let package = name.map(|n| n.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or_default()).filter(|n| !n.is_empty());
    Clause { package, ignored }
}

/// The module path the `go.mod` in `home` gives: what its packages' names begin with.
pub(crate) fn module(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(home.join("go.mod")).ok()?;
    let mut lines = text.lines().map(|l| l.split_once("//").map_or(l, |(l, _)| l).trim());
    let own = lines.find_map(|l| l.strip_prefix("module").filter(|r| r.starts_with([' ', '\t', '(', '"'])))?.trim();
    let name = if own == "(" { lines.find(|l| !l.is_empty())? } else { own };
    Some(name.trim_matches(['"', '`']).to_owned()).filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{debuggers::under_server, Configuration, find, open_file, parse, plan};
    use std::{ffi::OsString, sync::Arc};

    fn put(root: &Path, file: &str, text: &str) {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn strings(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    /// The environment whose `PATH` holds a stand-in `go`.
    fn with_go(root: &Path) -> Env {
        put(root, "tools/bin/go", "#!/bin/sh\n");
        path(root.join("tools/bin"))
    }

    /// The environment with this `PATH`.
    fn path(dir: PathBuf) -> Env {
        Env { vars: vec![("PATH".into(), dir.to_string_lossy().into_owned())], own: None, ..Env::default() }
    }

    fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, Option<String>)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.text("package").map(str::to_owned))).collect()
    }

    fn shown(list: &[(&str, Option<&str>, &str)]) -> Vec<(String, Option<String>, Option<String>)> {
        list.iter().map(|(n, d, p)| ((*n).to_owned(), d.map(str::to_owned), Some((*p).to_owned()))).collect()
    }

    #[test]
    fn a_go_module_offers_its_programs_and_its_tests() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("shop");
        for (file, text) in [("go.mod", "module example.com/shop\n"), ("main.go", "package main\n"), ("cmd/worker/main.go", "package main\n"), ("cmd/api/main.go", "package main\n"), ("cmd/lib/lib.go", "package lib\n")] { put(&root, file, text) }
        assert_eq!(found(&root, &["go.mod", "main.go"]), shown(&[("shop", None, "."), ("api", None, "./cmd/api"), ("worker", None, "./cmd/worker"), ("go test", None, "./...")]));
        assert_eq!(find(&root, [], &Settings::default()).configurations.iter().map(|c| c.kind.id).collect::<Vec<_>>(), ["go", "go", "go", "go-test"]);
        // Without a program there are its tests; without a module, nothing.
        put(d.path(), "lib/go.mod", "module x\n");
        assert_eq!(found(&d.path().join("lib"), &[]), shown(&[("go test", None, "./...")]));
        assert_eq!(found(d.path(), &["main.go"]), []);
    }

    #[test]
    fn a_module_in_a_subfolder_is_named_by_it() {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("api/go.mod", "module x\n"), ("api/main.go", "package main\n"), ("api/cmd/seed/main.go", "package main\n")] { put(d.path(), file, text) }
        let own = shown(&[("api", Some("api"), "."), ("api: seed", Some("api"), "./cmd/seed"), ("api: go test", Some("api"), "./...")]);
        assert_eq!(found(d.path(), &["api/go.mod"]), own);
        // Its folder's name alone is taken by the opened folder's own program.
        for (file, text) in [("go.mod", "module y\n"), ("cmd/api/main.go", "package main\n")] { put(d.path(), file, text) }
        let names: Vec<String> = found(d.path(), &["go.mod", "api/go.mod"]).into_iter().map(|(n, ..)| n).collect();
        assert_eq!(names, ["api", "go test", "api: api", "api: seed", "api: go test"]);
    }

    #[test]
    fn go_modules_kept_as_test_data_are_not_projects() {
        let d = tempfile::tempdir().unwrap();
        let mut files: Vec<String> = (0..30).map(|i| format!("testdata/mod{i}/go.mod")).collect();
        files.push("services/deep/api/go.mod".into());
        for f in &files { put(d.path(), f, "module x\n") }
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        assert_eq!(found(d.path(), &files), shown(&[("services/deep/api: go test", Some("services/deep/api"), "./...")]));
    }

    #[test]
    fn go_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        let env = with_go(d.path());
        std::fs::create_dir_all(d.path().join("api")).unwrap();
        let entry = "name = \"x\"\ncwd = \"api\"\nargs = [\"--port\", \"80 80\"]\nenv = { A = \"b\" }\nbuild_args = [\"-race\", \"-tags=e2e\"]\n";
        let run = parse(&format!("[[configuration]]\nkind = \"go\"\npackage = \"./cmd/api\"\n{entry}")).unwrap().configurations.remove(0);
        let p = plan(&run, d.path(), &env, Path::new("")).unwrap();
        assert_eq!((p.program.clone(), p.cwd.clone()), (d.path().join("tools/bin/go").into(), d.path().join("api")));
        assert_eq!(strings(&p.args), ["run", "-race", "-tags=e2e", "./cmd/api", "--port", "80 80"]);
        assert!(p.env.contains(&("A".into(), "b".into())));
        assert_eq!(p.from, Some(format!("Go from providers.gopls: {}", d.path().join("tools/bin/go").display())));
        assert_eq!(run.detail(), "go run -race -tags=e2e ./cmd/api --port '80 80'");
        let test = parse(&format!("[[configuration]]\nkind = \"go-test\"\npackage = \"./store\"\ntest = \"TestTotal|TestTax\"\n{entry}")).unwrap().configurations.remove(0);
        assert_eq!(strings(&plan(&test, d.path(), &env, Path::new("")).unwrap().args), ["test", "-v=test2json", "-race", "-tags=e2e", "-run", "TestTotal|TestTax", "./store", "-args", "--port", "80 80"]);
        assert_eq!(test.detail(), "go test -race -tags=e2e -run 'TestTotal|TestTax' ./store -args --port '80 80'");
        let all = Configuration::new("all", &GO_TEST);
        assert_eq!((strings(&plan(&all, d.path(), &env, Path::new("")).unwrap().args), all.detail()), (vec!["test".to_owned(), "-v=test2json".into(), "./...".into()], "go test ./...".to_owned()));
        assert_eq!(parse("[[configuration]]\nname = \"x\"\nkind = \"go\"\n").unwrap().broken.remove(0).why, "A Go program needs its package");
        // Its own PATH finds it first.
        put(d.path(), "own/go", "#!/bin/sh\n");
        let own = Configuration { env: vec![("PATH".into(), d.path().join("own").to_string_lossy().into_owned())], ..all.clone() };
        let p = plan(&own, d.path(), &env, Path::new("")).unwrap();
        assert_eq!((p.program, p.from), (d.path().join("own/go").into(), None));
        let none = path(d.path().join("none"));
        assert_eq!(plan(&all, d.path(), &none, Path::new("")).unwrap_err(), "Go is not on PATH. Install it, or set PATH in the environment of providers.gopls");
    }

    #[test]
    fn run_current_file_runs_a_go_files_package() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "api/go.mod", "module x\n");
        let of = |file: &str, text: &str| open_file(d.path(), &d.path().join(file), text).map(|c| (c.name.clone(), c.cwd.clone(), c.text("package").unwrap().to_owned()));
        let main = "// Copyright\n/* package store */\n\npackage main // the program\n\nfunc main() {}\n";
        assert_eq!(of("api/cmd/seed/seed.go", main), Ok(("Go: api/cmd/seed/seed.go".into(), Some("api".into()), "./cmd/seed".into())));
        assert_eq!(of("api/main.go", main), Ok(("Go: api/main.go".into(), Some("api".into()), ".".into())));
        // Alone where its folder is no program of the module.
        assert_eq!(of("api/tools/gen.go", "//go:build ignore\n\npackage main\n").unwrap().2, "./tools/gen.go");
        assert_eq!(of("scripts/x.go", main), Ok(("Go: scripts/x.go".into(), None, "./scripts/x.go".into())));
        let not_main = Err("Only a Go file of package main can be run");
        for text in ["package store\n", "/* package main */ package store\n", "// package main\npackage store\n", "", "package mainly\n"] { assert_eq!(of("api/store/cart.go", text), not_main, "{text:?}") }
        assert_eq!(of("api/cmd/seed/seed_test.go", main), Err("This file holds tests: Run Tests in File runs them"));
        assert_eq!(of("notes.txt", main), Err("Lenz cannot run this kind of file yet"));
    }

    #[test]
    fn a_go_files_test_functions_are_read_by_their_lines() {
        let text = "package x\r\n\nfunc TestA(t *testing.T) {\n\tfunc TestInner(t *testing.T) {}\n}\n// func TestOff(t *testing.T) {}\nfunc TestMain(m *testing.M) {}\nfunc Testify(t *testing.T) {}\nfunc FuzzB(f *testing.F) {}\nfunc ExampleC() {}\nfunc BenchmarkD(b *testing.B) {}\nfunc TestE[T any](x T) {}\nfunc TestÉ (t *testing.T) {}";
        assert_eq!(test_functions(text), [("TestA".to_owned(), 3), ("FuzzB".into(), 9), ("ExampleC".into(), 10), ("TestÉ".into(), 13)]);
    }

    #[cfg(unix)]
    #[test]
    fn go_is_told_its_folder_by_its_real_name() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().canonicalize().unwrap().join("real");
        let link = real.with_file_name("link");
        put(&real, "go.mod", "module example.com/x\n");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut env = with_go(d.path());
        // The shell Lenz was started from stood in the link.
        env.vars.push(("PWD".into(), link.to_string_lossy().into_owned()));
        let tests = [Target { file: link.join("a_test.go"), line: None, framework: &GO_TEST, selector: Some(Selector::Package), lines: Vec::new() }];
        for root in [&real, &link] {
            let program = Configuration::new("x", &GO).with("package", Value::Text(".".into()));
            for plan in [plan(&program, root, &env, Path::new("")), plan(&Configuration::new("x", &GO_TEST), root, &env, Path::new("")), (GO_TESTS.plan)(&tests, root, &env)].map(Result::unwrap) {
                let said = |plan: &Plan| plan.env.iter().rev().find(|(k, _)| k == "PWD").map(|(_, v)| PathBuf::from(v));
                assert_eq!((plan.cwd.as_path(), said(&plan)), (root.as_path(), Some(real.clone())));
            }
        }
    }

    #[test]
    fn a_result_alone_says_what_runs_it_again() {
        assert_eq!((GO_TESTS.named)("TestTotal/case_1"), Some(Selector::Method("TestTotal/case_1".into())));
        let failed = |file: &str, name: &str| Target { file: PathBuf::from(file), line: Some(1), framework: &GO_TEST, selector: (GO_TESTS.named)(name), lines: Vec::new() };
        let d = tempfile::tempdir().unwrap();
        let env = with_go(d.path());
        let run = |targets: &[Target]| strings(&(GO_TESTS.plan)(targets, Path::new("/m"), &env).unwrap().args);
        let several = [failed("/m/store/cart_test.go", "TestTotal/a"), failed("/m/store/cart_test.go", "TestTotal/b"), failed("/m/tax/tax_test.go", "TestRate")];
        assert_eq!(run(&several), ["test", "-v=test2json", "-count=1", "-run", "^(TestTotal|TestRate)$", "./store", "./tax"]);
        assert_eq!(run(&several[..1]), ["test", "-v=test2json", "-count=1", "-run", "^TestTotal$/^a$", "./store"]);
        assert_eq!(run(&[failed("/m/x_test.go", "TestA/b/c")]).last().map(String::as_str), Some("."));
        // What kept a package from running at all: every test of it, and so of the others' packages.
        let package = |file: &str| Target { selector: Some(Selector::Package), ..failed(file, "") };
        assert_eq!(run(&[package("/m/store/cart.go")]), ["test", "-v=test2json", "-count=1", "./store"]);
        assert_eq!((GO_TESTS.plan)(&[package("/m/store/cart.go")], Path::new("/m"), &env).unwrap().label, "go test: ./store");
        assert_eq!(run(&[several[0].clone(), package("/m/tax/tax.go")]), ["test", "-v=test2json", "-count=1", "./store", "./tax"]);
    }

    #[test]
    fn a_runs_own_text_is_its_report() {
        let d = tempfile::tempdir().unwrap();
        let env = with_go(d.path());
        put(d.path(), "api/go.mod", "module example.com/api // the shop\n");
        std::fs::create_dir_all(d.path().join("api/store")).unwrap();
        let of = |cwd: &str, package: &str, more: &str| {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"go-test\"\ncwd = \"{cwd}\"\npackage = \"{package}\"\n{more}")).unwrap().configurations.remove(0);
            let mut p = plan(&c, d.path(), &env, Path::new("")).unwrap();
            let before = p.clone();
            (GO_TESTS.report)(&mut p, &Report { cache: d.path().join("cache"), file: "/run/report.jsonl".into() }).unwrap();
            let Some(Tap::Go(tap)) = p.tap.take() else { panic!() };
            assert_eq!(p, before, "the command stays as it is");
            assert_eq!((tap.file, tap.cwd, tap.home, tap.module.as_str()), (PathBuf::from("/run/report.jsonl"), d.path().join(cwd), d.path().join("api"), "example.com/api"));
            tap.package.map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(of("api", "./store", ""), Some("api/store".into()));
        assert_eq!(of("api", "./store/", "test = \"TestA\"\nargs = [\"./x\"]\nbuild_args = [\"-tags\", \"x\"]\n"), Some("api/store".into()));
        assert_eq!(of("api/store", ".", ""), Some("api/store".into()));
        // Delve does not print the package's name, so one named by its whole path has its folder too.
        assert_eq!((of("api", "example.com/api/store", ""), of("api", "example.com/api", "")), (Some("api/store".into()), Some("api".into())));
        for package in ["./...", "./store/...", "example.com/apis", "fmt"] { assert_eq!(of("api", package, ""), None, "{package}: its results wait for the package's name") }
        assert!(!d.path().join("cache").exists(), "nothing of Ruby's is needed");
        let mut two = (GO_TESTS.plan)(&["a", "b"].map(|p| Target::whole(d.path().join(format!("api/{p}/x_test.go")), &GO_TEST)), &d.path().join("api"), &env).unwrap();
        (GO_TESTS.report)(&mut two, &Report { cache: "/c".into(), file: "/r".into() }).unwrap();
        assert!(matches!(two.tap, Some(Tap::Go(GoTap { package: None, .. }))));
    }

    #[test]
    fn a_modules_name_is_read_from_its_file() {
        let d = tempfile::tempdir().unwrap();
        for (text, name) in [("// x\n\nmodule example.com/shop // the shop\n\ngo 1.26\n", Some("example.com/shop")), ("module \"example.com/a b\"\n", Some("example.com/a b")), ("module (\n\texample.com/c\n)\n", Some("example.com/c")), ("go 1.26\n", None)] {
            put(d.path(), "go.mod", text);
            assert_eq!(module(d.path()).as_deref(), name, "{text}");
        }
        assert_eq!(module(&d.path().join("none")), None);
    }

    fn made(root: &Path, rel: &str, text: &str, files: &[&str]) -> Option<NewTest> {
        let files: Vec<Arc<str>> = files.iter().map(|f| (*f).into()).collect();
        (NEW_TESTS.propose)(&Source { root, rel, text, files: &files, settings: &Settings::default() })
    }

    #[test]
    fn a_name_the_package_already_has_gets_a_number() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "store/store_test.go", "package store\n\nfunc TestCart(t *testing.T) {}\n");
        put(d.path(), "store/more_test.go", "package store_test\n\nfunc TestCart2(t *testing.T) {}\n");
        put(d.path(), "store/sub/x_test.go", "package sub\n\nfunc TestCart3(t *testing.T) {}\n");
        let files = ["store/cart.go", "store/more_test.go", "store/store_test.go", "store/sub/x_test.go", "store/gone_test.go"];
        let test = made(d.path(), "store/cart.go", "package store\n", &files).unwrap();
        assert!(test.text.contains("\nfunc TestCart3(t *testing.T) {\n"), "{}", test.text);
        // `TestMain` is Go's own.
        let names = [("main.go", "TestMain2"), ("my-2nd.pb.go", "TestMy2ndPb"), ("x/日本.go", "Test日本"), ("x/a_linux.go", "TestALinux")];
        for (rel, name) in names {
            let test = made(d.path(), rel, "package main\n", &[]).unwrap();
            assert_eq!((test.path, test.text.lines().nth(4).unwrap()), (rel.replace(".go", "_test.go"), format!("func {name}(t *testing.T) {{").as_str()));
        }
        assert_eq!(made(d.path(), "a.go", "// package main\n", &[]), None);
    }

    /// `LENZ_GO_TESTS=1` with `go` on `PATH`.
    #[test]
    fn a_test_made_for_a_go_file_runs() {
        if std::env::var_os("LENZ_GO_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("go.mod", "module m\n\ngo 1.21\n"), ("main.go", "package main\n\nfunc main() {}\n"), ("store/http_client.go", "package store\n")] {
            put(d.path(), file, text);
            let Some(test) = made(d.path(), file, text, &[]) else { continue };
            put(d.path(), &test.path, &test.text);
        }
        let run = std::process::Command::new("go").args(["test", "-v", "./..."]).current_dir(d.path()).output().unwrap();
        let text = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && text.contains("--- PASS: TestMain2") && text.contains("--- PASS: TestHttpClient"), "{text}");
    }

    #[test]
    fn delve_of_the_settings_comes_first() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "bin/dlv", "#!/bin/sh\n");
        put(d.path(), "servers/delve/1.28.0/dlv", "#!/bin/sh\n");
        let own = d.path().join("servers/delve/1.28.0/dlv");
        let mut settings = crate::semantics::provider::Settings::default();
        settings.providers.entry("gopls".into()).or_default().debugger = Some(own.clone());
        let env = vec![("PATH".into(), d.path().join("bin").into())];
        let Way::Server { start, .. } = DLV.way else { panic!() };
        let program = |settings: &_| {
            let c = Configuration::new("Api", &GO).with("package", Value::Text(".".into()));
            let made = plan(&c, d.path(), &with_go(d.path()), Path::new("")).unwrap();
            start(Plan { env: env.clone(), ..made }, d.path(), Path::new("/run/1.sock"), settings).unwrap().program
        };
        assert_eq!(program(&settings), own.as_os_str());
        // Gone, or never set: the one on PATH.
        std::fs::remove_file(&own).unwrap();
        assert_eq!(program(&settings), d.path().join("bin/dlv").as_os_str());
        assert_eq!(program(&Default::default()), d.path().join("bin/dlv").as_os_str());
    }

    #[test]
    fn go_is_debugged_under_delve() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "go.mod", "module m\n");
        put(root, "store/cart_test.go", "package store\n\nfunc TestTotal(t *testing.T) {}\n");
        put(root, "none/x", "");
        let none = root.join("none").to_string_lossy().into_owned();
        let mut env = with_go(root);
        let socket = Path::new("/run/1.sock");
        let under = |c: &Configuration, env: &Env| under_server(&DLV, plan(c, root, env, Path::new("")).unwrap(), root, socket);
        let list = |v: &[&str]| Value::List(v.iter().map(|a| (*a).to_owned()).collect());
        let flags = ["-ldflags", "-X main.v=it's 1"];
        let api = Configuration { args: vec!["-p".into(), "80".into()], ..Configuration::new("Api", &GO).with("package", Value::Text("./cmd/api".into())).with("build_args", list(&flags)) };
        env.vars.extend(["GOBIN", "GOPATH", "HOME"].map(|name| (name.to_owned(), none.clone())));
        assert_eq!(under(&api, &env).unwrap_err(), "Debugging Go needs Delve: run go install github.com/go-delve/delve/cmd/dlv@latest");
        put(root, "gopath/bin/dlv", "#!/bin/sh\n");
        env.vars.push(("GOPATH".into(), format!("{none}:{}", root.join("gopath").display())));

        let plan = under(&api, &env).unwrap();
        assert_eq!((plan.program.as_os_str(), plan.label.as_str(), plan.cwd.as_path()), (root.join("gopath/bin/dlv").as_os_str(), "Debug Api", root));
        assert_eq!(strings(&plan.args), ["debug", "./cmd/api", "--headless", "--listen=unix:/run/1.sock", "--output=/run/1.sock.bin", "--build-flags=-ldflags '-X main.v=it\\'s 1'", "--", "-p", "80"]);

        // `go test`'s own flags go to the tests; time spent stopped would count for -timeout.
        let tests = Configuration { args: vec!["-update".into()], ..Configuration::new("Store", &GO_TEST).with("package", Value::Text("./store".into())).with("test", Value::Text("TestTotal".into()))
            .with("build_args", list(&["-race", "-short", "-timeout", "30s", "-tags=x", "-count=2", "-skip", "Slow"])) };
        let plan = under(&tests, &env).unwrap();
        assert_eq!(strings(&plan.args), ["test", "./store", "--headless", "--listen=unix:/run/1.sock", "--output=/run/1.sock.bin", "--build-flags=-race -tags=x", "--",
            "-test.v=test2json", "-test.short", "-test.count=2", "-test.skip", "Slow", "-test.run", "TestTotal", "-update"]);
        assert_eq!(under(&Configuration::new("All", &GO_TEST), &env).unwrap_err(), "Delve debugs the tests of one package: name it in the configuration");

        let target = |file: &str, selector| Target { file: root.join(file), line: Some(3), framework: &GO_TEST, selector, lines: Vec::new() };
        let caret = test_plan(&[target("store/cart_test.go", Some(Selector::Method("TestTotal/two_prices".into())))], root, &env).unwrap();
        let plan = under_server(&DLV, caret, root, socket).unwrap();
        assert_eq!(strings(&plan.args)[5..], ["--", "-test.v=test2json", "-test.count=1", "-test.run", "^TestTotal$/^two_prices$"]);
        let two = test_plan(&[target("store/cart_test.go", None), target("tax/tax_test.go", None)], root, &env).unwrap();
        assert!(under_server(&DLV, two, root, socket).is_err());
    }

    #[test]
    fn a_go_lines_names_are_found() {
        let names = |line| (DLV.names)(line).into_iter().map(|(at, name)| { assert_eq!(&line[at], name); name }).collect::<Vec<_>>();
        assert_eq!(names("total += price(v.name, \"total\", 'x') // sum"), ["total", "price", "v"]);
        assert_eq!(names("s := `a\\` + \"é \\\" b\" + été[i2]"), ["s", "été", "i2"], "a raw string has no escapes");
        assert!(!["total", "@total"].into_iter().any(DLV.asked));
    }

    #[test]
    fn go_frames_say_their_library() {
        let library = |path| (DLV.library)(path);
        for (path, name) in [
            ("/home/me/go/pkg/mod/github.com/go-chi/chi/v5@v5.0.1/mux.go", Some("chi")),
            ("/home/me/go/pkg/mod/gopkg.in/yaml.v3@v3.0.1/decode.go", Some("yaml.v3")),
            ("/usr/lib/go/src/net/http/server.go", Some("net/http")),
            ("/home/me/go/pkg/mod/golang.org/toolchain@v0.0.1-go1.27.3.linux-amd64/src/runtime/proc.go", Some("runtime")),
            ("/tmp/other/main.go", None),
        ] { assert_eq!(library(path).as_deref(), name, "{path}") }
    }
}
