//! JavaScript's and TypeScript's frameworks: a script of `package.json`, a file run by Node or Bun, and the tests of Vitest,
//! Jest, Node and Bun, with the packages the project has installed.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use super::{Configuration, Origin, Value, environment::Environment, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Made, NAME, OpenFile, Part, Place, Tool, args}, quote_arg};
use crate::{semantics::provider::{Settings, find_executable, path_in}, test_run::Plan};
use lenz_content::highlight::TestStyle;

mod create;
pub(super) mod debug;
pub mod package;
pub mod tests;

pub use debug::{BUN_DEBUG, JS_DEBUG};
use package::{MANIFEST, Manager, Package, installed};
pub use tests::{BUN_TEST, JEST, NODE_TEST, VITEST};

pub static GROUP: Group = Group {
    name: "JavaScript, TypeScript",
    frameworks: &[&SCRIPT, &NODE, &VITEST, &JEST, &NODE_TEST, &BUN, &BUN_TEST],
    manifests: &[MANIFEST],
    file: |path| ending(path).is_some(),
    test_path: tests::test_path,
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Script).then_some(&VITEST),
    runner: Some(tests::runner),
    new_test: Some(Made::File(&create::NEW_TESTS)),
    tool: Some(Tool { program: "node", provider: PROVIDER, own: None }),
    environment: Some(&ENVIRONMENT),
    debugger: Some(&JS_DEBUG),
};

pub static ENVIRONMENT: Environment = Environment {
    row: "Node",
    key: "javascript",
    file: "a.js",
    programs: &["node"],
    version: &["--version"],
    home: None,
    home_first: false,
    managed: &["MISE_NODE_VERSION", "ASDF_NODEJS_VERSION"],
    of_project: None,
    installed: |look| {
        let fnm = match (look.var)("FNM_DIR") {
            Some(dir) => vec![PathBuf::from(dir)],
            None => vec![look.data("fnm"), look.home.join("Library/Application Support/fnm")],
        };
        let fnm = fnm.into_iter().flat_map(|dir| look.versions(dir.join("node-versions")));
        let own = [look.mise("node"), look.versions(look.folder("NVM_DIR", ".nvm").join("versions/node")), look.versions(look.folder("VOLTA_HOME", ".volta").join("tools/image/node")), look.asdf("nodejs")].concat();
        own.into_iter().chain(fnm).collect()
    },
    adds: |_, _, _| None,
    server: None,
};

const PROVIDER: &str = "typescript-language-server";

/// The ending of a JavaScript or TypeScript file's name.
pub(super) fn ending(path: &str) -> Option<&'static str> {
    let (_, end) = path.rsplit_once('.')?;
    ["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"].into_iter().find(|e| *e == end)
}

/// Whether only newer versions of Node read a file with this ending by themselves, or none does (`jsx`).
fn translated(path: &str) -> bool {
    matches!(ending(path), Some("ts" | "mts" | "cts" | "tsx" | "jsx"))
}

pub static SCRIPT: Framework = Framework {
    id: "package-script",
    label: "Package script",
    heading: "Package scripts",
    icon: Icon::Server,
    fields: &[NAME, Field::new("script", "Script", "dev", Input::Choice { usual: &[], more: |place| Package::of(&place.cwd, &place.root).into_iter().flat_map(|p| p.scripts).map(|(name, _)| name).collect() }, Part::What).needed("Choose a script of package.json"),
        args("Arguments"), ENV, CWD],
    line: |c| format!("{MANIFEST}: {}", c.text("script").unwrap_or_default()),
    plan: |c, place| {
        let script = c.text("script").unwrap_or_default();
        let package = Package::of(&place.cwd, &place.root).ok_or_else(|| format!("“{}”: there is no package.json here that Lenz can read: name a file to run instead", c.name))?;
        let command = package.script(script).ok_or_else(|| format!("“{}”: package.json has no script “{script}”", c.name))?;
        let manager = Manager::of(&package.dir, &place.root);
        let mut args: Vec<OsString> = vec!["run".into(), script.into()];
        // npm takes options after the script's name as its own.
        if manager == Manager::Npm && !c.args.is_empty() { args.push("--".into()) }
        Ok(Plan { under: Some(debug::of_script(command)), ..place.starts(c, on_path(manager.program(), c, place)?.into(), args) })
    },
    tests: None,
};

