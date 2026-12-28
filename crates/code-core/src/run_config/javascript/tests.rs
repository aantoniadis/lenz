//! The tests of JavaScript and TypeScript: Vitest's, Jest's, Node's own and Bun's, and the command each runs them with.

use std::{collections::HashSet, ffi::OsString, path::{Path, PathBuf}};

pub use lenz_content::highlight::JS_APART as APART;

use super::{package::{MANIFEST, Manager, installed, json, runners, settings, version}, ending, program_on, translated, typescript};
use crate::{
    run_config::{Starts, Configuration, Kind, frameworks::{Asked, CWD, ENV, Env, Field, Folders, Framework, Icon, Input, NAME, Part, Place, Tests, args}, head, quote_arg},
    semantics::{lsp::file_uri, provider::path_in}, test_report::{self, BunTap, Tap}, test_run::{Plan, Report, Selector, Target},
};

const PATH: Field = Field::new("path", "Test file or folder", "test (all tests when empty)", Input::Path, Part::What);
const TEST: Field = Field::new("test", "Test name", "Cart › adds prices", Input::Text, Part::What);

pub static VITEST: Framework = Framework {
    id: "vitest",
    label: "Vitest",
    heading: "Vitest",
    icon: Icon::Tests,
    fields: &[NAME, PATH, TEST, args("Vitest arguments"), ENV, CWD],
    line: |c| line("vitest run", c),
    plan: |c, place| planned(c, place),
    tests: Some(&VITEST_TESTS),
};

pub static JEST: Framework = Framework {
    id: "jest",
    label: "Jest",
    heading: "Jest",
    icon: Icon::Tests,
    fields: &[NAME, PATH, TEST, args("Jest arguments"), ENV, CWD],
    line: |c| line("jest", c),
    plan: |c, place| planned(c, place),
    tests: Some(&JEST_TESTS),
};

pub static NODE_TEST: Framework = Framework {
    id: "node-test",
    label: "Node tests",
    heading: "Node tests",
    icon: Icon::Tests,
    fields: &[NAME, PATH, TEST, args("Node arguments"), ENV, CWD],
    line: |c| line("node --test", c),
    plan: |c, place| planned(c, place),
    tests: Some(&NODE_TESTS),
};

pub static BUN_TEST: Framework = Framework {
    id: "bun-test",
    label: "Bun tests",
    heading: "Bun tests",
    icon: Icon::Tests,
    fields: &[NAME, PATH, TEST, args("Bun arguments"), ENV, CWD],
    line: |c| line("bun test", c),
    plan: |c, place| planned(c, place),
    tests: Some(&BUN_TESTS),
};

/// What the four say of their tests alike: a file's path does not tell which of them runs it.
const fn tests(home: fn(&Path, Option<&Path>) -> PathBuf, starts: Starts, report: fn(&mut Plan, &Report) -> Result<(), String>) -> Tests {
    Tests {
        file: test_file,
        // What is installed has its own.
        left_out: |rel| rel.split('/').any(|part| part == "node_modules"),
        home,
        // A test may hold others, with Node's runner.
        select: |tests, test| Some(if test.is_group() || tests.iter().any(|t| t.item.parent == Some(test.index as u32)) { Selector::Class(test.item.name.clone()) } else { Selector::Method(test.item.name.clone()) }),
        named: |name| Some(Selector::Method(name.to_owned())),
        plan: test_plan,
        covers: |c| Some((c.text("path").unwrap_or(".").to_owned(), true, c.text("test").map(str::to_owned))),
        within,
        exact: true,
        report,
        starts: Some(starts),
    }
}

static VITEST_TESTS: Tests = tests(|file, stop| home(file, stop, |d| settings(d, "vitest") || settings(d, "vite")),
    Starts { row: "Vitest starts with", shown: |_, _| Some("vitest".to_owned()), beside: true }, |plan, report| {
    known(plan, "vitest", "Vitest", 3)?;
    // The option replaces the project's own.
    if !plan.args.iter().any(|a| a.to_string_lossy().starts_with("--reporter")) { plan.args.push("--reporter=default".into()) }
    let reporter = with("--reporter=", &added(plan, report, test_report::VITEST)?);
    plan.args.extend(["--includeTaskLocation".into(), reporter]);
    Ok(())
});

static JEST_TESTS: Tests = tests(|file, stop| home(file, stop, |d| settings(d, "jest") || json(d).is_some_and(|p| p.get("jest").is_some())),
    Starts { row: "Jest starts with", shown: |_, _| Some("jest".to_owned()), beside: true }, |plan, report| {
    known(plan, "jest", "Jest", 27)?;
    if !plan.args.iter().any(|a| a.to_string_lossy().starts_with("--reporters")) { plan.args.push("--reporters=default".into()) }
    let reporter = with("--reporters=", &added(plan, report, test_report::JEST)?);
    plan.args.extend(["--testLocationInResults".into(), reporter]);
    Ok(())
});

