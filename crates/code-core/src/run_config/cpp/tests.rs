//! C++ tests: GoogleTest's and Catch2's, run by the CMake program that has their file.

use std::{ffi::OsString, path::Path};

use lenz_content::highlight::{Language, TestStyle, Want, parse_with};

use super::{BUILD_DIR, Built, CMAKE_ARGS, GROUP, SHELL, cmake, compiled, extension, header, script, shown, targets};
use crate::{run_config::{Env, Tests, frameworks::{CWD, ENV, Field, Framework, Icon, Input, NAME, NewTests, Part, Source, args}}, test_report::{CppCase, CppTap, Tap, cpp::fresh}, test_run::{Plan, Selector, Target}, test_scaffold::NewTest};

pub static CPP_TEST: Framework = Framework {
    id: "cpp-test",
    label: "C++ Tests",
    heading: "C++ Tests",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("target", "Target", "all test programs when empty", Input::Choice { usual: &[], more: |place| targets(place, true) }, Part::What),
        Field::new("test", "Test name", "CartTest.* (GoogleTest), \"prices*\" or [cart] (Catch2)", Input::Text, Part::What), args("Test arguments"), ENV, CMAKE_ARGS, BUILD_DIR, CWD],
    line: |c| format!("cmake --build … && {}{}", c.text("target").unwrap_or("all test programs"), c.text("test").map(|t| format!(", tests {t}")).unwrap_or_default()),
    plan: |c, place| {
        let (what, wanted) = c.text("target").map_or(("tests", "-"), |t| ("target", t));
        let project = Built::of(c, place)?;
        let mut plan = place.starts(c, SHELL.into(), project.args("cmake", what, wanted));
        if let Some(test) = c.text("test") { plan.env.extend([(GTEST.into(), test.into()), (CATCH.into(), test.into())]) }
        plan.tap = Some(Tap::Cpp(CppTap { cwd: project.top.clone(), ..CppTap::default() }));
        Ok(plan)
    },
    tests: Some(&TESTS),
};

/// What chooses tests of each library, as the script reads it.
const GTEST: &str = "LENZ_GTEST";
const CATCH: &str = "LENZ_CATCH";
/// The most of either: Linux starts no program with a variable of 128 KiB.
const FILTER: usize = 100_000;
/// The most files whose tests are read for a run, which the window waits for.
const FILES: usize = 200;

static TESTS: Tests = Tests {
    file: |rel| compiled(rel) && extension(rel) != "c" && holds_tests(rel),
    left_out: |_| false,
    home: |file, stop| {
        let own = file.parent().unwrap_or(file);
        cmake::top(own, stop.unwrap_or_else(|| own.ancestors().last().unwrap_or(own))).unwrap_or_else(|| stop.unwrap_or(own).to_path_buf())
    },
    // GoogleTest's with several values or types have no name of their own.
    select: |_, test| Some(if test.item.style == TestStyle::GoogleTest && test.item.method.is_none() { Selector::Class(test.item.name.clone()) } else { Selector::Method(test.item.name.clone()) }),
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    covers: |c| ["target", "test"].iter().all(|key| c.text(key).is_none()).then(|| (".".to_owned(), true, None)),
    within,
    exact: true,
    report: |plan, report| {
        if plan.args.iter().skip(4).any(|a| { let a = a.to_string_lossy(); a.starts_with("--gtest_output") || a.starts_with("--reporter") || a == "-r" || a == "-o" }) { return Err("its arguments choose their own reporter".into()) }
        let Some(Tap::Cpp(tap)) = &mut plan.tap else { return Ok(()) };
        let mut folder = report.file.clone().into_os_string();
        folder.push(".d");
        fresh(Path::new(&folder)).map_err(|e| format!("{e}: {}", folder.to_string_lossy()))?;
        plan.env.push(("LENZ_RESULTS".into(), folder.clone()));
        (tap.file, tap.folder) = (report.file.clone(), folder.into());
        Ok(())
    },
    starts: None,
};

/// Whether a file at this path holds tests or helps them: its name says so, or that of a folder it is in.
pub(super) fn holds_tests(path: &str) -> bool {
    if !compiled(path) && !header(path) { return false }
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.split('.').next().unwrap_or(name);
    // `latest.cpp` and `contest.cpp` are none: a word begins with a capital, or after a mark.
    let mut words = stem.split(['_', '-']).flat_map(|w| w.split_inclusive(char::is_lowercase).fold(Vec::<String>::new(), |mut all, part| {
        if part.chars().next().is_some_and(char::is_uppercase) || all.is_empty() { all.push(part.to_owned()) } else if let Some(last) = all.last_mut() { last.push_str(part) }
        all
    }));
    let word = |w: &str| { let w = w.to_ascii_lowercase(); matches!(w.as_str(), "test" | "tests" | "unittest" | "unittests" | "gtest") };
    words.any(|w| word(&w)) || dirs.split('/').any(|d| d.split(['_', '-']).any(word)) || name.contains(".test.") || name.contains(".t.")
}

