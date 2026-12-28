//! Shell scripts, and their tests with Bats. They run and are not debugged. A project has no file that says it is one of these,
//! so no script is offered: Run Current File runs the open one, in the environment of the project's own language.

use std::{ffi::OsString, io::Read, path::{Path, PathBuf}};

use super::{Configuration, Env, NewTests, Tests, Value, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Kind, Made, NAME, OpenFile, Part, Source, args}, quote_arg};
use crate::{semantics::provider::{find_executable, path_in}, semantics::shell::{Shell, shebang}, test_report::{BATS as REPORTER, install}, test_run::{Plan, Report, Selector, Target}, test_scaffold::NewTest};
use lenz_content::highlight::TestStyle;

pub static GROUP: Group = Group {
    name: "Shell",
    frameworks: &[&SHELL, &BATS],
    manifests: &[],
    file: |path| ending(path).is_some(),
    test_path: |path| path.ends_with(TEST_FILE),
    offers: |_, _, _| Vec::new(),
    open_file,
    test: |style, _| (style == TestStyle::Bats).then_some(&BATS),
    runner: None,
    new_test: Some(Made::File(&NEW_TESTS)),
    tool: None,
    environment: None,
    debugger: None,
};

/// Why Debug does not start one.
pub(super) const NO_DEBUGGER: &str = "Lenz runs shell scripts, and does not debug them";

const TEST_FILE: &str = ".bats";

/// The shell that a script's name says, where it has no `#!` line.
fn ending(path: &str) -> Option<&'static str> {
    Some(match path.rsplit('/').next()?.rsplit_once('.')?.1 { "sh" | "bash" | "bats" => "bash", "zsh" => "zsh", "ksh" => "ksh", _ => return None })
}

const SCRIPT: Field = Field::new("script", "Script", "bin/deploy.sh", Input::Path, Part::What).needed("It needs a script");
const INTERPRETER: Field = Field::new("shell", "Shell", "what the script's #! line says, else bash", Input::Choice { usual: &["bash", "sh", "zsh", "dash", "ksh"], more: |_| Vec::new() }, Part::How);
const SHELL_ARGS: Field = Field::new("shell_args", "Shell options", "-eu -x", Input::Args, Part::How);

pub static SHELL: Framework = Framework {
    id: "shell",
    label: "Shell script",
    heading: "Shell script",
    icon: Icon::Terminal,
    fields: &[NAME, SCRIPT, args("Arguments"), ENV, INTERPRETER, SHELL_ARGS, CWD],
    line: |c| c.text("shell").into_iter().chain(c.list("shell_args").iter().map(String::as_str)).chain(c.text("script")).map(quote_arg).collect::<Vec<_>>().join(" "),
    plan: |c, place| {
        let script = c.text("script").unwrap_or_default();
        let file = place.file(script);
        if !file.is_file() { return Err(format!("“{}”: {script} does not exist", c.name)) }
        let said = if c.text("shell").is_some() { None } else { first_line(&file) };
        let (program, option) = said.unwrap_or_else(|| (c.text("shell").or_else(|| ending(script)).unwrap_or("bash").to_owned(), None));
        if Path::new(&program).is_absolute() && !Path::new(&program).is_file() { return Err(format!("“{}”: there is no {program}, which the script's #! line names. Choose a Shell in the configuration", c.name)) }
        let own: Vec<OsString> = option.into_iter().chain(c.list("shell_args").iter().cloned()).map(OsString::from).collect();
        // A name that begins with a dash would be an option.
        let script = if script.starts_with('-') { format!("./{script}") } else { script.to_owned() };
        Ok(Plan { own: own.len(), ..place.starts(c, program.into(), own.into_iter().chain([script.into()]).collect()) })
    },
    tests: None,
};

/// What `file`'s `#!` line has the system start: a program, and all that follows it as one argument.
fn first_line(file: &Path) -> Option<(String, Option<String>)> {
    let mut start = Vec::new();
    std::fs::File::open(file).ok()?.take(1 << 10).read_to_end(&mut start).ok()?;
    interpreter(&String::from_utf8_lossy(&start))
}

fn interpreter(text: &str) -> Option<(String, Option<String>)> {
    let line = text.lines().next()?.strip_prefix("#!")?.trim();
    let (program, rest) = line.split_once([' ', '\t']).unwrap_or((line, ""));
    (!program.is_empty()).then(|| (program.to_owned(), Some(rest.trim().to_owned()).filter(|r| !r.is_empty())))
}

fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    let name = shebang(file.text.lines().next().unwrap_or_default()).map(|(_, program)| program);
    if file.path.ends_with(TEST_FILE) || name.as_deref() == Some("bats") { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    // What the `#!` line says counts more than the file's ending.
    let shell = name.map_or_else(|| ending(file.path).is_some(), |n| Shell::named(&n).is_some());
    shell.then(|| Ok(Configuration::new(SHELL.label, &SHELL).with("script", Value::Text(file.path.to_owned()))))
}

pub static BATS: Framework = Framework {
    id: "bats",
    label: "Bats",
    heading: "Bats",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("path", "Test file or folder", "test", Input::Path, Part::What).needed("It needs a test file or folder"), Field::new("test", "Test name", "adds two prices (every test when empty)", Input::Text, Part::What),
        args("Bats arguments"), ENV, CWD],
    line: |c| ["bats".to_owned()].into_iter().chain(chosen(c.text("test").into_iter(), std::iter::empty())).chain(c.text("path").map(str::to_owned)).map(|a| quote_arg(&a)).collect::<Vec<_>>().join(" "),
    plan: |c, place| {
        let path = c.text("path").unwrap_or_default();
        if !place.file(path).exists() { return Err(format!("“{}”: {path} does not exist", c.name)) }
        let program = bats(&place.cwd, &place.root, path_in(&c.env).or_else(|| path_in(&place.env.vars)))?;
        let args = chosen(c.text("test").into_iter(), std::iter::empty()).chain(c.args.iter().cloned()).chain([path.to_owned()]).map(OsString::from).collect();
        Ok(place.starts(&Configuration { args: Vec::new(), ..c.clone() }, program.into(), args))
    },
    tests: Some(&TESTS),
};

static TESTS: Tests = Tests {
    file: |rel| rel.ends_with(TEST_FILE),
    // Those of Bats and its libraries, which projects keep beside their own. A project's own may be in a folder `bats` too.
    left_out: |rel| ["bats/test/", "bats/docs/", "test_helper/", "node_modules/"].iter().any(|dir| rel.starts_with(dir) || rel.contains(&format!("/{dir}"))),
    home: |file, stop| stop.or(file.parent()).unwrap_or(file).to_path_buf(),
    select: |_, test| Some(Selector::Method(test.item.name.clone())),
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    covers: |c| Some((c.text("path")?.to_owned(), true, c.text("test").map(str::to_owned))),
    within: |name, of| name == of,
    exact: true,
    report,
    starts: None,
};

/// The options that run the tests of these `names`, or all, in `files` and the folders among them.
fn chosen<'a>(names: impl Iterator<Item = &'a str>, files: impl Iterator<Item = String>) -> impl Iterator<Item = String> {
    let names: Vec<String> = names.map(pattern).collect();
    let filter = match names.as_slice() { [] => None, [one] => Some(format!("^{one}$")), all => Some(format!("^({})$", all.join("|"))) };
    filter.into_iter().flat_map(|f| ["--filter".to_owned(), f]).chain(["-r".to_owned()]).chain(files)
}

/// A pattern for the test `name`. Bats may read `$` and the like in it as Bash does: what they became is not known.
fn pattern(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '$' | '`' | '"' | '\\' => out.push_str(".*"),
            '.' | '[' | ']' | '{' | '}' | '(' | ')' | '*' | '+' | '?' | '|' | '^' => { out.push('\\'); out.push(c) }
            c => out.push(c),
        }
    }
    out
}

/// The Bats of the project of `dir`, inside the opened `root`: from npm or beside its tests, as Bats' guide puts it there; else the one
/// on the `PATH`.
fn bats(dir: &Path, root: &Path, path: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    let own = |d: &Path| ["node_modules/.bin/bats", "test/bats/bin/bats", "tests/bats/bin/bats"].iter().map(|p| d.join(p)).find(|p| p.is_file());
    dir.ancestors().take_while(|d| d.starts_with(root)).find_map(own).or_else(|| find_executable(Path::new("bats"), path))
        .ok_or_else(|| "bats is not on PATH. Install bats-core, or add it to the project (npm install --save-dev bats)".to_owned())
}