static NODE_TESTS: Tests = tests(|file, stop| home(file, stop, |_| false),
    Starts { row: "Node tests start with", shown: |_, _| Some("node --test".to_owned()), beside: false }, |plan, report| {
    if plan.args.iter().any(|a| a.to_string_lossy().starts_with("--test-reporter")) { return Err(OWN_REPORTER.into()) }
    let reporter = file_uri(&added(plan, report, test_report::NODE)?);
    let mut options: Vec<OsString> = vec!["--test-reporter=spec".into(), "--test-reporter-destination=stdout".into(), with("--test-reporter=", Path::new(&reporter)), "--test-reporter-destination=stderr".into()];
    // tsx puts a file on one line: by its map Node knows which line a test is on.
    if plan.args.iter().any(|a| a == "tsx") { options.push("--enable-source-maps".into()) }
    let files = plan.own.min(plan.args.len());
    plan.own = files + options.len();
    plan.args.splice(files..files, options);
    Ok(())
});

static BUN_TESTS: Tests = tests(|file, stop| home(file, stop, |d| d.join("bunfig.toml").is_file()),
    Starts { row: "Bun tests start with", shown: |_, _| Some("bun test".to_owned()), beside: false }, |plan, report| {
    if plan.args.iter().any(|a| a.to_string_lossy().starts_with("--reporter")) { return Err(OWN_REPORTER.into()) }
    let mut xml = report.file.clone().into_os_string();
    xml.push(".xml");
    // The last run's is not this one's.
    let _ = std::fs::remove_file(&xml);
    plan.args.extend(["--reporter=junit".into(), with("--reporter-outfile=", Path::new(&xml))]);
    let Some(Tap::Bun(tap)) = &mut plan.tap else { return Ok(()) };
    (tap.file, tap.xml) = (report.file.clone(), xml.into());
    Ok(())
});

const OWN_REPORTER: &str = "its arguments choose their own reporter";

/// The folder that `file`'s tests run in: the nearest with the runner's settings, else the package's.
fn home(file: &Path, stop: Option<&Path>, set: fn(&Path) -> bool) -> PathBuf {
    let own = file.parent().unwrap_or(file);
    let up = |is: &dyn Fn(&Path) -> bool| own.ancestors().take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| is(d));
    up(&set).or_else(|| up(&|d| d.join(MANIFEST).is_file())).or(stop).unwrap_or(own).to_path_buf()
}

/// The runner of a file's tests: the one its text imports, else the chosen one, else the first its package has. Of many files,
/// a text is read only when their package or the choice leaves it open.
pub(super) fn runner(&Asked { file, root, chosen, .. }: &Asked, folders: Option<&mut Folders>) -> Result<Kind, &'static str> {
    let dir = file.parent().unwrap_or(file);
    let (has, open) = match folders {
        Some(folders) => folders.entry(dir.to_path_buf()).or_insert_with(|| runners(dir, root)).clone(),
        None => (runners(dir, root).0, true),
    };
    let text = if open || chosen.is_some_and(|c| has != [c]) { head(file, 64 << 10) } else { None };
    if let Some(text) = text {
        if imports(&text, "@playwright/test") { return Err("Lenz cannot run Playwright's tests yet") }
        let own: [(&str, Kind); 4] = [("vitest", &VITEST), ("@jest/globals", &JEST), ("node:test", &NODE_TEST), ("bun:test", &BUN_TEST)];
        if let Some((_, kind)) = own.into_iter().find(|(module, _)| imports(&text, module)) {
            // Bun takes the names of the other two for its own.
            let bun = kind != &NODE_TEST && chosen != Some(kind) && (chosen == Some(&BUN_TEST) || !has.contains(&kind) && has.contains(&(&BUN_TEST as Kind)));
            return Ok(if bun { &BUN_TEST } else { kind });
        }
    }
    chosen.or_else(|| has.first().copied()).ok_or("package.json names no test runner Lenz knows (Vitest, Jest, node --test or bun test)")
}

/// Whether `text` imports or requires `module`.
fn imports(text: &str, module: &str) -> bool {
    text.match_indices(module).any(|(at, _)| {
        let (before, after) = (text.get(..at).unwrap_or_default(), text.get(at + module.len()..).unwrap_or_default());
        ['\'', '"'].iter().any(|q| after.starts_with(*q) && before.strip_suffix(*q).is_some_and(|b| ["from", "import", "require("].iter().any(|w| b.trim_end().ends_with(w))))
    })
}

/// Whether a file of this name holds tests, for every runner alike: `cart.test.ts`, `cart_spec.js`, or in `__tests__`.
pub(super) fn test_file(path: &str) -> bool {
    let Some(end) = ending(path) else { return false };
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.strip_suffix(end).and_then(|s| s.strip_suffix('.')).unwrap_or(name);
    [".test", ".spec", "-test", "_test", "_spec"].iter().any(|s| stem.len() > s.len() && stem.ends_with(s)) || folders.split('/').any(|f| f == "__tests__")
}

/// Whether it holds tests or helps them. Node also runs what is in `test`, whatever its name.
pub(super) fn test_path(path: &str) -> bool {
    let Some(end) = ending(path) else { return false };
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    test_file(path) || name.starts_with("test-") || name.strip_suffix(end) == Some("test.") || folders.split('/').any(|f| f == "test" || f == "tests")
}

/// Whether the test or suite called `name` is the one written as `of`, or in it: titles that are filled in when they run match
/// what they became.
pub(crate) fn within(name: &str, of: &str) -> bool {
    let written = of.find(['$', '%']).unwrap_or(of.len());
    if !name.starts_with(of.get(..written).unwrap_or_default()) { return false }
    if written == of.len() { return name.get(written..).is_some_and(|rest| rest.is_empty() || rest.starts_with(APART)) }
    let mut names = name.split(APART);
    of.split(APART).all(|title| names.next().is_some_and(|name| name == title || fits(name, title)))
}

