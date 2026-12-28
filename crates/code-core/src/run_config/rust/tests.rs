//! Rust's tests: what `cargo test` runs, and the command that runs some of them.

use std::{collections::HashSet, ffi::OsString, path::Path};

use lenz_content::highlight::{Language, Want, parse_with};

use super::{CARGO_ARGS, GROUP, NO_MANIFEST, PACKAGE, cargo, cargo_in, manifest::{self, MANIFEST, Program, ProgramKind, Workspace, workspace}, words};
use crate::{run_config::{Starts, Configuration, Env, Here, Tests, nearest, frameworks::{CWD, ENV, Field, Framework, Icon, Input, NAME, Part, args}}, test_report::{CargoTap, Tap, cargo::documented}, test_run::{Plan, Report, Selector, Target}};

pub static CARGO_TEST: Framework = Framework {
    id: "cargo-test",
    label: "cargo test",
    heading: "cargo test",
    icon: Icon::Tests,
    fields: &[NAME, PACKAGE, Field::new("target", "Target", "lib, bin NAME, test NAME or example NAME", Input::Choice { usual: &["lib"], more: |place| targets(place) }, Part::What),
        Field::new("test", "Test name", "cart::tests::adds, or a part of names", Input::Text, Part::What), args("Test arguments"), ENV, CARGO_ARGS, CWD],
    line: |c| {
        let mut all = chosen(c).unwrap_or_default();
        all.extend(c.list("cargo_args").iter().cloned());
        if c.text("test").is_some() || !c.args.is_empty() { all.push("--".into()) }
        all.extend(c.text("test").map(str::to_owned));
        format!("cargo test{}", words(&all))
    },
    plan: |c, place| {
        let mut args: Vec<OsString> = vec!["test".into()];
        let own = c.list("cargo_args");
        let says = |options: &[&str]| own.iter().any(|a| options.iter().any(|o| a == o || a.strip_prefix(o).is_some_and(|rest| rest.starts_with('='))));
        if c.text("package").is_none() && !says(&["-p", "--package", "--workspace", "--all"]) && workspace(&place.cwd, &place.root).is_some_and(|ws| ws.several && ws.dir == place.cwd) { args.push("--workspace".into()) }
        args.extend(chosen(c)?.into_iter().map(OsString::from));
        if !says(&[ALL]) { args.push(ALL.into()) }
        args.extend(own.iter().map(OsString::from));
        // What follows goes to the tests, not to Cargo.
        if c.text("test").is_some() || !c.args.is_empty() { args.push("--".into()) }
        args.extend(c.text("test").map(OsString::from));
        Ok(Plan { start: Some(1), ..place.starts(c, cargo(c, place)?.into(), args) })
    },
    tests: Some(&TESTS),
};

static TESTS: Tests = Tests {
    file: |rel| rel.ends_with(".rs"),
    left_out: |_| false,
    home: |file, stop| {
        let own = file.parent().unwrap_or(file);
        own.ancestors().take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| d.join(MANIFEST).is_file()).unwrap_or(own).to_path_buf()
    },
    select: |_, test| Some(if test.item.method.is_some() { Selector::Method(test.item.name.clone()) } else { Selector::Class(test.item.name.clone()) }),
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    // A name, a program and a package do not say in which files.
    covers: |c| ["package", "target", "test"].iter().all(|key| c.text(key).is_none()).then(|| (".".to_owned(), true, None)),
    within: |name, of| crate::test_results::within(name, of, &[':']),
    exact: true,
    report: |plan, report| {
        plan.tap = Some(Tap::Cargo(Box::new(tap(plan, report).ok_or(NO_MANIFEST)?)));
        Ok(())
    },
    starts: Some(Starts { row: "cargo test starts with", shown: |_, _| Some("cargo test".to_owned()), beside: false }),
};

/// Programs of a workspace, by package and program.
type Programs = Vec<(usize, usize)>;