/// The command that runs `targets` from the folder `home`: whole files, or in them the tests of these names.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let rel = |t: &Target| t.file.strip_prefix(home).unwrap_or(&t.file).to_string_lossy().into_owned();
    let mut files: Vec<String> = Vec::new();
    for t in targets { let file = rel(t); if !files.contains(&file) { files.push(file) } }
    files.sort();
    let names: Vec<&str> = targets.iter().map(|t| match &t.selector { Some(Selector::Method(name)) => Some(name.as_str()), _ => None }).collect::<Option<_>>().unwrap_or_default();
    let what = match (names.as_slice(), files.as_slice()) { ([name], _) => (*name).to_owned(), ([], [file]) => file.clone(), ([], files) => format!("{} files", files.len()), (names, _) => format!("{} tests", names.len()) };
    let from = targets.first().and_then(|t| t.file.parent()).unwrap_or(home);
    let program = bats(from, home, path_in(&env.vars))?;
    let args = chosen(names.into_iter(), files.into_iter()).map(OsString::from).collect();
    Ok(Plan { cwd: home.to_path_buf(), program: program.into(), args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label: format!("{}: {what}", BATS.label),
        from: None, tap: None, build: None, start: None, own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None })
}

fn report(plan: &mut Plan, report: &Report) -> Result<(), String> {
    if plan.args.iter().any(|a| a.to_string_lossy().starts_with("--report-formatter")) { return Err("its arguments choose their own report".into()) }
    if let Some(version) = version(Path::new(&plan.program)) && old(&version) { return Err(format!("live results need Bats 1.9 or newer, and this is {version}")) }
    let reporter = install(&report.cache, REPORTER, |_| false).and_then(|file| executable(&file).map(|()| file)).map_err(|e| e.to_string())?;
    // Bats keeps what a formatter prints in a file of this folder.
    let folder = report.file.parent().unwrap_or(&report.cache).to_path_buf();
    let asked = plan.args.iter().position(|a| a == "--filter").and_then(|i| plan.args.get(i + 1)).filter(|_| plan.args.iter().filter(|a| *a == "--filter").count() == 1).cloned();
    plan.args.splice(..0, ["--report-formatter".into(), reporter.into(), "--output".into(), folder.into()]);
    plan.env.push(("LENZ_TEST_REPORT".into(), report.file.clone().into()));
    plan.env.extend(asked.map(|filter| ("LENZ_BATS_FILTER".into(), filter)));
    Ok(())
}

/// Bats starts a formatter as a program.
fn executable(file: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    let _ = file;
    Ok(())
}

/// The version of the Bats that `program` is, where its files are as it installs them.
fn version(program: &Path) -> Option<String> {
    let program = std::fs::canonicalize(program).ok()?;
    let text = std::fs::read_to_string(program.parent()?.parent()?.join("libexec/bats-core/bats")).ok()?;
    Some(text.lines().find_map(|l| l.strip_prefix("export BATS_VERSION="))?.trim_matches(['\'', '"']).to_owned())
}

fn old(version: &str) -> bool {
    let mut parts = version.split('.').map_while(|p| p.parse::<u32>().ok());
    parts.next().zip(parts.next()).is_some_and(|v| v < (1, 9))
}

static NEW_TESTS: NewTests = NewTests { named: |path| path.ends_with(TEST_FILE), refusal: "A Bats test's name ends with .bats", propose: new_test, placed: None };

/// `test/cart.bats` for `bin/cart.sh`, or in the folder where the project has its other tests. Bash knows no empty test: this one
/// is skipped.
fn new_test(source: &Source) -> Option<NewTest> {
    let file = source.rel.rsplit('/').next()?;
    let (stem, _) = file.rsplit_once('.').filter(|(stem, _)| !stem.is_empty())?;
    let own = source.files.iter().filter(|f| f.ends_with(TEST_FILE) && !(TESTS.left_out)(f)).min_by_key(|f| (f.matches('/').count(), f.len()));
    let folder = own.map_or("test", |f| f.rsplit_once('/').map_or("", |(dir, _)| dir));
    let folder = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    let before = format!("#!/usr/bin/env bats\n\n@test \"{stem}\" {{\n  ");
    Some(NewTest { path: format!("{folder}{stem}{TEST_FILE}"), caret: before.len(), text: format!("{before}skip \"not written yet\"\n}}\n") })
}