/// Whether a file of this name and text has tests to run.
pub(super) fn has_tests(path: &str, text: &str) -> bool {
    holds_tests(path) && ["gtest/", "gmock/", "catch2/", "catch.hpp"].iter().any(|include| text.contains(include))
}

/// Whether the result or test `name` is `of`, or one of those that `of` is run as: GoogleTest writes what a test runs with
/// around its names (`Some/Sizes.Small/2` of `Sizes.Small`, `Typed/0.Zero` of `Typed.Zero`), Catch2 after a title.
pub(crate) fn within(name: &str, of: &str) -> bool {
    if name == of || name.strip_prefix(of).is_some_and(|rest| rest.starts_with(" - ")) { return true }
    let (Some((suite, test)), Some((of_suite, of_test))) = (name.rsplit_once('.'), of.rsplit_once('.')) else { return false };
    test.split('/').next() == Some(of_test) && suite.split('/').any(|part| part == of_suite)
}

/// The command that runs `targets`, tests of the project in `home`, in every program that has their files.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    if !home.join(cmake::MANIFEST).is_file() { return Err("Lenz runs C++ tests by CMake, and there is no CMakeLists.txt for them".into()) }
    let (mut files, mut cases, mut google, mut catch, mut whole) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), targets.len() > FILES);
    for target in targets {
        let rel = target.file.strip_prefix(home).unwrap_or(&target.file).to_string_lossy().into_owned();
        let own = if whole || files.contains(&rel) { Vec::new() } else { file_tests(&target.file) };
        match &target.selector {
            Some(Selector::Method(name) | Selector::Example(name)) => { google.push(name.clone()); catch.extend(titled(name)) }
            Some(Selector::Class(name)) => google.extend(several(name)),
            _ if own.is_empty() => whole = true,
            _ => for (style, case, alone) in &own {
                match (style, alone) {
                    (TestStyle::GoogleTest, true) => google.push(case.name.clone()),
                    (TestStyle::GoogleTest, false) => google.extend(several(&case.name)),
                    (_, true) => catch.extend(titled(&case.name)),
                    // It runs only when it is asked for.
                    _ => {}
                }
            },
        }
        cases.extend(own.into_iter().map(|(_, case, _)| case));
        if !files.contains(&rel) { files.push(rel) }
    }
    // A file whose tests only a macro of the project's knows is run with all that its program has, as are too many tests to name.
    if whole || [&google, &catch].iter().any(|all| all.iter().map(|n| n.len() + 1).sum::<usize>() > FILTER) { google.clear(); catch.clear() }
    let what = match targets {
        [Target { selector: Some(Selector::Method(name) | Selector::Example(name) | Selector::Class(name)), .. }] => name.clone(),
        [_] => files.first().cloned().unwrap_or_default(),
        _ if targets.iter().all(|t| t.selector.is_none()) => format!("{} files", files.len()),
        _ => format!("{} tests", targets.len()),
    };
    let folder = shown(&cmake::build_folder(home), home);
    let args = script("cmake", [".".to_owned(), folder, String::new(), "files".into(), files.join(";")])?;
    let mut vars: Vec<(OsString, OsString)> = env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect();
    if !google.is_empty() || !catch.is_empty() {
        // One of another library's is none here, and nothing would mean all of them.
        let filter = |all: Vec<String>, by: &str| if all.is_empty() { "-".to_owned() } else { all.join(by) };
        // A disabled test runs when it is the one that is asked for.
        if let [Target { selector: Some(Selector::Method(name) | Selector::Class(name)), .. }] = targets && name.contains("DISABLED_") { vars.push(("GTEST_ALSO_RUN_DISABLED_TESTS".into(), "1".into())) }
        vars.extend([(GTEST.into(), filter(google, ":").into()), (CATCH.into(), filter(catch, ",").into())]);
    }
    let tap = Some(Tap::Cpp(CppTap { cwd: home.to_path_buf(), cases, ..CppTap::default() }));
    Ok(Plan { cwd: home.to_path_buf(), program: SHELL.into(), args, env: vars, label: format!("{}: {what}", CPP_TEST.label), from: GROUP.from(env), tap, build: None, start: None, own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None })
}

/// The tests that `names`, of a run that asked for no file, are in the project in `home`.
pub(crate) fn places(home: &Path, names: &[&str]) -> Vec<CppCase> {
    let files = ignore::WalkBuilder::new(home).build().flatten().map(|e| e.into_path());
    let mut found: Vec<CppCase> = Vec::new();
    for file in files.filter(|f| f.strip_prefix(home).is_ok_and(|rel| holds_tests(&rel.to_string_lossy())) && f.is_file()).take(FILES * 10) {
        if names.iter().all(|n| found.iter().any(|c| within(n, &c.name))) { break }
        found.extend(file_tests(&file).into_iter().map(|(_, case, _)| case).filter(|c| names.iter().any(|n| within(n, &c.name))));
    }
    found
}

/// The tests that a file holds itself, each with its library and whether it has one name.
fn file_tests(file: &Path) -> Vec<(TestStyle, CppCase, bool)> {
    let text = std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let tests = parse_with(Language::Cpp, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests);
    tests.into_iter().flat_map(|t| t.items).map(|t| (t.style, CppCase { name: t.name, file: file.to_path_buf(), line: t.first_line + 1 }, t.method.is_some())).collect()
}