/// The file of a configuration that runs one.
const FILE: Field = Field::new("file", "File", "src/server.ts", Input::Path, Part::What).needed("It needs a file to run");
/// Options for Node itself.
const NODE_ARGS: Field = Field::new("node_args", "Node arguments", "--env-file=.env", Input::Args, Part::How);
/// Options for Bun itself.
const BUN_ARGS: Field = Field::new("bun_args", "Bun arguments", "--hot", Input::Args, Part::How);

pub static NODE: Framework = Framework {
    id: "node",
    label: "Node file",
    heading: "Node",
    icon: Icon::Terminal,
    fields: &[NAME, FILE, args("Program arguments"), ENV, NODE_ARGS, CWD],
    line: |c| line("node", c, "node_args"),
    plan: |c, place| {
        let file = file(c, place)?;
        let mut own = if translated(file) { typescript(&place.cwd) } else { Vec::new() };
        own.extend(c.list("node_args").iter().map(OsString::from));
        started("node", c, place, own, file)
    },
    tests: None,
};

pub static BUN: Framework = Framework {
    id: "bun",
    label: "Bun file",
    heading: "Bun",
    icon: Icon::Terminal,
    fields: &[NAME, FILE, args("Program arguments"), ENV, BUN_ARGS, CWD],
    line: |c| line("bun", c, "bun_args"),
    plan: |c, place| Ok(Plan { under: Some(&BUN_DEBUG), ..started("bun", c, place, c.list("bun_args").iter().map(OsString::from).collect(), file(c, place)?)? }),
    tests: None,
};

/// `program`'s command for the file of `c`, with the options in its field `own`.
fn line(program: &str, c: &Configuration, own: &str) -> String {
    let own: String = c.list(own).iter().map(|a| format!(" {}", quote_arg(a))).collect();
    format!("{program}{own} {}", c.text("file").unwrap_or_default())
}

/// The file `c` runs, which is there.
fn file<'c>(c: &'c Configuration, place: &Place) -> Result<&'c str, String> {
    let file = c.text("file").unwrap_or_default();
    if place.file(file).is_file() { Ok(file) } else { Err(format!("“{}”: {file} does not exist", c.name)) }
}

/// `program` with its `own` options, then `file`, then `c`'s arguments.
fn started(program: &str, c: &Configuration, place: &Place, own: Vec<OsString>, file: &str) -> Result<Plan, String> {
    let program = on_path(program, c, place)?;
    // A name that begins with a hyphen would be an option.
    let file = if file.starts_with('-') { format!("./{file}") } else { file.to_owned() };
    let count = own.len();
    Ok(Plan { own: count, ..place.starts(c, program.into(), own.into_iter().chain([file.into()]).collect()) })
}

/// What has Node read TypeScript with the project's `tsx`; nothing where it has none, and Node reads it by itself.
pub(super) fn typescript(dir: &Path) -> Vec<OsString> {
    if installed("tsx", dir).is_some() { vec!["--import".into(), "tsx".into()] } else { Vec::new() }
}

/// `program` on the `PATH` that `c` runs with.
fn on_path(program: &str, c: &Configuration, place: &Place) -> Result<PathBuf, String> {
    program_on(program, path_in(&c.env).or_else(|| path_in(&place.env.vars)))
}

/// `program` on `path`, or on Lenz's own when it is `None`.
pub(super) fn program_on(program: &str, path: Option<&OsStr>) -> Result<PathBuf, String> {
    find_executable(Path::new(program), path).ok_or_else(|| {
        let what = match program { "node" | "npm" => "Node.js", "pnpm" => "pnpm", "yarn" => "Yarn", _ => "Bun" };
        format!("{program} is not on PATH. Install {what}, or set PATH in the configuration")
    })
}