/// The programs that `cargo test` runs for `plan`, and whether its options name them.
pub(in crate::run_config) fn tested(plan: &Plan) -> Option<(Workspace, Programs, bool)> {
    let args: Vec<_> = plan.args.iter().map(|a| a.to_string_lossy()).take_while(|a| a != "--").collect();
    let after = |options: &[&str]| args.iter().zip(args.iter().skip(1)).filter(|(o, _)| options.iter().any(|own| o == own)).map(|(_, name)| &**name).collect::<Vec<_>>();
    let packages = after(&["-p", "--package"]);
    // One package needs only its own manifest.
    let workspace = match packages.as_slice() {
        [name] => manifest::alone(&plan.cwd).filter(|ws| ws.package(name).is_some()),
        _ => None,
    }.or_else(|| workspace(&plan.cwd, plan.cwd.ancestors().last()?))?;
    // In a package's folder Cargo takes that package alone, in a workspace's without one all of them.
    let own = nearest(&plan.cwd, plan.cwd.ancestors().last()?, |d| d.join(MANIFEST).is_file());
    let all = args.iter().any(|a| a == "--workspace" || a == "--all") || !workspace.packages.iter().any(|p| Some(&p.dir) == own.as_ref());
    let of = |wanted: &dyn Fn(&Program) -> bool| -> Programs {
        workspace.packages.iter().enumerate().filter(|(_, p)| if packages.is_empty() { all || Some(&p.dir) == own.as_ref() } else { packages.contains(&p.name.as_str()) })
            .flat_map(|(i, p)| p.programs.iter().enumerate().map(move |(j, p)| ((i, j), p))).filter(|(_, p)| wanted(p)).map(|(at, _)| at).collect()
    };
    let named = of(&|p| match p.kind { ProgramKind::Lib => args.iter().any(|a| a == "--lib"), kind => after(&[&format!("--{}", kind.word())]).contains(&p.name.as_str()) });
    let all = if named.is_empty() { of(&|p| p.tested) } else { Vec::new() };
    Some(if named.is_empty() { (workspace, all, false) } else { (workspace, named, true) })
}

/// How the text of `plan`'s run becomes its report.
fn tap(plan: &Plan, report: &Report) -> Option<CargoTap> {
    let (workspace, programs, named) = tested(plan)?;
    let mut inner = plan.args.iter().skip_while(|a| *a != "--");
    let set = |name: &str| plan.env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| std::env::var_os(name)).is_some_and(|v| v != "0");
    let captured = !inner.any(|a| a == "--nocapture" || a == "--no-capture") && !set("RUST_TEST_NOCAPTURE");
    Some(CargoTap { file: report.file.clone(), workspace, only: match programs.as_slice() { [one] if named => Some(*one), _ => None }, captured })
}

const COMMON: &str = "This file is part of other test programs: run one of those";
pub(crate) const UNTESTED: &str = "cargo test does not run tests in this file";
const NONE: &str = "No tests in this file";

/// What Create Test adds to a file: the caret goes where the test's name is written.
pub(super) static MODULE: Here = Here { refusal: takes_no_module, name: "mod tests", text: MODULE_TEXT, caret: 63 };
const MODULE_TEXT: &str = "#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn () {\n    }\n}\n";

/// Why `file` is not one to have a module of tests, as its package has it.
fn takes_no_module(file: &Path, root: &Path) -> Option<&'static str> {
    let ws = manifest::alone(&nearest(file.parent()?, root, |d| d.join(MANIFEST).is_file())?)?;
    let home = ws.home(file)?;
    let beside = home.program.map_or_else(|| home.package.beside(file), |p| vec![p]);
    if beside.iter().any(|p| p.kind == ProgramKind::Test) { return Some("This file is a test") }
    (!beside.iter().any(|p| p.tested)).then_some(UNTESTED)
}

/// The command that runs `targets`, tests of the package in `home`.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let ws = manifest::alone(home).ok_or(NO_MANIFEST)?;
    let package = ws.packages.first().ok_or(NO_MANIFEST)?;
    let chosen = Chosen::of(targets, &ws)?;
    let mut args: Vec<OsString> = ["test", "-p", &package.name].map(OsString::from).to_vec();
    // Cargo runs the documentation's tests alone, or with all the others.
    match chosen.names.iter().filter(|(name, _)| documented(name)).count() {
        0 => for p in &chosen.programs { args.extend(option(p).into_iter().map(OsString::from)) },
        n if n == chosen.names.len() => args.push("--doc".into()),
        _ => {}
    }
    args.push(ALL.into());
    if !chosen.names.is_empty() {
        args.push("--".into());
        if chosen.names.iter().all(|(_, whole)| *whole) { args.push("--exact".into()) }
        args.extend(chosen.names.iter().map(|(name, _)| OsString::from(name)));
    }
    let what = match (targets, chosen.names.as_slice()) {
        ([t], [(name, _)]) if t.selector.is_some() => name.trim_end_matches(':').to_owned(),
        ([t], _) => t.file.strip_prefix(home).unwrap_or(&t.file).to_string_lossy().into_owned(),
        _ if targets.iter().all(|t| t.selector.is_none()) => format!("{} files", targets.len()),
        _ => format!("{} tests", targets.len()),
    };
    let label = format!("{}: {what}", CARGO_TEST.label);
    Ok(Plan { cwd: home.to_path_buf(), program: cargo_in(&env.vars)?.into(), args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label, from: GROUP.from(env), tap: None, build: None, start: Some(1), own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None })
}