/// Whether configurations of `kind` are of this group.
pub(super) fn is(kind: Kind) -> bool { GROUP.frameworks.contains(&kind) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_config::{self, Found, javascript::fixture::{programs, put}, plan as planned};

    fn args(plan: &Plan) -> Vec<String> { plan.args.iter().map(|a| a.to_string_lossy().into_owned()).collect() }

    fn open(path: &str, text: &str) -> Option<Result<String, &'static str>> {
        open_file(&OpenFile { path, text, manifest: false, folder: None }).map(|c| c.map(|c| format!("{} {}", c.kind.id, c.text("script").unwrap())))
    }

    #[test]
    fn a_shell_script_is_known_by_its_first_line_or_its_name() {
        for (path, text) in [("bin/deploy.sh", ""), ("a.bash", "echo"), ("a.zsh", ""), ("a.ksh", ""), ("bin/deploy", "#!/bin/sh -e\n"), ("bin/deploy", "#! /usr/bin/env -S FOO=1 bash -eu\r\n"), ("tool", "#!/usr/bin/env zsh")] {
            assert_eq!(open(path, text), Some(Ok(format!("shell {path}"))), "{path} {text}");
        }
        for (path, text) in [("bin/worker", ""), ("bin/worker", "#!/usr/bin/env ruby\n"), ("run.sh", "#!/usr/bin/env python3\n"), ("a.rb", ""), ("sh", ""), ("bin/x", "#!")] { assert_eq!(open(path, text), None, "{path} {text}") }
        for (path, text) in [("test/cart.bats", ""), ("test/cart", "#!/usr/bin/env bats\n")] { assert_eq!(open(path, text), Some(Err("This file holds tests: Run Tests in File runs them"))) }
    }

    #[test]
    fn a_script_starts_in_the_shell_its_first_line_names() {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("plain.sh", "echo\n"), ("own.sh", "#!/usr/bin/env -S sh -e\necho\n"), ("a.zsh", ""), ("-x.sh", ""), ("gone.sh", "#!/no/such/shell -e\n")] { put(d.path(), file, text) }
        let of = |more: &[(&'static str, Value)]| {
            let c = more.iter().fold(Configuration::new("Shop", &SHELL), |c, (k, v)| c.with(k, v.clone()));
            let line = (SHELL.line)(&c);
            planned(&Configuration { args: vec!["to".into(), "a b".into()], ..c }, d.path(), &Env::default(), d.path()).map(|p| (p.program.to_string_lossy().into_owned(), args(&p), p.own, line))
        };
        let script = |s: &str| ("script", Value::Text(s.into()));
        let words = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(of(&[script("plain.sh")]), Ok(("bash".into(), words(&["plain.sh", "to", "a b"]), 0, "plain.sh".into())));
        let options = ("shell_args", Value::List(words(&["-x"])));
        assert_eq!(of(&[script("own.sh"), options.clone()]), Ok(("/usr/bin/env".into(), words(&["-S sh -e", "-x", "own.sh", "to", "a b"]), 2, "-x own.sh".into())));
        assert_eq!(of(&[script("own.sh"), options, ("shell", Value::Text("dash".into()))]), Ok(("dash".into(), words(&["-x", "own.sh", "to", "a b"]), 1, "dash -x own.sh".into())));
        assert_eq!(of(&[script("a.zsh")]).unwrap().0, "zsh");
        assert_eq!(of(&[script("-x.sh")]).unwrap().1, words(&["./-x.sh", "to", "a b"]));
        assert_eq!(of(&[script("gone.sh")]), Err("“Shop”: there is no /no/such/shell, which the script's #! line names. Choose a Shell in the configuration".into()));
        assert_eq!(of(&[script("none.sh")]), Err("“Shop”: none.sh does not exist".into()));
    }

    #[test]
    fn bats_gets_the_names_as_patterns_and_the_files() {
        let d = tempfile::tempdir().unwrap();
        let tools = programs(&["bats"]);
        for file in ["test/cart.bats", "test/tax.bats", "web/node_modules/.bin/bats", "web/test/page.bats"] { put(d.path(), file, "") }
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], ..Env::default() };
        let target = |file: &str, name: Option<&str>| Target { file: d.path().join(file), line: None, framework: &BATS, selector: name.map(|n| Selector::Method(n.into())), lines: Vec::new() };
        let of = |targets: &[Target]| test_plan(targets, d.path(), &env).map(|p| (args(&p), p.label));
        let words = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(of(&[target("test/cart.bats", Some("adds (two) prices: $5"))]), Ok((words(&["--filter", "^adds \\(two\\) prices: .*5$", "-r", "test/cart.bats"]), "Bats: adds (two) prices: $5".into())));
        assert_eq!(of(&[target("test/cart.bats", Some("a")), target("test/tax.bats", Some("b"))]), Ok((words(&["--filter", "^(a|b)$", "-r", "test/cart.bats", "test/tax.bats"]), "Bats: 2 tests".into())));
        assert_eq!(of(&[target("test/cart.bats", None), target("test/tax.bats", Some("b"))]).unwrap().0, words(&["-r", "test/cart.bats", "test/tax.bats"]), "a whole file is not cut short");
        assert_eq!(test_plan(&[target("test/cart.bats", None)], d.path(), &env).unwrap().program, tools.path().join("bats").into_os_string());
        assert_eq!(test_plan(&[target("web/test/page.bats", None)], d.path(), &env).unwrap().program, d.path().join("web/node_modules/.bin/bats").into_os_string());
        // A configuration.
        let c = Configuration::new("Cart", &BATS).with("path", Value::Text("test".into())).with("test", Value::Text("adds".into()));
        assert_eq!((BATS.line)(&c), "bats --filter '^adds$' -r test");
        let plan = planned(&Configuration { args: words(&["--jobs", "2"]), env: env.vars.clone(), ..c.clone() }, d.path(), &Env::default(), d.path()).unwrap();
        assert_eq!(args(&plan), words(&["--filter", "^adds$", "-r", "--jobs", "2", "test"]));
        assert_eq!((TESTS.covers)(&c), Some(("test".into(), true, Some("adds".into()))));
        let none = Env { vars: vec![("PATH".into(), "/none".into())], ..Env::default() };
        assert_eq!(test_plan(&[target("test/cart.bats", None)], d.path(), &none).unwrap_err(), "bats is not on PATH. Install bats-core, or add it to the project (npm install --save-dev bats)");
        for (path, out) in [("test/bats/test/a.bats", true), ("bats/test/a.bats", true), ("bats/docs/examples/a.bats", true), ("bats/a.bats", false), ("tests/bats/cart.bats", false), ("test/test_helper/bats-assert/test/a.bats", true), ("test/cart.bats", false), ("test/combats/a.bats", false)] { assert_eq!((TESTS.left_out)(path), out, "{path}") }
    }

    #[test]
    fn live_results_need_a_bats_that_takes_a_formatter() {
        for (version, is) in [("1.8.2", true), ("0.4.0", true), ("1.9.0", false), ("1.13.0", false), ("2.0.0", false), ("1.10.0-dev", false), ("x", false)] { assert_eq!(old(version), is, "{version}") }
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "bin/bats", "");
        let target = [Target { file: d.path().join("a.bats"), line: None, framework: &BATS, selector: None, lines: Vec::new() }];
        let env = Env { vars: vec![("PATH".into(), d.path().join("bin").to_string_lossy().into_owned())], ..Env::default() };
        put(d.path(), "a.bats", "");
        #[cfg(unix)]
        executable(&d.path().join("bin/bats")).unwrap();
        let to = Report { cache: d.path().join("cache"), file: d.path().join("runs/run-1.jsonl") };
        let mut plan = test_plan(&target, d.path(), &env).unwrap();
        report(&mut plan, &to).unwrap();
        let reporter = PathBuf::from(plan.args.get(1).unwrap());
        assert_eq!(args(&plan).iter().map(String::as_str).filter(|a| !a.contains("lenz-reporter-")).collect::<Vec<_>>(), ["--report-formatter", "--output", d.path().join("runs").to_str().unwrap(), "-r", "a.bats"]);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&reporter).unwrap().permissions()) & 0o111, 0o111);
        assert_eq!(plan.env.last().unwrap(), &("LENZ_TEST_REPORT".into(), to.file.clone().into()));
        assert_eq!(report(&mut plan, &to), Err("its arguments choose their own report".into()));
        let mut one = test_plan(&[Target { selector: Some(Selector::Method("costs $6".into())), ..Target::whole(d.path().join("a.bats"), &BATS) }], d.path(), &env).unwrap();
        report(&mut one, &to).unwrap();
        assert_eq!(one.env.last().unwrap(), &("LENZ_BATS_FILTER".into(), "^costs .*6$".into()), "the formatter knows which tests can have run");
        put(d.path(), "libexec/bats-core/bats", "#!/usr/bin/env bash\nset -e\nexport BATS_VERSION='1.8.2'\n");
        assert_eq!(report(&mut test_plan(&target, d.path(), &env).unwrap(), &to), Err("live results need Bats 1.9 or newer, and this is 1.8.2".into()));
    }

    #[test]
    fn debug_says_that_lenz_does_not_debug_scripts() {
        for kind in [&SHELL, &BATS] { assert_eq!(run_config::for_kind(kind, &Found::default()).err(), Some(NO_DEBUGGER)) }
    }
}