/// A package's scripts that start its server, then its tests.
fn offers(dir: &Path, _: &Path, settings: &Settings) -> Vec<Configuration> {
    let Some(package) = Package::read(dir) else { return Vec::new() };
    let found = |c: Configuration| Configuration { origin: Origin::Detected, ..c };
    let scripts = ["dev", "start", "serve"].into_iter().filter(|name| package.script(name).is_some()).map(|name| Configuration::new(name, &SCRIPT).with("script", Value::Text(name.to_owned())));
    let chosen = GROUP.chosen_runner(settings, dir);
    let runners = match &chosen { Some(kind) if !package.runners.is_empty() => std::slice::from_ref(kind), _ => &package.runners };
    scripts.chain(runners.iter().map(|kind| Configuration::new(kind.label, kind))).map(found).collect()
}

/// A file runs with Bun where the project or its first line says so, else with Node.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    ending(file.path)?;
    if [".d.ts", ".d.mts", ".d.cts"].iter().any(|end| file.path.ends_with(end)) { return Some(Err("This file holds only types")) }
    if tests::test_file(file.path) { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    let bun = file.folder.is_some_and(|(home, root)| Manager::of(home, root) == Manager::Bun) || file.text.lines().next().is_some_and(|l| l.starts_with("#!") && l.contains("bun"));
    let kind = if bun { &BUN } else { &NODE };
    Some(Ok(Configuration::new(kind.heading, kind).with("file", Value::Text(file.path.to_owned()))))
}

#[cfg(test)]
pub(crate) mod fixture {
    use super::*;