/// How Cargo is told to test `program`.
fn option(program: &Program) -> Vec<String> {
    let option = format!("--{}", program.kind.word());
    if program.kind == ProgramKind::Lib { vec![option] } else { vec![option, program.name.clone()] }
}

/// What some targets are in Cargo's words.
#[derive(Debug, PartialEq)]
struct Chosen<'a> {
    /// The programs that hold them.
    programs: Vec<&'a Program>,
    /// Their names, each with whether it is one test's whole name, not a part of several; none for all of those programs' tests.
    names: Vec<(String, bool)>,
}

impl<'a> Chosen<'a> {
    fn of(targets: &[Target], ws: &'a Workspace) -> Result<Self, String> {
        let (mut why, mut paths) = (None, manifest::Paths::default());
        let mut places: Vec<(&Target, Vec<&Program>, String)> = Vec::new();
        for target in targets {
            match place(target, ws, &mut paths, targets.len() > 1) {
                Ok((programs, module)) => places.push((target, programs, module)),
                Err(e) => why = why.or(Some(e)),
            }
        }
        if let (true, Some(why)) = (places.is_empty(), why) { return Err(why.into()) }
        let programs = ws.packages.iter().flat_map(|p| &p.programs).filter(|p| places.iter().any(|(_, of, _)| of.contains(p))).collect();
        // A program runs whole for its first file when it has no others, or some of them run too.
        let whole = |p: &Program| {
            let files = || places.iter().filter(|(t, of, _)| t.selector.is_none() && of.contains(&p)).map(|(t, ..)| &t.file);
            files().any(|f| *f == p.root) && (files().any(|f| *f != p.root) || !manifest::has_modules(&text(&p.root)))
        };
        let documentation = |t: &Target| matches!(&t.selector, Some(Selector::Method(name)) if documented(name));
        if places.iter().any(|(t, ..)| t.selector == Some(Selector::Package)) {
            // Beside a whole program, one of the documentation runs only with everything.
            let programs = if places.iter().any(|(t, ..)| documentation(t)) { Vec::new() } else { programs };
            return Ok(Self { programs, names: Vec::new() });
        }
        if places.iter().all(|(t, of, _)| t.selector.is_none() && of.iter().all(|p| whole(p))) {
            return Ok(Self { programs, names: Vec::new() });
        }
        let mut names: Vec<(String, bool)> = Vec::new();
        for (target, _, module) in &places {
            let within = |name: &str| if module.is_empty() { name.to_owned() } else { format!("{module}::{name}") };
            match &target.selector {
                Some(Selector::Method(name)) if documented(name) => names.push((name.clone(), false)),
                Some(Selector::Method(name)) => names.push((within(name), true)),
                Some(Selector::Class(name)) => names.push((format!("{}::", within(name)), false)),
                _ if module.is_empty() => names.extend(own_tests(text(&target.file))),
                _ => names.push((format!("{module}::"), false)),
            }
        }
        // What a module's name covers is not named again.
        let modules: Vec<String> = names.iter().filter(|(_, whole)| !whole).map(|(name, _)| name.clone()).collect();
        let mut seen = HashSet::new();
        names.retain(|(name, _)| seen.insert(name.clone()) && !modules.iter().any(|m| m != name && name.starts_with(m.as_str())));
        if names.is_empty() { return Err(NONE.into()) }
        Ok(Self { programs, names })
    }
}