/// Whether the title written as `text` may become `name`.
fn fits(name: &str, text: &str) -> bool {
    let parts = parts(text);
    let [first, middle @ .., last] = parts.as_slice() else { return false };
    let Some(rest) = name.strip_prefix(first.as_str()).and_then(|n| n.strip_suffix(last.as_str())) else { return false };
    middle.iter().try_fold(rest, |rest, part| rest.split_once(part.as_str()).map(|(_, after)| after)).is_some()
}

/// The regular expression by which every runner picks the test called `name`, its suites' titles before its own, or with
/// `inside` also what is in a suite of that name. Each joins titles in its own way: by a blank, or by ` > `.
pub fn pattern(name: &str, inside: bool) -> String {
    let titles: Vec<String> = name.split(APART).map(title).collect();
    let apart = "(?: > | › | )";
    format!("^ ?{}{}", titles.join(apart), if inside { "(?:$| > | › | )" } else { "$" })
}

/// What matches the title written as `text`: anything where it is filled in.
fn title(text: &str) -> String {
    parts(text).iter().map(|p| escaped(p)).collect::<Vec<_>>().join(".*?")
}

/// The title written as `text`, apart where it is filled in when the test runs (`${name}`, `$name`, `%i`).
fn parts(text: &str) -> Vec<String> {
    let (mut out, mut plain, mut rest) = (Vec::new(), String::new(), text);
    while let Some(c) = rest.chars().next() {
        let filled = match c {
            '$' => braces(rest).or_else(|| variable(rest)),
            '%' => rest.chars().nth(1).filter(|n| "sdifjoOpc#$%".contains(*n)).map(|n| 1 + n.len_utf8()),
            _ => None,
        };
        let taken = filled.unwrap_or(c.len_utf8());
        if filled.is_some() { out.push(std::mem::take(&mut plain)) } else { plain.push(c) }
        rest = rest.get(taken..).unwrap_or_default();
    }
    out.push(plain);
    out
}

/// `text` in a regular expression of JavaScript's.
fn escaped(text: &str) -> String {
    text.chars().fold(String::with_capacity(text.len()), |mut out, c| {
        if "\\^$.*+?()[]{}|".contains(c) { out.push('\\') }
        out.push(c);
        out
    })
}

/// The length of the `${…}` that `text` begins with, whatever stands in it.
fn braces(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 { return (c == '}').then_some(at + 1) }
    }
    None
}

/// The length of the `$name` or `$name.part` that `text` begins with.
fn variable(text: &str) -> Option<usize> {
    let name = text.get(1..)?;
    if !name.starts_with(|c: char| c.is_alphabetic() || c == '_') { return None }
    let end = name.find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '.' | '$')).unwrap_or(name.len());
    Some(1 + name.get(..end)?.trim_end_matches('.').len())
}

/// `c`'s command as a row shows it.
fn line(program: &str, c: &Configuration) -> String {
    let path = c.text("path").map(|p| format!(" {p}")).unwrap_or_default();
    let test = c.text("test").map(|t| format!(" -t {}", quote_arg(t))).unwrap_or_default();
    format!("{program}{path}{test}")
}

/// What a run of tests is given: files or a folder, from the folder it runs in, and what picks tests in them.
pub(super) struct Chosen<'a> {
    pub files: Vec<String>,
    pub folder: Option<&'a str>,
    /// Names, each with whether what is inside it is meant too.
    pub names: Vec<(&'a str, bool)>,
}

/// The command of `c`, a configuration of tests.
fn planned(c: &Configuration, place: &Place) -> Result<Plan, String> {
    let path = c.text("path");
    if let Some(path) = path && !place.file(path).exists() { return Err(format!("“{}”: {path} does not exist", c.name)) }
    let folder = path.filter(|p| place.file(p).is_dir());
    let chosen = Chosen { files: path.filter(|_| folder.is_none()).map(str::to_owned).into_iter().collect(), folder, names: c.text("test").map(|t| (t, true)).into_iter().collect() };
    let path = path_in(&c.env).or_else(|| path_in(&place.env.vars));
    let program = program(c.kind, &place.cwd, &place.root, path)?;
    let (before, after) = command(c.kind, &chosen, &place.cwd);
    // Node reads no option after a file.
    let options: Vec<OsString> = before.into_iter().chain(c.args.iter().map(OsString::from)).collect();
    let (own, args) = (options.len(), options.into_iter().chain(after).collect());
    let tap = tap(c.kind, &place.cwd, &chosen);
    Ok(Plan { own, start: Some(beginning(c.kind)), tap, debugged: debugged(c.kind), under: under(c.kind), ..place.starts(&Configuration { args: Vec::new(), ..c.clone() }, program, args) })
}

/// Bun's tests have Bun's debugger.
fn under(kind: Kind) -> Option<&'static crate::run_config::Debugger> { (kind == &BUN_TEST).then_some(&super::BUN_DEBUG) }

