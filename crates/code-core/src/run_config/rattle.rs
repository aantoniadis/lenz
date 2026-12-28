//! Rattle's frameworks: a program (`bazel run`) and tests (`bazel test`), found in the Bazel files of its crates. Bazel is
//! what builds Rattle, and Lenz asks it nothing before a run.

use std::{ffi::OsString, path::{Path, PathBuf}};

use super::{Configuration, Origin, Value, blood::text, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, NAME, OpenFile, Part, args}, quote_arg};
use crate::semantics::provider::{Settings, find_executable, path_in};
use lenz_content::highlight::TestStyle;

pub mod bazel;
pub mod tests;

use bazel::{label, package, rules};
pub use tests::RATTLE_TEST;

pub static GROUP: Group = Group {
    name: "Rattle",
    frameworks: &[&RATTLE, &RATTLE_TEST],
    // The root of a crate, below the folder with its Bazel file: other languages have such files too.
    manifests: &["src/main.rt", "src/lib.rt"],
    file: |path| path.ends_with(".rt"),
    // Any file may hold tests.
    test_path: |path| path.ends_with(".rt"),
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Rattle).then_some(&RATTLE_TEST),
    runner: None,
    new_test: None,
    tool: None,
    environment: None,
    debugger: None,
};

pub const UNDEBUGGED: &str = "Rattle writes no line numbers into its programs, so no debugger can stop in them";

/// Options for the `bazel` command itself.
const BAZEL_ARGS: Field = Field::new("bazel_args", "Bazel options", "--jobs=4", Input::Args, Part::How);

pub static RATTLE: Framework = Framework {
    id: "rattle",
    label: "Rattle",
    heading: "Rattle",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("target", "Target", "//shop:shop, a rattle_binary", Input::Choice { usual: &[], more: |place| targets(&place.cwd, BINARY) }, Part::What).needed("It needs a target"),
        args("Program arguments"), ENV, BAZEL_ARGS, CWD],
    line: |c| format!("bazel{}{}", words(&run_args(c)), if c.args.is_empty() { "" } else { " --" }),
    plan: |c, place| {
        let mut args: Vec<OsString> = run_args(c).into_iter().map(OsString::from).collect();
        // What follows goes to the program, not to Bazel.
        if !c.args.is_empty() { args.push("--".into()) }
        Ok(place.starts(c, bazel(&c.env.iter().chain(&place.env.vars).cloned().collect::<Vec<_>>()).ok_or(NONE)?.into(), args))
    },
    tests: None,
};

/// What `bazel` is told, without what goes to the program.
fn run_args(c: &Configuration) -> Vec<String> {
    std::iter::once("run".to_owned()).chain(c.list("bazel_args").iter().cloned()).chain(c.text("target").map(str::to_owned)).collect()
}

fn words(args: &[String]) -> String {
    args.iter().map(|a| format!(" {}", quote_arg(a))).collect()
}

const NONE: &str = "Bazel is not on PATH. Install it, or set PATH among the configuration's variables";

/// The `bazel` of `env` (the first of two alike counts), or the program that fetches the right version of it.
fn bazel(env: &[(String, String)]) -> Option<PathBuf> {
    ["bazel", "bazelisk"].iter().find_map(|name| find_executable(Path::new(name), path_in(env)))
}

const BINARY: &str = "rattle_binary";
const TEST: &str = "rattle_test";

/// The labels of the rules of this kind in the package that `dir` belongs to.
fn targets(dir: &Path, kind: &str) -> Vec<String> {
    let Some((dir, file)) = package(dir) else { return Vec::new() };
    rules(&text(&file)).into_iter().filter(|r| r.kind == kind).filter_map(|r| label(&dir, &r.name)).collect()
}

/// What a crate offers: its programs, and all its tests.
fn offers(dir: &Path, _: &Path, _: &Settings) -> Vec<Configuration> {
    if !GROUP.manifests.iter().any(|m| dir.join(m).is_file()) { return Vec::new() }
    let found = |name: &str, kind, target: String| Configuration { origin: Origin::Detected, ..Configuration::new(name, kind).with("target", Value::Text(target)) };
    if package(dir).is_none_or(|(own, _)| own != dir) { return Vec::new() }
    let mut list: Vec<Configuration> = targets(dir, BINARY).into_iter().map(|t| found(t.rsplit(':').next().unwrap_or(&t), &RATTLE, t.clone())).collect();
    let tests = targets(dir, TEST);
    let one = tests.len() == 1;
    list.extend(tests.into_iter().map(|t| found(if one { RATTLE_TEST.label } else { t.rsplit(':').next().unwrap_or(&t) }, &RATTLE_TEST, t.clone())));
    list
}