/// The programs that may hold `target`, and its file's module in them. With `others`, those that `cargo test` runs by itself.
fn place<'a>(target: &Target, ws: &'a Workspace, paths: &mut manifest::Paths, others: bool) -> Result<(Vec<&'a Program>, String), &'static str> {
    let home = ws.home_by(&target.file, paths).ok_or(NO_MANIFEST)?;
    let mut programs = match home.program {
        Some(program) => vec![program],
        // Neither the library nor the binary says that it is its own: it is run in both.
        None => {
            let beside = home.package.beside(&target.file);
            if beside.iter().any(|p| p.kind == ProgramKind::Test) { return Err(COMMON) }
            beside
        }
    };
    if others { programs.retain(|p| p.tested) }
    if programs.is_empty() { return Err(UNTESTED) }
    Ok((programs, home.module))
}

fn text(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap_or_default()
}

/// The tests and modules with tests that `text` holds itself, as names for the command.
fn own_tests(text: String) -> Vec<(String, bool)> {
    let tests = parse_with(Language::Rust, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests);
    // A test with cases is several, each with its own name after the function's.
    tests.into_iter().flat_map(|t| t.items).filter(|t| t.parent.is_none()).map(|t| if t.method.is_some() { (t.name, true) } else { (format!("{}::", t.name), false) }).collect()
}

/// Else Cargo leaves out the test programs after one that failed.
const ALL: &str = "--no-fail-fast";

/// The package and the program whose tests run, as Cargo's options.
fn chosen(c: &Configuration) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = c.text("package").into_iter().flat_map(|p| ["-p".to_owned(), p.to_owned()]).collect();
    match c.text("target").map(|t| t.split_whitespace().collect::<Vec<_>>()).as_deref() {
        None => {}
        Some(["lib"]) => args.push("--lib".into()),
        Some([kind @ ("bin" | "test" | "example"), name]) => args.extend([format!("--{kind}"), (*name).to_owned()]),
        Some(_) => return Err("Target is lib, bin NAME, test NAME or example NAME".into()),
    }
    Ok(args)
}