/// The command that runs `targets` in their project's folder `home`: whole files, or in them the tests of these names.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let kind = targets.first().ok_or("No tests to run")?.framework;
    let mut seen = HashSet::new();
    let files: Vec<String> = targets.iter().map(|t| t.file.strip_prefix(home).unwrap_or(&t.file).to_string_lossy().into_owned()).filter(|f| seen.insert(f.clone())).collect();
    let name = |t: &'_ Target| match &t.selector { Some(Selector::Method(name)) => Some((name.clone(), false)), Some(Selector::Class(name)) => Some((name.clone(), true)), _ => None };
    let names: Vec<(String, bool)> = targets.iter().map(name).collect::<Option<_>>().unwrap_or_default();
    let what = match (names.as_slice(), files.as_slice()) {
        ([(name, _)], _) => name.clone(),
        ([], [file]) => file.clone(),
        ([], files) => format!("{} files", files.len()),
        (names, _) => format!("{} tests", names.len()),
    };
    let chosen = Chosen { files, folder: None, names: names.iter().map(|(name, inside)| (name.as_str(), *inside)).collect() };
    let program = program(kind, home, home, path_in(&env.vars))?;
    let (options, after) = command(kind, &chosen, home);
    let (own, args) = (options.len(), options.into_iter().chain(after).collect());
    Ok(Plan { cwd: home.to_path_buf(), program, args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label: format!("{}: {what}", kind.label),
        from: super::GROUP.from(env), tap: tap(kind, home, &chosen), build: None, start: Some(beginning(kind)), own, jvm: None, debugged: debugged(kind), imports: Vec::new(), under: under(kind) })
}

/// How many arguments begin `kind`'s command: Node and Bun are told that they are to test.
fn beginning(kind: Kind) -> usize { usize::from(kind == &NODE_TEST || kind == &BUN_TEST) }

/// What reads Bun's results; the others write theirs themselves.
fn tap(kind: Kind, cwd: &Path, chosen: &Chosen) -> Option<Tap> {
    let names = chosen.names.iter().map(|(name, _)| (*name).to_owned()).collect();
    (kind == &BUN_TEST).then(|| Tap::Bun(BunTap { file: PathBuf::new(), xml: PathBuf::new(), cwd: cwd.to_path_buf(), files: chosen.files.clone(), names }))
}

/// What lifts the time a test may take, which one that waits at a breakpoint needs. Jest's own process is the one to debug.
fn debugged(kind: Kind) -> Vec<OsString> {
    let options: &[&str] = match kind.id {
        "vitest" => &["--testTimeout=0", "--hookTimeout=0"],
        "jest" => &["-i", "--testTimeout=2147483647"],
        "bun-test" => &["--timeout=0"],
        _ => &[],
    };
    options.iter().map(OsString::from).collect()
}

/// `option` with a path in it.
fn with(option: &str, path: &Path) -> OsString {
    let mut all = OsString::from(option);
    all.push(path);
    all
}

/// Says why when the project's `package`, called `name`, is older than what its reporter needs.
fn known(plan: &Plan, package: &str, name: &str, least: u32) -> Result<(), String> {
    let Some(version) = version(package, &plan.cwd) else { return Ok(()) };
    let old = version.split('.').next().and_then(|major| major.parse::<u32>().ok()).is_some_and(|major| major < least);
    if old { Err(format!("live results need {name} {least} or newer, and this project has {version}")) } else { Ok(()) }
}

/// Installs a reporter and tells the run where to write.
fn added(plan: &mut Plan, report: &Report, reporter: (&str, &str)) -> Result<PathBuf, String> {
    let reporter = test_report::install(&report.cache, reporter, |_| false).map_err(|e| e.to_string())?;
    plan.env.push(("LENZ_TEST_REPORT".into(), report.file.clone().into()));
    Ok(reporter)
}

/// The program that runs `kind`'s tests for a project in `dir`.
pub(super) fn program(kind: Kind, dir: &Path, root: &Path, path: Option<&std::ffi::OsStr>) -> Result<OsString, String> {
    if kind == &BUN_TEST { return Ok(program_on("bun", path)?.into()) }
    // Vitest and Jest are scripts for the `node` on the `PATH`.
    let node = program_on("node", path)?;
    if kind == &NODE_TEST { return Ok(node.into()) }
    if let Some(runner) = installed(&format!(".bin/{}", kind.id), dir) { return Ok(runner.into()) }
    if dir.ancestors().take_while(|d| d.starts_with(root)).any(|d| d.join(".pnp.cjs").is_file()) { return Err("Lenz cannot run tests with Yarn's Plug'n'Play yet: add a script and run that".into()) }
    Err(format!("{} is not in node_modules. Install the project's packages first ({} install)", kind.label, Manager::of(dir, root).program()))
}