    pub(crate) fn put(root: &Path, file: &str, text: &str) {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// Programs of these names in a folder of their own, for a `PATH`.
    pub(crate) fn programs(names: &[&str]) -> tempfile::TempDir {
        let bin = tempfile::tempdir().unwrap();
        for name in names {
            put(bin.path(), name, "#!/bin/sh\n");
            #[cfg(unix)]
            std::fs::set_permissions(bin.path().join(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        bin
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use super::fixture::{programs, put};
    use super::super::{Env, Kind, find, open_file, parse, plan};

    /// The names, folders and kinds that a project with these files offers.
    fn found(root: &Path, files: &[(&str, &str)]) -> Vec<(String, Option<String>, &'static str)> {
        for (file, text) in files { put(root, file, text) }
        find(root, files.iter().map(|(file, _)| *file), &Settings::default()).configurations.into_iter().map(|c| (c.name, c.cwd, c.kind.id)).collect()
    }

    #[test]
    fn a_package_offers_its_scripts_and_its_runner() {
        let d = tempfile::tempdir().unwrap();
        let all = found(d.path(), &[
            ("package.json", r#"{"scripts": {"test": "vitest", "start": "node .", "dev": "vite", "build": "vite build"}, "devDependencies": {"vitest": "4"}}"#),
            ("api/package.json", r#"{"scripts": {"serve": "node ."}, "jest": {}}"#),
            ("node_modules/x/package.json", r#"{"scripts": {"dev": "x"}}"#), ("api/node_modules/y/package.json", r#"{"scripts": {"dev": "x"}}"#)]);
        let named = |name: &str, cwd: Option<&str>, kind| (name.to_owned(), cwd.map(str::to_owned), kind);
        assert_eq!(all, [named("dev", None, "package-script"), named("start", None, "package-script"), named("Vitest", None, "vitest"),
            named("api: serve", Some("api"), "package-script"), named("api: Jest", Some("api"), "jest")]);

        let d = tempfile::tempdir().unwrap();
        let packages: Vec<String> = (0..40).map(|n| format!("packages/p{n:02}/package.json")).collect();
        let files: Vec<(&str, &str)> = packages.iter().map(|p| (p.as_str(), r#"{"scripts": {"dev": "vite"}}"#)).collect();
        assert_eq!(found(d.path(), &files).len(), super::super::SUBPROJECTS);
    }

    /// `c`'s program (by its name), arguments and folder at `root`, with every program there is on its `PATH`.
    fn command(c: Configuration, root: &Path) -> Result<(String, Vec<String>, PathBuf), String> {
        let bin = programs(&["node", "bun", "npm", "pnpm", "yarn"]);
        let env = Env { vars: vec![("PATH".into(), bin.path().to_string_lossy().into_owned())], own: None, ..Env::default() };
        let plan = plan(&c, root, &env, Path::new("/none"))?;
        let program = Path::new(&plan.program);
        let shown = if program.starts_with(bin.path()) { program.file_name().unwrap().into() } else { program.strip_prefix(root).unwrap().to_path_buf() };
        Ok((shown.to_string_lossy().into_owned(), plan.args.iter().map(|a| a.to_string_lossy().into_owned()).collect(), plan.cwd))
    }

    #[test]
    fn javascript_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        for (file, text) in [("package.json", r#"{"scripts": {"dev": "vite"}}"#), ("main.js", ""), ("-odd.js", ""), ("test/cart.test.js", ""), ("test/deep/more.test.js", ""), ("test/node_modules/x.test.js", ""), ("test/data.json", ""),
            ("node_modules/.bin/vitest", ""), ("node_modules/.bin/jest", ""), ("web/package.json", r#"{"scripts": {"dev": "vite"}}"#), ("web/pnpm-lock.yaml", ""), ("web/src/main.js", "")] { put(root, file, text) }
        let c = |kind: Kind, fields: &[(&'static str, &str)], own: &[&str], given: &[&str]| {
            let own_key = kind.fields.iter().map(|f| f.key).find(|k| k.ends_with("_args"));
            let list = |v: &[&str]| v.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
            let mut c = fields.iter().fold(Configuration::new("X", kind), |c, (key, value)| c.with(key, Value::Text((*value).to_owned())));
            if !own.is_empty() { c = c.with(own_key.unwrap(), Value::List(list(own))) }
            c.args = list(given);
            c
        };
        let is = |c: Configuration, program: &str, args: &[&str]| assert_eq!(command(c, root).unwrap(), (program.to_owned(), args.iter().map(|a| (*a).to_owned()).collect(), root.to_path_buf()));
        is(c(&SCRIPT, &[("script", "dev")], &[], &[]), "npm", &["run", "dev"]);
        is(c(&SCRIPT, &[("script", "dev")], &[], &["--port", "a b"]), "npm", &["run", "dev", "--", "--port", "a b"]);
        let web = Configuration { cwd: Some("web/src".into()), ..c(&SCRIPT, &[("script", "dev")], &[], &["--port", "3000"]) };
        assert_eq!(command(web, root).unwrap(), ("pnpm".into(), vec!["run".into(), "dev".into(), "--port".into(), "3000".into()], root.join("web/src")));
        is(c(&NODE, &[("file", "main.js")], &[], &[]), "node", &["main.js"]);
        is(c(&NODE, &[("file", "-odd.js")], &["--env-file=.env", "-r", "a b"], &["it's"]), "node", &["--env-file=.env", "-r", "a b", "./-odd.js", "it's"]);
        is(c(&BUN, &[("file", "main.js")], &["--hot"], &["x"]), "bun", &["--hot", "main.js", "x"]);
        is(c(&VITEST, &[], &[], &[]), "node_modules/.bin/vitest", &["run"]);
        is(c(&VITEST, &[("path", "test/cart.test.js"), ("test", "Cart › adds")], &[], &["--bail=1"]), "node_modules/.bin/vitest", &["run", "test/cart.test.js", "-t", "^ ?Cart(?: > | › | )adds(?:$| > | › | )", "--bail=1"]);
        is(c(&VITEST, &[("path", "test")], &[], &[]), "node_modules/.bin/vitest", &["run", "test/"]);
        is(c(&JEST, &[], &[], &["-i"]), "node_modules/.bin/jest", &["-i"]);
        is(c(&JEST, &[("path", "test/cart.test.js"), ("test", "adds")], &[], &["-i"]), "node_modules/.bin/jest", &["--runTestsByPath", "test/cart.test.js", "-t", "^ ?adds(?:$| > | › | )", "-i"]);
        is(c(&JEST, &[("path", "test/")], &[], &[]), "node_modules/.bin/jest", &["test/"]);
        is(c(&NODE_TEST, &[], &[], &[]), "node", &["--test"]);
        is(c(&NODE_TEST, &[("path", "test/cart.test.js"), ("test", "Cart › adds")], &[], &["--test-timeout=9"]), "node",
            &["--test", "--test-name-pattern=^ ?Cart(?: > | › | )adds(?:$| > | › | )", "--test-name-pattern=^ ?adds(?:$| > | › | )", "--test-timeout=9", "./test/cart.test.js"]);
        is(c(&NODE_TEST, &[("path", "test")], &[], &[]), "node", &["--test", "./test/cart.test.js", "./test/deep/more.test.js"]);
        is(c(&BUN_TEST, &[], &[], &[]), "bun", &["test"]);
        is(c(&BUN_TEST, &[("path", "test/cart.test.js"), ("test", "Cart")], &[], &["--bail"]), "bun", &["test", "./test/cart.test.js", "-t", "^ ?Cart(?:$| > | › | )", "--bail"]);
    }

    #[test]
    fn what_cannot_run_says_why() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let of = |kind: Kind, key: &'static str, value: &str| Configuration::new("X", kind).with(key, Value::Text(value.into()));
        let why = |c: Configuration| command(c, root).unwrap_err();
        assert_eq!(why(of(&SCRIPT, "script", "dev")), "“X”: there is no package.json here that Lenz can read: name a file to run instead");
        put(root, "package.json", r#"{"scripts": {}}"#);
        put(root, "yarn.lock", "");
        assert_eq!(why(of(&SCRIPT, "script", "dev")), "“X”: package.json has no script “dev”");
        assert_eq!(why(of(&NODE, "file", "a.js")), "“X”: a.js does not exist");
        assert_eq!(why(of(&NODE_TEST, "path", "a.test.js")), "“X”: a.test.js does not exist");
        assert_eq!(why(Configuration::new("X", &VITEST)), "Vitest is not in node_modules. Install the project's packages first (yarn install)");
        put(root, ".pnp.cjs", "");
        assert_eq!(why(Configuration::new("X", &JEST)), "Lenz cannot run tests with Yarn's Plug'n'Play yet: add a script and run that");
        let empty = tempfile::tempdir().unwrap();
        put(root, "a.js", "");
        let none = Configuration { env: vec![("PATH".into(), empty.path().to_string_lossy().into_owned())], ..of(&NODE, "file", "a.js") };
        assert_eq!(why(none), "node is not on PATH. Install Node.js, or set PATH in the configuration");
    }

    #[test]
    fn typescript_runs_with_the_projects_tsx() {
        let d = tempfile::tempdir().unwrap();
        for file in ["web/main.ts", "web/view.jsx", "web/main.mjs", "web/a.test.ts"] { put(d.path(), file, "") }
        let args = |kind: Kind, key: &'static str, file: &str| command(Configuration { cwd: Some("web".into()), ..Configuration::new("X", kind).with(key, Value::Text(file.into())) }, d.path()).unwrap().1;
        assert_eq!(args(&NODE, "file", "main.ts"), ["main.ts"]);
        put(d.path(), "node_modules/tsx/package.json", "{}");
        assert_eq!(args(&NODE, "file", "main.ts"), ["--import", "tsx", "main.ts"], "the workspace's");
        assert_eq!(args(&NODE, "file", "view.jsx"), ["--import", "tsx", "view.jsx"]);
        assert_eq!(args(&NODE, "file", "main.mjs"), ["main.mjs"]);
        assert_eq!(args(&BUN, "file", "main.ts"), ["main.ts"]);
        assert_eq!(args(&NODE_TEST, "path", "a.test.ts"), ["--test", "--import", "tsx", "./a.test.ts"]);
    }

    #[test]
    fn run_current_file_runs_a_script() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "web/package.json", "{}");
        put(d.path(), "jobs/package.json", "{}");
        put(d.path(), "jobs/bun.lock", "");
        let open = |file: &str, text: &str| open_file(d.path(), &d.path().join(file), text).map(|c| (c.name, c.kind.id, c.cwd, c.values.into_values().collect::<Vec<_>>()));
        assert_eq!(open("web/src/main.ts", ""), Ok(("Node: web/src/main.ts".into(), "node", Some("web".into()), vec![Value::Text("src/main.ts".into())])));
        assert_eq!(open("jobs/mail.ts", ""), Ok(("Bun: jobs/mail.ts".into(), "bun", Some("jobs".into()), vec![Value::Text("mail.ts".into())])));
        assert_eq!(open("tool.js", "#!/usr/bin/env bun\n"), Ok(("Bun: tool.js".into(), "bun", None, vec![Value::Text("tool.js".into())])));
        for file in ["web/a.test.ts", "web/a-test.js", "web/__tests__/a.tsx"] { assert_eq!(open(file, ""), Err("This file holds tests: Run Tests in File runs them"), "{file}") }
        assert_eq!(open("web/types.d.ts", ""), Err("This file holds only types"));
        assert_eq!(open("web/latest.js", "").map(|o| o.1), Ok("node"));
    }

    #[test]
    fn every_field_is_read_back() {
        for kind in GROUP.frameworks {
            let c = kind.fields.iter().filter(|f| !["name", "args", "env", "cwd"].contains(&f.key)).fold(Configuration::new("X", kind), |c, f| c.with(f.key, match f.input { Input::Args => Value::List(vec!["-a".into(), "b c".into()]), _ => Value::Text("x › y".into()) }));
            assert_eq!(parse(&c.entry()).unwrap().configurations, [c]);
        }
    }

    /// The commands as the tools take them (`LENZ_JS_TESTS=1`): in the folder `LENZ_JS_MODULES`, whose packages are installed.
    #[test]
    fn real_programs_run() {
        if std::env::var_os("LENZ_JS_TESTS").is_none() { return }
        let modules = std::env::var_os("LENZ_JS_MODULES").expect("LENZ_JS_MODULES names a folder with vitest, jest and tsx installed");
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::os::unix::fs::symlink(modules, root.join("node_modules")).unwrap();
        put(root, "package.json", r#"{"type": "module", "scripts": {"say": "node say.js"}}"#);
        put(root, "say.js", "console.log('said', process.argv.slice(2))");
        put(root, "say.ts", "const all: string[] = process.argv.slice(2); console.log('said', all)");
        put(root, "bun.test.ts", "import { test } from 'bun:test'; test('a (b)', () => {}); test('other', () => { throw 1 });");
        put(root, "node/n.test.ts", "import { describe, test } from 'node:test'; describe('S', () => { test('a (b)', () => {}); test('other', () => { throw 1 }) });");
        put(root, "vi/v.test.ts", "import { describe, test } from 'vitest'; describe('S', () => { test('a (b)', () => {}); test('other', () => { throw 1 }) });");
        put(root, "je/j.test.js", "describe('S', () => { test('a (b)', () => {}); test('other', () => { throw 1 }) });");
        let run = |c: Configuration| {
            let plan = plan(&c, root, &Env::default(), Path::new("/none")).unwrap();
            let out = std::process::Command::new(&plan.program).args(&plan.args).envs(plan.env.clone()).env("NODE_OPTIONS", if c.kind == &JEST { "--experimental-vm-modules" } else { "" }).current_dir(&plan.cwd).stdin(std::process::Stdio::null()).output().unwrap();
            assert!(out.status.success(), "{plan:?}\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let of = |kind: Kind, fields: &[(&'static str, &str)]| fields.iter().fold(Configuration::new("X", kind), |c, (key, value)| c.with(key, Value::Text((*value).to_owned())));
        for c in [of(&SCRIPT, &[("script", "say")]), of(&NODE, &[("file", "say.ts")]), of(&BUN, &[("file", "say.ts")])] {
            let id = c.kind.id;
            assert!(run(Configuration { args: vec!["--x".into(), "y z".into()], ..c }).contains("said [ '--x', 'y z' ]") || id == "bun", "{id}");
        }
        for (kind, folder, file) in [(&VITEST, "vi", "vi/v.test.ts"), (&JEST, "je", "je/j.test.js"), (&NODE_TEST, "node", "node/n.test.ts")] {
            for path in [folder, file] { run(of(kind, &[("path", path), ("test", "S › a (b)")])); }
        }
        run(of(&BUN_TEST, &[("path", "bun.test.ts"), ("test", "a (b)")]));
    }
}