/// GoogleTest's patterns for a test that runs once for each of several values, or types, or both.
fn several(name: &str) -> Vec<String> {
    let (suite, test) = name.split_once('.').unwrap_or((name, "*"));
    vec![format!("*/{suite}.{test}/*"), format!("{suite}.{test}/*"), format!("{suite}/*.{test}"), format!("*/{suite}/*.{test}")]
}

/// Catch2's words for a test, also where it runs once for each of several types (`typed - int`).
fn titled(title: &str) -> [String; 2] { let title = escaped(title); [format!("\"{title}\""), format!("\"{title} - *\"")] }

fn escaped(title: &str) -> String {
    title.chars().flat_map(|c| [matches!(c, '\\' | ',' | '[' | ']' | '"' | '*').then_some('\\'), Some(c)]).flatten().collect()
}

pub(super) static NEW_TESTS: NewTests = NewTests {
    named: |path| compiled(path) && extension(path) != "c" && holds_tests(path),
    refusal: "A C++ test's name has the word test in it, or it is in a folder tests",
    propose: new_test,
    placed: None,
};

/// A test file as the project's others are: beside the source or in their folder, with their library.
fn new_test(source: &Source) -> Option<NewTest> {
    let path = source.root.join(source.rel);
    let top = cmake::top(path.parent()?, source.root).unwrap_or_else(|| source.root.to_path_buf());
    let base = top.strip_prefix(source.root).ok()?.to_string_lossy().into_owned();
    let base = if base.is_empty() { base } else { base + "/" };
    let (dir, name) = source.rel.rsplit_once('/').map_or(("", source.rel), |(d, n)| (d, n));
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let others: Vec<&str> = source.files.iter().map(|f| &**f).filter(|f| f.starts_with(&base) && (NEW_TESTS.named)(f)).take(200).collect();
    let texts = || others.iter().take(20).filter_map(|f| std::fs::read_to_string(source.root.join(f)).ok());
    let library = |text: &str| if text.contains("catch2/") || text.contains("catch.hpp") { Some(true) } else if text.contains("gtest/") || text.contains("gmock/") { Some(false) } else { None };
    let catch = texts().find_map(|t| library(&t)).unwrap_or_else(|| std::fs::read_to_string(top.join(cmake::MANIFEST)).is_ok_and(|t| t.contains("Catch2") && !t.contains("GTest")));
    let ends = if extension(source.rel).starts_with('h') || extension(source.rel) == "c" { others.first().map_or("cpp", |f| extension(f)) } else { extension(source.rel) };
    // `cart_test.cpp`, `test_cart.cpp`, `CartTest.cpp`.
    let named = |f: &&str| { let name = f.rsplit('/').next().unwrap_or(f); name.rsplit_once('.').map(|(s, _)| s.to_owned()) };
    let named: Vec<String> = others.iter().filter_map(named).collect();
    let file = if named.iter().any(|s| s.starts_with("test_")) { format!("test_{stem}.{ends}") }
        else if let Some(end) = ["_test", "_tests", "_unittest", "Test", "Tests", "-test", ".test"].iter().find(|end| named.iter().any(|s| s.ends_with(*end))) { format!("{stem}{end}.{ends}") }
        else { format!("{stem}_test.{ends}") };
    // The folder of tests, else beside the source when others are, else a new folder.
    let folder = others.iter().find_map(|f| {
        let mut path = String::new();
        for part in f.rsplit_once('/')?.0.split('/') {
            path.push_str(part);
            if part.split(['_', '-']).any(|w| matches!(w.to_ascii_lowercase().as_str(), "test" | "tests" | "unittest" | "unittests")) { return Some(path) }
            path.push('/');
        }
        None
    });
    let folder = folder.unwrap_or_else(|| if others.is_empty() { format!("{base}tests") } else { dir.to_owned() });
    let path = if folder.is_empty() { file } else { format!("{folder}/{file}") };
    // The header of the same name, as others include it.
    let own = source.files.iter().map(|f| &**f).filter(|f| header(f) && f.starts_with(&base)).find(|f| f.rsplit('/').next().and_then(|n| n.rsplit_once('.')).is_some_and(|(s, _)| s == stem));
    let include = own.map(|f| ["include/", "src/"].iter().find_map(|d| f.strip_prefix(&base)?.strip_prefix(d)).unwrap_or_else(|| f.rsplit('/').next().unwrap_or(f))).map(|f| format!("\n#include \"{f}\"\n")).unwrap_or_default();
    let suite: String = stem.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| { let mut c = w.chars(); c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect()) }).collect();
    let (before, after) = if catch { (format!("#include <catch2/catch_test_macros.hpp>\n{include}\nTEST_CASE(\""), "\") {\n}\n") } else { (format!("#include <gtest/gtest.h>\n{include}\nTEST({suite}Test, "), ") {\n}\n") };
    Some(NewTest { path, caret: before.len(), text: format!("{before}{after}") })
}