/// The arguments that run `chosen` with `kind`: those before a configuration's own, and those after.
pub(super) fn command(kind: Kind, chosen: &Chosen, dir: &Path) -> (Vec<OsString>, Vec<OsString>) {
    let mut before: Vec<OsString> = Vec::new();
    let any = |names: &[(&str, bool)]| match names {
        [] => None,
        [(name, inside)] => Some(pattern(name, *inside)),
        names => Some(names.iter().map(|(name, inside)| pattern(name, *inside)).collect::<Vec<_>>().join("|")),
    };
    let picked = any(&chosen.names).map(OsString::from);
    let paths = || chosen.files.iter().map(String::as_str).chain(chosen.folder);
    if kind == &NODE_TEST {
        before.push("--test".into());
        if chosen.files.is_empty() || paths().any(translated) { before.extend(typescript(dir)) }
        let option = |pattern: &str| OsString::from(format!("--test-name-pattern={pattern}"));
        for (name, inside) in &chosen.names {
            before.push(option(&pattern(name, *inside)));
            // Before Node 22 a test is known only by its own title.
            if let Some((_, own)) = name.rsplit_once(APART) { before.push(option(&pattern(own, *inside))) }
        }
        let inside = chosen.folder.into_iter().flat_map(|folder| files_in(dir, folder));
        return (before, chosen.files.iter().cloned().chain(inside).map(|f| dotted(&f).into()).collect());
    }
    if kind == &BUN_TEST {
        before.push("test".into());
        before.extend(paths().map(|p| dotted(p).into()));
    } else if kind == &VITEST {
        before.push("run".into());
        before.extend(chosen.files.iter().map(OsString::from));
        before.extend(chosen.folder.map(|f| OsString::from(format!("{}/", f.trim_end_matches('/')))));
    } else if !chosen.files.is_empty() {
        before.push("--runTestsByPath".into());
        before.extend(chosen.files.iter().map(OsString::from));
    } else {
        before.extend(chosen.folder.map(|f| OsString::from(escaped(&format!("{}/", f.trim_end_matches('/'))))));
    }
    if let Some(picked) = picked { before.extend(["-t".into(), picked]) }
    (before, Vec::new())
}

/// `path` as one that cannot be read as an option or a part of a name.
fn dotted(path: &str) -> String {
    if path.starts_with(['.', '/']) { path.to_owned() } else { format!("./{path}") }
}