/// A file runs as the first program of its package.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    if !file.path.ends_with(".rt") { return None }
    let c = Configuration::new("", &RATTLE);
    let Some((dir, _)) = file.folder else { return Some(Ok(c)) };
    let program = dir.join(file.path).parent().and_then(|dir| targets(dir, BINARY).into_iter().next());
    Some(program.map(|target| c.with("target", Value::Text(target))).ok_or("The Bazel package of this file has no rattle_binary: run its tests"))
}

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::{Env, find, for_kind, javascript::fixture::{programs, put}, parse, plan};

    const BUILD: &str = "load(\"@rattle//bazel:rules.bzl\", \"rattle_binary\", \"rattle_test\")\n\nrattle_binary(\n    name = \"cart\",\n    deps = [\"@rattle//library/std\"],\n)\n\nrattle_test(\n    name = \"cart_test\",\n    crate = \":cart\",\n)\n";

    /// Each found configuration: its name, folder, and command.
    fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, String)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.detail())).collect()
    }

    #[test]
    fn a_crate_offers_its_programs_and_tests() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "MODULE.bazel", "");
        for (file, text) in [("shop/cart/BUILD.bazel", BUILD), ("shop/cart/src/main.rt", "fn main() {}\n"), ("web/BUILD.bazel", "cc_binary(name = \"web\")\n"), ("web/src/main.cc", ""),
            ("two/BUILD", "rattle_test(name = \"a_test\", crate = \":a\")\nrattle_test(name = \"b_test\", crate = \":b\")"), ("two/src/lib.rt", ""), ("bare/src/lib.rt", "")] { put(root, file, text) }
        let shown = |list: &[(&str, &str, &str)]| list.iter().map(|(n, d, l)| ((*n).to_owned(), Some((*d).to_owned()), (*l).to_owned())).collect::<Vec<_>>();
        assert_eq!(found(root, &["shop/cart/BUILD.bazel", "shop/cart/src/main.rt", "web/BUILD.bazel", "web/src/main.cc", "two/src/lib.rt", "bare/src/lib.rt"]), shown(&[("two: a_test", "two", "bazel test //two:a_test"), ("two: b_test", "two", "bazel test //two:b_test"),
            ("shop/cart", "shop/cart", "bazel run //shop/cart:cart"), ("shop/cart: Rattle tests", "shop/cart", "bazel test //shop/cart:cart_test")]));
        // A crate that is opened by itself has the names that its workspace gives it.
        assert_eq!(found(&root.join("shop/cart"), &[]).iter().map(|(n, d, l)| (n.as_str(), d.as_deref(), l.as_str())).collect::<Vec<_>>(), [("cart", None, "bazel run //shop/cart:cart"), ("Rattle tests", None, "bazel test //shop/cart:cart_test")]);
        assert!(!find(root, ["web/BUILD.bazel", "web/src/main.cc"], &Settings::default()).has(&GROUP), "Bazel alone is not Rattle");
        std::fs::remove_file(root.join("MODULE.bazel")).unwrap();
        assert_eq!(found(root, &["shop/cart/src/main.rt"]), [], "without a workspace nothing has a name");
    }

    #[test]
    fn rattle_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        let of = |tools: &tempfile::TempDir, kind: &str, more: &str| {
            let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], ..Env::default() };
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\n{more}")).unwrap().configurations.remove(0);
            let detail = c.detail();
            plan(&c, d.path(), &env, Path::new("")).map(|p| (Path::new(&p.program).file_name().unwrap().to_string_lossy().into_owned(), p.args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join("|"), detail))
        };
        let ok = |program: &str, args: &str, line: &str| Ok((program.to_owned(), args.to_owned(), line.to_owned()));
        let bazel = programs(&["bazel", "bazelisk"]);
        assert_eq!(of(&bazel, "rattle", "target = \"//a:b\"\n"), ok("bazel", "run|//a:b", "bazel run //a:b"));
        assert_eq!(of(&bazel, "rattle", "target = \"//a:b\"\nargs = [\"--port\", \"80 80\"]\nbazel_args = [\"--jobs=2\"]\n"), ok("bazel", "run|--jobs=2|//a:b|--|--port|80 80", "bazel run --jobs=2 //a:b -- --port '80 80'"));
        assert_eq!(of(&programs(&["bazelisk"]), "rattle-test", "target = \"//a:b_test\"\nargs = [\"--nocache_test_results\"]\n"), ok("bazelisk", "test|//a:b_test|--nocache_test_results", "bazel test //a:b_test --nocache_test_results"));
        assert_eq!(of(&bazel, "rattle-test", ""), ok("bazel", "test|//...", "bazel test //..."));
        assert_eq!(of(&programs(&[]), "rattle", "target = \"//a:b\"\n"), Err(NONE.into()));
    }

    #[test]
    fn a_rattle_file_runs_as_its_packages_program_and_is_not_debugged() {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("MODULE.bazel", ""), ("cart/BUILD.bazel", BUILD), ("lib/BUILD.bazel", "rattle_library(name = \"lib\")\n")] { put(d.path(), file, text) }
        let of = |path: &str, folder| super::open_file(&OpenFile { path, text: "", manifest: false, folder }).map(|r| r.map(|c| c.detail()));
        let here = Some((d.path(), d.path()));
        assert_eq!(of("cart/src/total.rt", here), Some(Ok("bazel run //cart:cart".into())));
        assert_eq!(of("lib/src/lib.rt", here), Some(Err("The Bazel package of this file has no rattle_binary: run its tests")));
        assert_eq!((of("a.rs", here), of("cart/src/main.rt", None).is_some_and(|c| c.is_ok())), (None, true));
        for kind in GROUP.frameworks { assert_eq!(for_kind(kind, &Default::default()).err(), Some(UNDEBUGGED)) }
    }
}