/// The programs `cargo test` runs besides the libraries, as the form names them.
fn targets(place: &crate::run_config::Place) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for p in workspace(&place.cwd, &place.root).into_iter().flat_map(|ws| ws.packages).flat_map(|p| p.programs).filter(|p| p.tested) {
        if p.kind == ProgramKind::Lib { continue }
        let name = format!("{} {}", p.kind.word(), p.name);
        if !all.contains(&name) { all.push(name) }
    }
    all
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::javascript::fixture::{programs, put};

    const TESTED: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n";

    /// A package `shop` with both kinds of program, and one beside it.
    fn shop(root: &Path) {
        put(root, "Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
        put(root, "crates/shop/Cargo.toml", "[package]\nname = \"shop\"\n");
        put(root, "crates/shop/src/lib.rs", &format!("pub mod cart;\nfn x() {{}}\n\n#[tokio::test]\nasync fn top() {{}}\n\n{TESTED}\nmod none {{\n    fn x() {{}}\n}}\n"));
        put(root, "crates/shop/src/main.rs", &format!("mod serve;\nfn main() {{}}\n{TESTED}"));
        for file in ["src/cart.rs", "src/cart/price.rs", "src/serve.rs", "src/lost.rs", "src/bin/seed.rs", "examples/demo.rs", "benches/b.rs", "tests/api.rs", "tests/pay.rs", "tests/common/mod.rs", "build.rs"] { put(root, &format!("crates/shop/{file}"), TESTED) }
        put(root, "crates/web/Cargo.toml", "[package]\nname = \"web\"\n[lib]\ntest = false\n");
        put(root, "crates/web/src/lib.rs", TESTED);
    }

    fn whole(root: &Path, file: &str) -> Target { Target::whole(root.join(file), &CARGO_TEST) }

    fn one(root: &Path, file: &str, selector: Selector) -> Target { Target { line: Some(4), selector: Some(selector), ..whole(root, file) } }

    /// What follows `cargo test`, and what the run is called.
    fn args(root: &Path, targets: &[Target]) -> Result<(String, String), String> {
        let tools = programs(&["cargo"]);
        let home = (TESTS.home)(&targets[0].file, Some(root));
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], own: None, ..Env::default() };
        let plan = test_plan(targets, &home, &env)?;
        assert_eq!((plan.args[0].to_str(), &plan.cwd), (Some("test"), &home));
        Ok((plan.args[1..].iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" "), plan.label))
    }

    #[test]
    fn a_name_picks_exactly_its_test() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        shop(root);
        let method = |n: &str| Selector::Method(n.into());
        let class = |n: &str| Selector::Class(n.into());
        let is = |a: &str, label: &str| Ok((a.to_owned(), format!("cargo test: {label}")));
        for (file, selector, expected) in [
            ("src/cart.rs", Some(method("tests::adds")), is("-p shop --lib --no-fail-fast -- --exact cart::tests::adds", "cart::tests::adds")),
            ("src/cart.rs", Some(class("tests")), is("-p shop --lib --no-fail-fast -- cart::tests::", "cart::tests")),
            ("src/cart.rs", None, is("-p shop --lib --no-fail-fast -- cart::", "src/cart.rs")),
            ("src/cart/price.rs", None, is("-p shop --lib --no-fail-fast -- cart::price::", "src/cart/price.rs")),
            // A first file has other modules below it, which are not its own.
            ("src/lib.rs", None, is("-p shop --lib --no-fail-fast -- top tests::", "src/lib.rs")),
            ("src/lib.rs", Some(method("top")), is("-p shop --lib --no-fail-fast -- --exact top", "top")),
            ("src/main.rs", None, is("-p shop --bin shop --no-fail-fast -- tests::", "src/main.rs")),
            ("src/serve.rs", Some(method("tests::adds")), is("-p shop --bin shop --no-fail-fast -- --exact serve::tests::adds", "serve::tests::adds")),
            ("src/lost.rs", Some(method("tests::adds")), is("-p shop --lib --bin shop --no-fail-fast -- --exact lost::tests::adds", "lost::tests::adds")),
            ("src/bin/seed.rs", None, is("-p shop --bin seed --no-fail-fast", "src/bin/seed.rs")),
            ("examples/demo.rs", None, is("-p shop --example demo --no-fail-fast", "examples/demo.rs")),
            ("tests/api.rs", None, is("-p shop --test api --no-fail-fast", "tests/api.rs")),
            ("tests/api.rs", Some(class("tests::cases")), is("-p shop --test api --no-fail-fast -- tests::cases::", "tests::cases")),
            // What kept a program from running.
            ("src/lib.rs", Some(Selector::Package), is("-p shop --lib --no-fail-fast", "src/lib.rs")),
            ("tests/common/mod.rs", None, Err(COMMON.into())), ("build.rs", None, Err(UNTESTED.into())), ("benches/b.rs", Some(method("tests::adds")), Err(UNTESTED.into())),
        ] {
            let file = format!("crates/shop/{file}");
            assert_eq!(args(root, &[selector.map_or_else(|| whole(root, &file), |s| one(root, &file, s))]), expected, "{file}");
        }
        assert_eq!(args(root, &[whole(root, "crates/web/src/lib.rs")]), is("-p web --lib --no-fail-fast", "src/lib.rs"));
        assert_eq!(args(root, &[whole(root, "x.rs")]), Err(NO_MANIFEST.into()));
        put(root, "crates/shop/src/lib.rs", "pub mod cart;\n");
        assert_eq!(args(root, &[whole(root, "crates/shop/src/lib.rs")]), Err(NONE.into()));
    }

    /// A first file with modules in other files names its own tests, those with cases too.
    #[test]
    fn a_first_file_runs_every_test_of_its_own() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "Cargo.toml", "[package]\nname = \"shop\"\n");
        put(root, "tests/common/mod.rs", "");
        let of = |text: &str| { put(root, "tests/api.rs", &format!("mod common;\n\n{text}")); args(root, &[whole(root, "tests/api.rs")]).unwrap().0 };
        assert_eq!(of("#[test]\nfn plain() {}\n\n#[rstest]\n#[case(1)]\n#[case(2)]\nfn cases(#[case] n: u8) {}\n"), "-p shop --test api --no-fail-fast -- plain cases::");
        assert_eq!(of("#[tokio::test(\n    flavor = \"multi_thread\"\n)]\nasync fn wide() {}\n#[test] fn short() {}\n"), "-p shop --test api --no-fail-fast -- --exact wide short");
    }

    #[test]
    fn a_file_that_a_path_names_has_its_modules_name() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        shop(root);
        let test = "#[test]\nfn adds() {}\n";
        for (file, text) in [("lib.rs", "pub mod cart;\n#[cfg(test)] #[path = \"lib_tests.rs\"] mod tests;\n"), ("lib_tests.rs", test), ("cart_tests.rs", test), ("checks/tax.rs", test),
            ("cart.rs", "#[cfg(test)]\n#[path = \"cart_tests.rs\"]\nmod tests;\n\n#[path = \"checks/tax.rs\"]\npub mod r#type;\n// #[path = \"lib_tests.rs\"]\nfn x() {}\nmod y;\n")] { put(root, &format!("crates/shop/src/{file}"), text) }
        let one = |file: &str| args(root, &[one(root, &format!("crates/shop/src/{file}"), Selector::Method("adds".into()))]).unwrap().0;
        assert_eq!(one("cart_tests.rs"), "-p shop --lib --no-fail-fast -- --exact cart::tests::adds");
        assert_eq!(one("checks/tax.rs"), "-p shop --lib --no-fail-fast -- --exact cart::r#type::adds");
        assert_eq!(one("lib_tests.rs"), "-p shop --lib --no-fail-fast -- --exact tests::adds");
        let files = ["cart_tests.rs", "checks/tax.rs", "lib_tests.rs"].map(|f| whole(root, &format!("crates/shop/src/{f}")));
        assert_eq!(args(root, &files).unwrap().0, "-p shop --lib --no-fail-fast -- cart::tests:: cart::r#type:: tests::");
        // Two that name each other are no module of any program.
        for (file, other) in [("a", "b"), ("b", "a")] { put(root, &format!("crates/shop/src/{file}.rs"), &format!("#[path = \"{other}.rs\"]\nmod m;\n{test}")) }
        assert!(one("a.rs").ends_with("m::adds"), "{}", one("a.rs"));
    }

    #[test]
    fn several_files_and_tests_are_one_command() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        shop(root);
        let files = |list: &[&str]| args(root, &list.iter().map(|f| whole(root, &format!("crates/shop/{f}"))).collect::<Vec<_>>()).map(|(a, _)| a);
        let is = |a: &str| Ok(a.to_owned());
        // A whole folder: every program that Cargo runs, and nothing named.
        assert_eq!(files(&["build.rs", "src/lib.rs", "src/cart.rs", "src/cart/price.rs", "src/main.rs", "src/serve.rs", "src/bin/seed.rs", "examples/demo.rs", "tests/api.rs", "tests/common/mod.rs"]), is("-p shop --lib --bin shop --bin seed --test api --no-fail-fast"));
        assert_eq!(files(&["src/cart.rs", "src/cart/price.rs"]), is("-p shop --lib --no-fail-fast -- cart::"));
        assert_eq!(files(&["tests/api.rs", "tests/pay.rs"]), is("-p shop --test api --test pay --no-fail-fast"));
        // A program's name is no filter, so beside others its own tests are named.
        assert_eq!(files(&["src/cart.rs", "tests/api.rs"]), is("-p shop --lib --test api --no-fail-fast -- cart:: tests::"));
        assert_eq!(files(&["examples/demo.rs", "build.rs"]), Err(UNTESTED.into()));
        let failed = [one(root, "crates/shop/src/cart.rs", Selector::Method("tests::adds".into())), one(root, "crates/shop/tests/api.rs", Selector::Method("tests::adds".into()))];
        assert_eq!(args(root, &failed), Ok(("-p shop --lib --test api --no-fail-fast -- --exact cart::tests::adds tests::adds".into(), "cargo test: 2 tests".into())));
    }

    #[test]
    fn a_files_own_tests_are_read_from_its_lines() {
        let of = |text: &str| own_tests(text.to_owned()).into_iter().map(|(n, whole)| format!("{n}{}", if whole { "!" } else { "" })).collect::<Vec<_>>();
        assert_eq!(of("#[test]\n// why\n#[ignore]\npub fn a() {\n    let x = 1;\n}\n#[inline]\nfn b() {}\nmod c {\n    mod d {\n        #[rstest]\n        fn e() {}\n    }\n}\nmod f;\nmod g {}\n#[test]\nfn r#match() {}\n"), ["a!", "c::", "r#match!"]);
        assert_eq!(of(""), Vec::<String>::new());
    }
}