/// The test files in `folder` of `dir`, and in the folders in it: Node takes files, and folders only in some versions.
fn files_in(dir: &Path, folder: &str) -> Vec<String> {
    const MOST: usize = 10_000;
    let (mut files, mut folders, mut seen) = (Vec::new(), vec![folder.trim_end_matches('/').to_owned()], 0);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(dir.join(&folder)).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOST { break }
            let Ok(name) = entry.file_name().into_string() else { continue };
            let path = format!("{folder}/{name}");
            match entry.file_type() {
                Ok(t) if t.is_dir() => if !name.starts_with('.') && name != "node_modules" { folders.push(path) },
                Ok(_) if test_path(&path) => files.push(path),
                _ => {}
            }
        }
    }
    files.sort();
    files
}

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::fixture::{programs, put};
    use crate::{run_config, semantics::provider::Settings};

    #[test]
    fn a_folders_tests_are_the_projects_own() {
        use crate::run_config::{swept_framework, test_framework};
        for own in ["a.test.js", "web/a.test.js", "my_node_modules/a.test.js"] { assert!(swept_framework(own).is_some(), "{own}") }
        for installed in ["node_modules/x/a.test.js", "web/node_modules/@s/x/a.spec.ts"] { assert!(swept_framework(installed).is_none() && test_framework(installed).is_some(), "{installed}") }
    }

    #[test]
    fn a_files_runner_is_its_own() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let files = [
            ("web/package.json", r#"{"devDependencies": {"vitest": "5"}}"#), ("web/src/a.test.ts", "import { test } from 'node:test';"), ("web/src/b.test.ts", "import { test } from 'vitest';"),
            ("api/package.json", r#"{"devDependencies": {"jest": "30"}, "scripts": {"test": "jest", "unit": "node --test"}}"#), ("api/a.test.js", ""), ("api/b.test.js", "const { test } = require(\"node:test\")"),
            ("jobs/package.json", r#"{"scripts": {"test": "bun test"}}"#), ("jobs/bun.lock", ""), ("jobs/a.test.ts", "import { test } from 'vitest'"), ("jobs/b.test.ts", "// from 'node:test\nimport x from './vitest'"),
            ("e2e/package.json", r#"{"devDependencies": {"@playwright/test": "1", "vitest": "5"}}"#), ("e2e/a.spec.ts", "import { test } from '@playwright/test';"), ("e2e/b.spec.ts", ""),
            ("none/a.test.ts", ""), ("none/b.test.ts", "import { test } from \"bun:test\""),
        ];
        for (file, text) in files { put(root, file, text) }
        let one = |rel: &str| run_config::runner(&VITEST, &root.join(rel), Some(root), None, &Settings::default()).map(|k| k.id);
        const PLAYWRIGHT: Result<&str, &str> = Err("Lenz cannot run Playwright's tests yet");
        const UNKNOWN: Result<&str, &str> = Err("package.json names no test runner Lenz knows (Vitest, Jest, node --test or bun test)");
        let expected = [("web/src/a.test.ts", Ok("node-test")), ("web/src/b.test.ts", Ok("vitest")), ("api/a.test.js", Ok("jest")), ("api/b.test.js", Ok("node-test")), ("jobs/a.test.ts", Ok("bun-test")), ("jobs/b.test.ts", Ok("bun-test")),
            ("e2e/a.spec.ts", PLAYWRIGHT), ("e2e/b.spec.ts", Ok("vitest")), ("none/a.test.ts", UNKNOWN), ("none/b.test.ts", Ok("bun-test"))];
        for (rel, kind) in expected { assert_eq!(one(rel), kind, "{rel}") }
        // Of a folder's files a text is read only where the package leaves it open: `web` has one runner.
        let all = files.iter().map(|(f, _)| *f).filter(|f| test_file(f)).map(|f| (f.to_owned(), &VITEST as Kind)).collect();
        let (found, why) = run_config::runners(root, all, &Settings::default(), None);
        let found: Vec<(&str, &str)> = found.iter().map(|(f, k)| (f.as_str(), k.id)).collect();
        assert_eq!(found, [("web/src/a.test.ts", "vitest"), ("web/src/b.test.ts", "vitest"), ("api/a.test.js", "jest"), ("api/b.test.js", "node-test"), ("jobs/a.test.ts", "bun-test"), ("jobs/b.test.ts", "bun-test"), ("e2e/b.spec.ts", "vitest"), ("none/b.test.ts", "bun-test")]);
        assert_eq!(why, UNKNOWN.err());
        // Another language's file is its own framework's.
        assert_eq!(run_config::runner(&crate::run_config::go::GO_TEST, Path::new("/x/a_test.go"), None, None, &Settings::default()).map(|k| k.id), Ok("go-test"));
    }

    /// Settings with `runner` chosen for JavaScript in `folder`.
    fn choosing(folder: &Path, runner: &str) -> Settings {
        let mut settings = Settings::default();
        settings.tools[std::fs::canonicalize(folder).unwrap().to_str().unwrap()]["javascript"]["runner"] = runner.into();
        settings
    }

    #[test]
    fn a_chosen_runner_runs_what_several_can() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let files = [("package.json", r#"{"devDependencies": {"vitest": "5", "jest": "30"}}"#), ("a.test.ts", ""), ("b.test.ts", "import { test } from 'vitest'"), ("c.test.ts", "import { test } from 'node:test'"), ("d.test.ts", "import { test } from '@playwright/test'"),
            ("web/package.json", r#"{"devDependencies": {"vitest": "5"}}"#), ("web/a.test.ts", ""), ("web/b.test.ts", "import { test } from 'vitest'")];
        for (file, text) in files { put(root, file, text) }
        let with = |settings: &Settings, rel: &str| run_config::runner(&VITEST, &root.join(rel), Some(root), None, settings).map(|k| k.id);
        let one = |chosen: &str, rel: &str| with(&choosing(root, chosen), rel);
        assert_eq!((one("jest", "a.test.ts"), one("jest", "b.test.ts"), one("jest", "c.test.ts")), (Ok("jest"), Ok("vitest"), Ok("node-test")));
        assert_eq!(one("jest", "d.test.ts"), Err("Lenz cannot run Playwright's tests yet"));
        // Bun takes the names of the other two for its own.
        assert_eq!((one("bun-test", "a.test.ts"), one("bun-test", "b.test.ts"), one("bun-test", "c.test.ts")), (Ok("bun-test"), Ok("bun-test"), Ok("node-test")));
        // Automatic, one that this Lenz does not know, and one of another language: as without a choice.
        for none in ["automatic", "nextest", "pytest"] { assert_eq!(one(none, "a.test.ts"), Ok("vitest"), "{none}") }
        // It counts in the projects inside it, until one of them is told otherwise.
        assert_eq!(one("jest", "web/a.test.ts"), Ok("jest"));
        let mut settings = choosing(root, "jest");
        settings.tools[std::fs::canonicalize(root.join("web")).unwrap().to_str().unwrap()]["javascript"]["runner"] = "automatic".into();
        assert_eq!((with(&settings, "web/a.test.ts"), with(&settings, "a.test.ts")), (Ok("vitest"), Ok("jest")));
        // Of a folder's files each is asked, also where the package has one runner.
        let all = ["a.test.ts", "web/a.test.ts", "web/b.test.ts"].map(|f| (f.to_owned(), &VITEST as Kind)).to_vec();
        let (found, why) = run_config::runners(root, all, &choosing(root, "jest"), None);
        assert_eq!(found.iter().map(|(f, k)| (f.as_str(), k.id)).collect::<Vec<_>>(), [("a.test.ts", "jest"), ("web/a.test.ts", "jest"), ("web/b.test.ts", "vitest")]);
        assert_eq!(why, None);
    }

    #[test]
    fn the_offered_tests_are_those_of_the_chosen_runner() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "package.json", r#"{"scripts": {"dev": "vite"}, "devDependencies": {"vitest": "5", "jest": "30"}}"#);
        put(root, "web/package.json", r#"{"devDependencies": {"vitest": "5"}}"#);
        put(root, "lib/package.json", "{}");
        let offered = |settings: &Settings| run_config::find(root, ["web/package.json", "lib/package.json"], settings).configurations.iter().map(|c| (c.name.clone(), c.kind.id)).collect::<Vec<_>>();
        let row = |name: &str, kind: &'static str| (name.to_owned(), kind);
        assert_eq!(offered(&Settings::default()), [row("dev", "package-script"), row("Vitest", "vitest"), row("Jest", "jest"), row("web: Vitest", "vitest")]);
        assert_eq!(offered(&choosing(root, "jest")), [row("dev", "package-script"), row("Jest", "jest"), row("web: Jest", "jest")]);
    }

    /// Titles, each with whether it is a suite, what it becomes, and a neighbour's that it is not.
    const TITLES: &[(&str, bool, &str, &str)] = &[
        ("adds (both) prices", false, "adds (both) prices", "adds both prices"),
        ("costs $5", false, "costs $5", "costs $50"),
        ("it's \"free\"", false, "it's \"free\"", "it's \"free\" now"),
        ("is ${a > b ? `${x}` : ''}!", false, "is two!", "was two!"),
        ("price %i", false, "price 12", "prices 12"),
        ("100%", false, "100%", "100"),
        ("$a.b is $c", false, "1 is 2", "1 was 2"),
        ("[a-z]+ \\d|^x", false, "[a-z]+ \\d|^x", "abc 1"),
        ("Cart", true, "Cart", "Carts"),
    ];

    #[test]
    fn a_title_picks_exactly_its_test() {
        for (own, suite, became, other) in TITLES {
            let written = [*own, "in $x"].join(APART);
            for (written, became, other) in [((*own).to_owned(), (*became).to_owned(), (*other).to_owned()), (["Shop", own].join(APART), ["Shop", became].join(APART), ["Shop", other].join(APART))] {
                assert!(within(&became, &written) && !within(&other, &written), "{written}");
                if *suite { assert!(within(&[&became, "adds"].join(APART), &written) && !within(&[&other, "adds"].join(APART), &written), "{written}") }
            }
            assert!(within(&[*became, "in 3"].join(APART), &written) && !within(&[*became, "on 3"].join(APART), &written), "{written}");
        }
        assert_eq!(pattern("Cart › adds (both) prices", false), "^ ?Cart(?: > | › | )adds \\(both\\) prices$");
        assert_eq!(pattern("Cart", true), "^ ?Cart(?:$| > | › | )");
        // As the runners' own engine takes it.
        if std::env::var_os("LENZ_JS_TESTS").is_none() { return }
        let mut cases = Vec::new();
        for (own, suite, became, other) in TITLES {
            for apart in [" ", " > "] {
                let name = |title: &str| if *suite { format!("{title}{apart}adds") } else { format!("Shop{apart}{title}") };
                let written = if *suite { (*own).to_owned() } else { ["Shop", own].join(APART) };
                cases.push(serde_json::json!([pattern(&written, *suite), name(became), name(other)]));
            }
        }
        let script = "for (const [p, yes, no] of JSON.parse(process.argv[1])) { const r = new RegExp(p); if (!r.test(yes) || !r.test(' ' + yes) || r.test(no)) console.log(p, yes, no); }";
        let out = std::process::Command::new("node").args(["-e", script, &serde_json::Value::from(cases).to_string()]).output().unwrap();
        assert_eq!((String::from_utf8_lossy(&out.stdout).as_ref(), String::from_utf8_lossy(&out.stderr).as_ref()), ("", ""));
    }

    /// `plan`'s arguments, with `{r}` for the reporter's folder and `{f}` for the report.
    fn words(plan: &Plan, report: &Report) -> Vec<String> {
        plan.args.iter().map(|a| {
            let a = a.to_string_lossy().replace(&*report.file.to_string_lossy(), "{f}");
            match (a.find("lenz-reporter-"), a.find(&*report.cache.to_string_lossy()).or(a.find("file://"))) { (Some(end), Some(start)) => format!("{}{{r}}{}", &a[..start], &a[end + "lenz-reporter-".len() + 12..]), _ => a }
        }).collect()
    }

    #[test]
    fn the_report_asks_each_runner_its_own_way() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("my shop");
        for tool in ["vitest", "jest"] { put(&root, &format!("node_modules/.bin/{tool}"), "") }
        put(&root, "node_modules/tsx/package.json", "{}");
        let bin = programs(&["node", "bun"]);
        let env = Env { vars: vec![("PATH".into(), bin.path().to_str().unwrap().into())], own: None, ..Env::default() };
        let report = Report { cache: d.path().join("my cache"), file: d.path().join("my run.jsonl") };
        let target = |kind: Kind, file: &str, name: Option<(&str, bool)>| Target { selector: name.map(|(n, inside)| if inside { Selector::Class(n.into()) } else { Selector::Method(n.into()) }), ..Target::whole(root.join(file), kind) };
        let run = |kind: Kind, targets: &[(&str, Option<(&str, bool)>)]| {
            let targets: Vec<Target> = targets.iter().map(|(f, n)| target(kind, f, *n)).collect();
            let mut plan = (kind.tests.unwrap().plan)(&targets, &root, &env).unwrap();
            (kind.tests.unwrap().report)(&mut plan, &report).unwrap();
            assert_eq!(plan.env.iter().any(|(k, v)| k == "LENZ_TEST_REPORT" && *v == *report.file), kind != &BUN_TEST);
            (words(&plan, &report), plan)
        };
        let one = Some(("Cart › adds", false));
        let picked = "^ ?Cart(?: > | › | )adds$";
        let (args, plan) = run(&VITEST, &[("src/a.test.ts", one)]);
        assert_eq!(args, ["run", "src/a.test.ts", "-t", picked, "--reporter=default", "--includeTaskLocation", "--reporter={r}/lenz_vitest.cjs"]);
        assert_eq!((plan.label.as_str(), plan.program), ("Vitest: Cart › adds", root.join("node_modules/.bin/vitest").into()));
        assert_eq!(plan.debugged, ["--testTimeout=0", "--hookTimeout=0"]);
        let (args, plan) = run(&JEST, &[("src/a.test.ts", None), ("b.test.js", None), ("b.test.js", None)]);
        assert_eq!(args, ["--runTestsByPath", "src/a.test.ts", "b.test.js", "--reporters=default", "--testLocationInResults", "--reporters={r}/lenz_jest.cjs"]);
        assert_eq!((plan.label.as_str(), plan.debugged), ("Jest: 2 files", vec!["-i".into(), "--testTimeout=2147483647".into()]));
        // Node takes no option after a file, and knows a test of an older version by its own title.
        let (args, plan) = run(&NODE_TEST, &[("src/a.test.ts", one), ("src/a.test.ts", Some(("Cart", true)))]);
        assert_eq!(args, ["--test", "--import", "tsx", &format!("--test-name-pattern={picked}"), "--test-name-pattern=^ ?adds$", "--test-name-pattern=^ ?Cart(?:$| > | › | )", "--test-reporter=spec", "--test-reporter-destination=stdout",
            "--test-reporter={r}/lenz_node.cjs", "--test-reporter-destination=stderr", "--enable-source-maps", "./src/a.test.ts"]);
        assert_eq!((plan.label.as_str(), plan.args.get(plan.own).unwrap().to_str()), ("Node tests: 2 tests", Some("./src/a.test.ts")));
        assert!(plan.args.iter().any(|a| a.to_string_lossy().starts_with("--test-reporter=file://") && a.to_string_lossy().contains("my%20cache")), "{:?}", plan.args);
        assert_eq!(run(&NODE_TEST, &[("b.test.js", None)]).0.iter().filter(|a| a.contains("tsx") || a.contains("maps")).count(), 0);
        let (args, plan) = run(&BUN_TEST, &[("src/a.test.ts", one)]);
        assert_eq!(args, ["test", "./src/a.test.ts", "-t", picked, "--reporter=junit", "--reporter-outfile={f}.xml"]);
        let Some(Tap::Bun(tap)) = plan.tap else { panic!() };
        assert_eq!((tap.file, tap.names, tap.files, tap.cwd), (report.file.clone(), vec!["Cart › adds".to_owned()], vec!["src/a.test.ts".to_owned()], root.clone()));
        // Those too old for a reporter, and arguments that choose their own.
        for (tool, version, said) in [("vitest", "2.1.9", "live results need Vitest 3 or newer, and this project has 2.1.9"), ("jest", "26.6.3", "live results need Jest 27 or newer, and this project has 26.6.3")] {
            put(&root, &format!("node_modules/{tool}/package.json"), &format!("{{\"version\": \"{version}\"}}"));
            let kind: Kind = if tool == "vitest" { &VITEST } else { &JEST };
            let mut plan = (kind.tests.unwrap().plan)(&[target(kind, "a.test.js", None)], &root, &env).unwrap();
            let args = plan.args.clone();
            assert_eq!((kind.tests.unwrap().report)(&mut plan, &report), Err(said.to_owned()));
            assert_eq!(plan.args, args, "the run is as it was");
        }
        for (kind, own) in [(&NODE_TEST as Kind, "--test-reporter=dot"), (&BUN_TEST, "--reporter=dots")] {
            let mut plan = (kind.tests.unwrap().plan)(&[target(kind, "a.test.js", None)], &root, &env).unwrap();
            plan.args.insert(1, own.into());
            assert_eq!((kind.tests.unwrap().report)(&mut plan, &report), Err(OWN_REPORTER.to_owned()));
        }
        // A project's own stays beside Lenz's.
        put(&root, "node_modules/vitest/package.json", r#"{"version": "5.0.1"}"#);
        let mut plan = (VITEST_TESTS.plan)(&[target(&VITEST, "a.test.js", None)], &root, &env).unwrap();
        plan.args.push("--reporter=dot".into());
        (VITEST_TESTS.report)(&mut plan, &report).unwrap();
        assert_eq!(words(&plan, &report), ["run", "a.test.js", "--reporter=dot", "--includeTaskLocation", "--reporter={r}/lenz_vitest.cjs"]);
    }

    #[test]
    fn tests_run_where_their_runner_is_set_up() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        for (file, text) in [("package.json", "{\"jest\": {}}"), ("vitest.config.ts", ""), ("a/package.json", "{}"), ("a/jest.config.json", "{}"), ("a/b/package.json", "{}"), ("a/b/src/x.test.ts", ""), ("c/x.test.ts", "")] { put(root, file, text) }
        let at = |kind: Kind, file: &str| (kind.tests.unwrap().home)(&root.join(file), Some(root)).strip_prefix(root).unwrap().to_str().unwrap().to_owned();
        assert_eq!([&VITEST as Kind, &JEST, &NODE_TEST, &BUN_TEST].map(|k| at(k, "a/b/src/x.test.ts")), ["", "a", "a/b", "a/b"]);
        assert_eq!([&VITEST as Kind, &JEST, &NODE_TEST].map(|k| at(k, "c/x.test.ts")), ["", "", ""]);
        assert_eq!((JEST_TESTS.home)(Path::new("/nowhere/x.test.ts"), None), Path::new("/nowhere"));
    }
}
