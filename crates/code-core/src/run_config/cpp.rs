//! The frameworks of C and C++: a program of a CMake project, its tests (GoogleTest, Catch2, CTest), a file that is compiled
//! by itself, and a program that any other command builds. All are built and started in their tab by one script.

use std::{ffi::OsString, path::{Path, PathBuf}};

use sha2::{Digest, Sha256};

use super::{Configuration, Origin, Value, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Made, NAME, OpenFile, Part, Place, Tool, args}, join_args, normal, quote_arg};
use crate::semantics::provider::Settings;
use lenz_content::highlight::TestStyle;

pub mod cmake;
pub mod debug;
pub mod tests;

pub use tests::CPP_TEST;

pub static GROUP: Group = Group {
    name: "C, C++",
    frameworks: &[&CMAKE, &CPP_TEST, &CTEST, &C_FILE, &C_PROGRAM],
    manifests: &[cmake::MANIFEST],
    file: |path| compiled(path) || header(path),
    test_path: |path| tests::holds_tests(path),
    offers,
    open_file,
    test: |style, _| matches!(style, TestStyle::GoogleTest | TestStyle::Catch2).then_some(&CPP_TEST),
    runner: None,
    new_test: Some(Made::File(&tests::NEW_TESTS)),
    tool: Some(Tool { program: "cmake", provider: "cpp", own: None }),
    environment: None,
    debugger: Some(&debug::LLDB),
};

const SCRIPT: &str = include_str!("../../cpp/lenz-build.sh");
/// It is written into the script: a run needs no file of Lenz's.
const FIND: &str = include_str!("../../cpp/lenz-find.cmake");

const CMAKE_ARGS: Field = Field::new("cmake_args", "CMake arguments", "-DWITH_TLS=ON", Input::Args, Part::How);
const BUILD_DIR: Field = Field::new("build_dir", "Build folder", "the one CMake was run in, or a new one", Input::Path, Part::How);

pub static CMAKE: Framework = Framework {
    id: "cmake",
    label: "CMake",
    heading: "CMake",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("target", "Target", "", Input::Choice { usual: &[], more: |place| targets(place, false) }, Part::What).or("file", "Choose a target, or a source file of one", "It runs a target or the program of a file, not both"),
        Field::new("file", "Or the program of", "src/main.cpp", Input::Path, Part::What), args("Program arguments"), ENV, CMAKE_ARGS, BUILD_DIR, CWD],
    line: |c| match (c.text("target"), c.text("file")) {
        (Some(target), _) => format!("cmake --build … --target {} && {}", quote_arg(target), quote_arg(target)),
        (None, file) => format!("cmake --build … && the program of {}", file.unwrap_or_default()),
    },
    plan: |c, place| {
        let project = Built::of(c, place)?;
        let (what, wanted) = match (c.text("target"), c.text("file")) {
            (Some(target), _) => ("target", target.to_owned()),
            (None, Some(file)) => ("files", project.path(&place.file(file))),
            (None, None) => return Err("Choose a target, or a source file of one".into()),
        };
        Ok(place.starts(c, SHELL.into(), project.args("cmake", what, &wanted)))
    },
    tests: None,
};

pub static CTEST: Framework = Framework {
    id: "ctest",
    label: "CTest",
    heading: "CTest",
    icon: Icon::Task,
    fields: &[NAME, args("CTest arguments"), ENV, CMAKE_ARGS, BUILD_DIR, CWD],
    line: |_| "ctest --output-on-failure".to_owned(),
    plan: |c, place| Ok(place.starts(c, SHELL.into(), Built::of(c, place)?.args("ctest", "-", "-"))),
    tests: None,
};

pub static C_FILE: Framework = Framework {
    id: "c-file",
    label: "C/C++ File",
    heading: "C/C++ File",
    icon: Icon::File,
    fields: &[NAME, Field::new("file", "File", "hello.cpp", Input::Path, Part::What).needed("It needs a file"), args("Program arguments"), ENV,
        Field::new("compiler_args", "Compiler arguments", "-std=c++23 -Wall -lm", Input::Args, Part::How), CWD],
    line: |c| {
        let file = c.text("file").unwrap_or_default();
        let options = c.list("compiler_args");
        format!("{} {}{}", if file.ends_with(".c") { "cc" } else { "c++" }, quote_arg(file), if options.is_empty() { String::new() } else { format!(" {}", join_args(options)) })
    },
    plan: |c, place| {
        let file = place.file(c.text("file").unwrap_or_default());
        // One program for each file, whatever its name: two that run at once do not take each other's.
        let digest = Sha256::digest(file.as_os_str().as_encoded_bytes());
        let program = place.cache.join("c-programs").join(crate::index_cache::hex(digest.get(..8).unwrap_or_default())).join(file.file_stem().unwrap_or_default());
        let args = script("file", [shown(&file, &place.cwd), program.to_string_lossy().into_owned(), join_args(c.list("compiler_args"))])?;
        Ok(place.starts(c, SHELL.into(), args))
    },
    tests: None,
};

pub static C_PROGRAM: Framework = Framework {
    id: "c-program",
    label: "C/C++ Program",
    heading: "C/C++ Program",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("program", "Program", "build/shop", Input::Program, Part::What).needed("It needs the program that it starts"), args("Program arguments"),
        Field::new("build", "Build command", "make, ninja -C build, meson compile -C build", Input::Text, Part::What), ENV, CWD],
    line: |c| [c.text("build"), c.text("program")].into_iter().flatten().collect::<Vec<_>>().join(" && "),
    plan: |c, place| {
        let program = place.file(c.text("program").unwrap_or_default());
        let args = script("command", [c.text("build").unwrap_or_default().to_owned(), program.to_string_lossy().into_owned()])?;
        Ok(place.starts(c, SHELL.into(), args))
    },
    tests: None,
};

const SHELL: &str = "/bin/sh";

/// What the shell is told to run Lenz's script in the way `mode`.
fn script<const N: usize>(mode: &str, args: [String; N]) -> Result<Vec<OsString>, String> {
    if !cfg!(unix) { return Err("Lenz runs C and C++ on Linux and macOS".into()) }
    let text = SCRIPT.replace("@FIND@", FIND.trim_end());
    Ok(["-c".to_owned(), text, "lenz-build".into(), mode.into()].into_iter().chain(args).map(OsString::from).collect())
}

/// A CMake project and where it is built, as the script is told of them.
struct Built {
    top: PathBuf,
    folder: PathBuf,
    cwd: PathBuf,
    options: String,
}

impl Built {
    fn of(c: &Configuration, place: &Place) -> Result<Self, String> {
        let top = cmake::top(&place.cwd, &place.root).ok_or(NO_MANIFEST)?;
        let folder = c.text("build_dir").map_or_else(|| cmake::build_folder(&top), |dir| place.file(dir));
        Ok(Self { folder, cwd: place.cwd.clone(), options: join_args(c.list("cmake_args")), top })
    }

    /// `file` as CMake writes it.
    fn path(&self, file: &Path) -> String {
        file.strip_prefix(&self.top).unwrap_or(file).to_string_lossy().into_owned()
    }

    fn args(&self, mode: &str, what: &str, wanted: &str) -> Vec<OsString> {
        script(mode, [shown(&self.top, &self.cwd), shown(&self.folder, &self.cwd), self.options.clone(), what.to_owned(), wanted.to_owned()]).unwrap_or_default()
    }
}

/// `path` as the tab says it, read from `cwd`.
fn shown(path: &Path, cwd: &Path) -> String {
    match path.strip_prefix(cwd) { Ok(inner) if inner.as_os_str().is_empty() => ".".to_owned(), Ok(inner) => inner.to_string_lossy().into_owned(), Err(_) => path.to_string_lossy().into_owned() }
}

fn targets(place: &Place, tests: bool) -> Vec<String> {
    let Some(top) = cmake::top(&place.cwd, &place.root) else { return Vec::new() };
    cmake::project(&top).programs.into_iter().filter(|p| p.tests || !tests).map(|p| p.name).collect()
}

/// The most programs of one project that are offered.
const OFFERED: usize = 30;

/// What a CMake project offers: its programs, and all its tests. A folder inside one offers nothing by itself.
fn offers(dir: &Path, root: &Path, _: &Settings) -> Vec<Configuration> {
    if !cfg!(unix) || cmake::top(dir, root).as_deref() != Some(dir) { return Vec::new() }
    let project = cmake::project(dir);
    let new = |name: &str, kind| Configuration { origin: Origin::Detected, ..Configuration::new(name, kind) };
    let mut list: Vec<Configuration> = project.programs.iter().filter(|p| !p.tests).take(OFFERED).map(|p| new(&p.name, &CMAKE).with("target", Value::Text(p.name.clone()))).collect();
    if project.programs.iter().any(|p| p.tests) { list.push(new("C++ tests", &CPP_TEST)) } else if project.ctest { list.push(new("CTest", &CTEST)) }
    list
}

fn extension(path: &str) -> &str {
    path.rsplit('/').next().and_then(|name| name.rsplit_once('.')).map_or("", |(_, e)| e)
}

fn compiled(path: &str) -> bool { matches!(extension(path), "c" | "cc" | "cpp" | "cxx" | "c++" | "C") }

fn header(path: &str) -> bool { matches!(extension(path), "h" | "hh" | "hpp" | "hxx" | "h++") }

/// In a CMake project the program that is built from the file, else the file by itself.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    if header(file.path) { return Some(Err("A header is no program: run a file that includes it")) }
    if !compiled(file.path) { return None }
    if tests::has_tests(file.path, file.text) { return Some(Err("This file holds tests: Run Tests in File runs them")) }
    let of = |kind, path: String| Configuration::new("", kind).with("file", Value::Text(path));
    let Some((home, root)) = file.folder.filter(|_| file.manifest) else { return Some(Ok(of(if file.manifest { &CMAKE } else { &C_FILE }, file.path.to_owned()))) };
    let top = cmake::top(home, root).unwrap_or_else(|| home.to_path_buf());
    let path = normal(&home.join(file.path));
    let c = of(&CMAKE, path.strip_prefix(&top).unwrap_or(&path).to_string_lossy().into_owned());
    // It starts in the project's folder, not in that of the nearest `CMakeLists.txt`.
    Some(Ok(Configuration { cwd: top.strip_prefix(root).ok().map(|d| d.to_string_lossy().into_owned()), ..c }))
}

const NO_MANIFEST: &str = "There is no CMakeLists.txt here: use C/C++ Program for another build tool";

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::{Env, find, javascript::fixture::put, open_file, parse, plan};
    use crate::{run_config::GROUPS, semantics::provider::Settings, test_report::{self, Tap}, test_run::{Report, Selector, Target}};

    fn strings(args: &[OsString]) -> Vec<String> { args.iter().map(|a| a.to_string_lossy().into_owned()).collect() }

    fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, String)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.detail())).collect()
    }

    const SHOP: &str = "project(shop CXX)\nadd_executable(shop src/main.cpp)\nadd_subdirectory(tests)\nenable_testing()\n";

    #[test]
    fn a_cmake_project_offers_its_programs() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "CMakeLists.txt", SHOP);
        put(d.path(), "tests/CMakeLists.txt", "add_executable(cart_test a.cpp)\ntarget_link_libraries(cart_test GTest::gtest_main)");
        let row = |n: &str, d: Option<&str>, l: &str| (n.to_owned(), d.map(str::to_owned), l.to_owned());
        let files = ["CMakeLists.txt", "tests/CMakeLists.txt", "src/main.cpp"];
        assert_eq!(found(d.path(), &files), [row("shop", None, "cmake --build … --target shop && shop"), row("C++ tests", None, "cmake --build … && all test programs")]);
        put(d.path(), "tests/CMakeLists.txt", "add_executable(check a.c)");
        assert_eq!(found(d.path(), &files)[1..], [row("check", None, "cmake --build … --target check && check"), row("CTest", None, "ctest --output-on-failure")]);
        // One project in a folder of several.
        let e = tempfile::tempdir().unwrap();
        for file in ["api/CMakeLists.txt", "api/src/CMakeLists.txt"] { put(e.path(), file, "project(api)\nadd_executable(api a.cpp)") }
        assert_eq!(found(e.path(), &["api/CMakeLists.txt", "api/src/CMakeLists.txt"]), [row("api", Some("api"), "cmake --build … --target api && api")]);
        assert!(find(e.path(), ["a.c"], &Settings::default()).has(&GROUP) && !find(e.path(), ["Makefile"], &Settings::default()).has(&GROUP));
    }

    #[test]
    fn commands_tell_the_script_what_to_build() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "CMakeLists.txt", SHOP);
        put(d.path(), "src/deep/x.cpp", "");
        let of = |kind: &str, more: &str| {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\n{more}")).unwrap().configurations.remove(0);
            plan(&c, d.path(), &Env::default(), Path::new("/cache")).map(|p| {
                let args = strings(&p.args);
                assert!(p.program == "/bin/sh" && args[0] == "-c" && args[1].contains("string(JSON") && !args[1].contains("@FIND@") && args[2] == "lenz-build", "{p:?}");
                args[3..].to_vec()
            })
        };
        let ok = |args: &[&str]| Ok(args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
        assert_eq!(of("cmake", "target = \"shop\"\nargs = [\"a b\"]\n"), ok(&["cmake", ".", "build", "", "target", "shop", "a b"]));
        assert_eq!(of("cmake", "file = \"src/main.cpp\"\nbuild_dir = \"out/x\"\ncmake_args = [\"-DA=b c\", \"-GNinja\"]\n"), ok(&["cmake", ".", "out/x", "'-DA=b c' -GNinja", "files", "src/main.cpp"]));
        // From a folder of the project the script is told where that is.
        let top = d.path().to_string_lossy().into_owned();
        assert_eq!(of("cmake", "file = \"x.cpp\"\ncwd = \"src/deep\"\n"), ok(&["cmake", &top, &format!("{top}/build"), "", "files", "src/deep/x.cpp"]));
        assert_eq!(of("cpp-test", ""), ok(&["cmake", ".", "build", "", "tests", "-"]));
        assert_eq!(of("cpp-test", "target = \"cart_test\"\ntest = \"Cart*\"\n"), ok(&["cmake", ".", "build", "", "target", "cart_test"]));
        assert_eq!(of("ctest", "args = [\"-R\", \"Cart\"]\n"), ok(&["ctest", ".", "build", "", "-", "-", "-R", "Cart"]));
        let file = of("c-file", "file = \"src/hello.cpp\"\ncompiler_args = [\"-std=c++23\"]\nargs = [\"1\"]\n").unwrap();
        assert!(file[2].starts_with("/cache/c-programs/") && file[2].ends_with("/hello"), "{file:?}");
        assert_eq!([&file[..2], &file[3..]].concat(), ["file", "src/hello.cpp", "-std=c++23", "1"]);
        assert_eq!(of("c-program", "program = \"build/shop\"\nbuild = \"make shop\"\nargs = [\"1\"]\n"), ok(&["command", "make shop", &format!("{top}/build/shop"), "1"]));
        assert_eq!(plan(&Configuration::new("x", &CMAKE), d.path(), &Env::default(), Path::new("")), Err("Choose a target, or a source file of one".into()));
        let e = tempfile::tempdir().unwrap();
        assert_eq!(plan(&Configuration::new("x", &CTEST), e.path(), &Env::default(), Path::new("")).unwrap_err(), NO_MANIFEST);
    }

    #[test]
    fn run_current_file_runs_a_c_program() {
        let d = tempfile::tempdir().unwrap();
        for (file, text) in [("shop/CMakeLists.txt", SHOP), ("shop/src/CMakeLists.txt", ""), ("shop/src/main.cpp", ""), ("a.c", ""), ("tests/a.cpp", "")] { put(d.path(), file, text) }
        let open = |file: &str, text: &str| open_file(d.path(), &d.path().join(file), text).map(|c| (c.kind.id, c.name.clone(), c.cwd.clone(), c.text("file").map(str::to_owned)));
        let is = |kind, file: &str, cwd: Option<&str>, own: &str| Ok((kind, format!("C, C++: {file}"), cwd.map(str::to_owned), Some(own.to_owned())));
        assert_eq!(open("shop/src/main.cpp", ""), is("cmake", "shop/src/main.cpp", Some("shop"), "src/main.cpp"));
        assert_eq!(open("a.c", ""), is("c-file", "a.c", None, "a.c"));
        assert_eq!(open("tests/a.cpp", "int main() {}"), is("c-file", "tests/a.cpp", None, "tests/a.cpp"));
        assert_eq!(open("tests/a.cpp", "#include <gtest/gtest.h>"), Err("This file holds tests: Run Tests in File runs them"));
        assert_eq!(open("shop/src/cart.hpp", ""), Err("A header is no program: run a file that includes it"));
    }

    #[test]
    fn test_files_are_told_by_their_names() {
        for (path, is) in [("cart_test.cpp", true), ("test_cart.cc", true), ("CartTest.cpp", true), ("src/CartTests.cxx", true), ("tests/cart.cpp", true), ("unit-tests/cart.cpp", true), ("test/helper.hpp", true), ("cart.test.cpp", true), ("cart.t.cpp", true), ("cart_unittest.cc", true),
            ("latest.cpp", false), ("contest.cpp", false), ("src/cart.cpp", false), ("attestation/a.cpp", false), ("tests/a.rs", false), ("tests/data.txt", false)] { assert_eq!((GROUP.test_path)(path), is, "{path}") }
        assert!(!(CPP_TEST.tests.unwrap().file)("tests/a.c") && !(CPP_TEST.tests.unwrap().file)("tests/a.hpp"));
        assert_eq!(GROUPS.iter().filter(|g| (g.file)("tests/a.cpp")).count(), 1);
    }

    #[test]
    fn results_belong_to_their_tests() {
        use tests::within;
        for (name, of, is) in [("Cart.Adds", "Cart.Adds", true), ("Some/Sizes.Small/2", "Sizes.Small", true), ("Sizes.Small/2", "Sizes.Small", true), ("Typed/0.Zero", "Typed.Zero", true), ("My/Typed/0.Zero", "Typed.Zero", true), ("Sizes.Smaller/2", "Sizes.Small", false), ("Cart.AddsTwo", "Cart.Adds", false),
            ("typed - int", "typed", true), ("typed", "typed", true), ("typed two", "typed", false), ("prices, v1.2", "prices, v1.3", false)] { assert_eq!(within(name, of), is, "{name} {of}") }
    }

    fn target(file: PathBuf, selector: Option<Selector>) -> Target { Target { file, line: None, framework: &CPP_TEST, selector, lines: Vec::new() } }

    #[test]
    fn tests_are_chosen_by_each_librarys_words() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "CMakeLists.txt", SHOP);
        put(d.path(), "tests/a_test.cpp", "#include <gtest/gtest.h>\nTEST(Cart, Adds) {}\nTEST_P(Sizes, Small) {}\nTEST(Cart, DISABLED_Old) {}\n");
        put(d.path(), "tests/b_test.cpp", "TEST_CASE(\"a, [b] \\\"c\\\" *\", \"[x]\") {}\nTEST_CASE(\"slow\", \"[.]\") {}\n");
        put(d.path(), "tests/c_test.cpp", "MY_TEST(1)\n");
        let (a, b, c) = (d.path().join("tests/a_test.cpp"), d.path().join("tests/b_test.cpp"), d.path().join("tests/c_test.cpp"));
        let run = |targets: &[Target]| (CPP_TEST.tests.unwrap().plan)(targets, d.path(), &Env::default()).unwrap();
        let of = |targets: &[Target]| {
            let plan = run(targets);
            let var = |name: &str| plan.env.iter().find(|(k, _)| k == name).map(|(_, v)| v.to_string_lossy().into_owned());
            (strings(&plan.args[3..]).join(" "), var("LENZ_GTEST"), var("LENZ_CATCH"), plan.label)
        };
        let some = |t: &str| Some(t.to_owned());
        let one = |name: &str| Some(Selector::Method(name.into()));
        const SMALL: &str = "*/Sizes.Small/*:Sizes.Small/*:Sizes/*.Small:*/Sizes/*.Small";
        const TITLE: &str = "\"a\\, \\[b\\] \\\"c\\\" \\*\"";
        assert_eq!(of(&[target(a.clone(), None)]), ("cmake . build  files tests/a_test.cpp".into(), Some(format!("Cart.Adds:{SMALL}:Cart.DISABLED_Old")), some("-"), "C++ Tests: tests/a_test.cpp".into()));
        assert_eq!(of(&[target(a.clone(), one("Cart.Adds"))]), ("cmake . build  files tests/a_test.cpp".into(), some("Cart.Adds"), some("\"Cart.Adds\",\"Cart.Adds - *\""), "C++ Tests: Cart.Adds".into()));
        assert_eq!(of(&[target(a.clone(), Some(Selector::Class("Sizes.Small".into())))]).1, some(SMALL));
        assert_eq!(of(&[target(b.clone(), None)]).2, Some(format!("{TITLE},\"a\\, \\[b\\] \\\"c\\\" \\* - *\"")));
        assert_eq!(of(&[target(b.clone(), one("slow"))]).2, some("\"slow\",\"slow - *\""));
        assert_eq!(of(&[target(a.clone(), None), target(b.clone(), None)]).0, "cmake . build  files tests/a_test.cpp;tests/b_test.cpp");
        // What a macro of the project's own writes cannot be named.
        assert_eq!((of(&[target(c.clone(), None)]).1, of(&[target(a.clone(), None), target(c, None)]).1), (None, None));
        let disabled = |targets: &[Target]| run(targets).env.iter().any(|(k, _)| k == "GTEST_ALSO_RUN_DISABLED_TESTS");
        assert_eq!((disabled(&[target(a.clone(), one("Cart.DISABLED_Old"))]), disabled(&[target(a.clone(), None)])), (true, false));
        let Some(Tap::Cpp(tap)) = run(&[target(a.clone(), one("Cart.Adds"))]).tap else { panic!() };
        assert_eq!(tap.cases.iter().map(|c| (c.name.as_str(), c.line)).collect::<Vec<_>>(), [("Cart.Adds", 2), ("Sizes.Small", 3), ("Cart.DISABLED_Old", 4)]);
        // More than one variable holds, or than can be read while the window waits: all that the files' programs have.
        let many: String = (0..5000).map(|i| format!("TEST(ALongNameOfASuite, ALongName{i}) {{}}\n")).collect();
        put(d.path(), "tests/many_test.cpp", &many);
        assert_eq!(of(&[target(d.path().join("tests/many_test.cpp"), None)]).1, None);
        assert_eq!(of(&vec![target(a.clone(), None); 201]).1, None);
        let e = tempfile::tempdir().unwrap();
        assert_eq!((CPP_TEST.tests.unwrap().plan)(&[target(a, None)], e.path(), &Env::default()).unwrap_err(), "Lenz runs C++ tests by CMake, and there is no CMakeLists.txt for them");
    }

    #[test]
    fn a_new_test_is_like_the_others() {
        let make = |files: &[(&str, &str)], rel: &str| {
            let d = tempfile::tempdir().unwrap();
            for (file, text) in files { put(d.path(), file, text) }
            let all: Vec<std::sync::Arc<str>> = files.iter().map(|(f, _)| (*f).into()).collect();
            let made = (tests::NEW_TESTS.propose)(&super::super::Source { root: d.path(), rel, text: "", files: &all, settings: &Settings::default() }).unwrap();
            assert!((tests::NEW_TESTS.named)(&made.path), "{}", made.path);
            (made.path, format!("{}|{}", &made.text[..made.caret], &made.text[made.caret..]))
        };
        let first = make(&[("CMakeLists.txt", ""), ("src/shop/cart_item.cpp", ""), ("include/shop/cart_item.hpp", "")], "src/shop/cart_item.cpp");
        assert_eq!(first, ("tests/cart_item_test.cpp".into(), "#include <gtest/gtest.h>\n\n#include \"shop/cart_item.hpp\"\n\nTEST(CartItemTest, |) {\n}\n".into()));
        let like = make(&[("api/CMakeLists.txt", ""), ("api/src/cart.cc", ""), ("api/tests/unit/test_a.cc", "#include <catch2/catch_test_macros.hpp>"), ("b_test.cpp", "")], "api/src/cart.cc");
        assert_eq!(like, ("api/tests/test_cart.cc".into(), "#include <catch2/catch_test_macros.hpp>\n\nTEST_CASE(\"|\") {\n}\n".into()));
        assert_eq!(make(&[("CMakeLists.txt", ""), ("base/cart.h", ""), ("base/a_unittest.cc", "#include \"gtest/gtest.h\"")], "base/cart.h").0, "base/cart_unittest.cc");
    }

    /// `LENZ_CPP_TESTS=1` with CMake, a compiler, GoogleTest and, in the folder that `LENZ_CATCH_SOURCE` names, Catch2.
    #[test]
    fn real_programs_are_built_and_run() {
        let Some(catch) = std::env::var_os("LENZ_CPP_TESTS").and_then(|_| std::env::var("LENZ_CATCH_SOURCE").ok()) else { return };
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap().join("my shop");
        put(&root, "CMakeLists.txt", &format!("cmake_minimum_required(VERSION 3.20)\nproject(shop CXX C)\nset(CMAKE_CXX_STANDARD 20)\nset(CMAKE_RUNTIME_OUTPUT_DIRECTORY ${{CMAKE_BINARY_DIR}}/bin)\nadd_executable(shop src/main.cpp)\nadd_library(cart src/cart.cpp)\nadd_subdirectory(tests)\nadd_subdirectory({catch} catch EXCLUDE_FROM_ALL)\nenable_testing()\nadd_test(NAME cart COMMAND cart_test)\n"));
        put(&root, "tests/CMakeLists.txt", "find_package(GTest REQUIRED)\nadd_executable(cart_test cart_test.cpp more_test.cpp)\ntarget_link_libraries(cart_test GTest::gtest_main)\nadd_executable(price_test price_test.cpp)\ntarget_link_libraries(price_test Catch2::Catch2WithMain)\n");
        put(&root, "src/main.cpp", "#include <cstdio>\nint main(int n, char **a) { printf(\"said %d %s\\n\", n, n > 1 ? a[1] : \"\"); return 3; }\n");
        put(&root, "src/cart.cpp", "int cart() { return 1; }\n");
        put(&root, "src/hello.c", "#include <stdio.h>\nint main(void) { puts(\"hello \" WHO); return 0; }\n");
        put(&root, "tests/cart_test.cpp", "#include <gtest/gtest.h>\nTEST(Cart, Adds) { EXPECT_EQ(1, 2); }\nclass Sizes : public ::testing::TestWithParam<int> {};\nTEST_P(Sizes, Small) { EXPECT_LT(GetParam(), 3); }\nINSTANTIATE_TEST_SUITE_P(Some, Sizes, ::testing::Values(1, 3));\ntemplate <class T> class Typed : public ::testing::Test {};\nusing Kinds = ::testing::Types<int, char>;\nTYPED_TEST_SUITE(Typed, Kinds);\nTYPED_TEST(Typed, Zero) {}\nTEST(Cart, DISABLED_Old) {}\n");
        put(&root, "tests/more_test.cpp", "#include <gtest/gtest.h>\n#include <cstdlib>\nTEST(More, Fine) {}\nTEST(More, Dies) { abort(); }\nTEST(More, Never) {}\n");
        put(&root, "tests/price_test.cpp", "#include <catch2/catch_test_macros.hpp>\n#include <catch2/catch_template_test_macros.hpp>\nTEST_CASE(\"a, [b] \\\"c\\\" *\", \"[x]\") { SECTION(\"s\") { REQUIRE(1 == 2); } }\nTEST_CASE(\"a, [b]\") {}\nTEMPLATE_TEST_CASE(\"typed\", \"\", int, char) {}\nTEST_CASE(\"slow\", \"[.]\") {}\nTEST_CASE(\"dies\", \"[.]\") { int *p = nullptr; *p = 1; }\n");
        // What fails while CMake reads it: a later run is not held up by that.
        let lists = std::fs::read_to_string(root.join("CMakeLists.txt")).unwrap();
        put(&root, "CMakeLists.txt", &format!("{lists}message(FATAL_ERROR \"not yet\")\n"));
        let start = |plan: &crate::test_run::Plan| {
            let out = std::process::Command::new(&plan.program).args(&plan.args).envs(plan.env.clone()).current_dir(&plan.cwd).output().unwrap();
            (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
        };
        let cache = d.path().join("cache");
        let configured = |c: Configuration| start(&plan(&c, &root, &Env::default(), &cache).unwrap());
        let text = |t: &str| Value::Text(t.into());
        let (code, _, err) = configured(Configuration::new("x", &CMAKE).with("target", text("shop")));
        assert!(code == Some(1) && err.contains("not yet"), "{err}");
        put(&root, "CMakeLists.txt", &lists);
        let (code, out, err) = configured(Configuration { args: vec!["a b".into()], ..Configuration::new("x", &CMAKE).with("target", text("shop")) });
        assert!(code == Some(3) && out.ends_with("said 2 a b\n"), "{out}\n{err}");
        assert_eq!(std::fs::read_to_string(root.join("build/.gitignore")).unwrap(), "*\n");
        let (code, out, _) = configured(open_file(&root, &root.join("src/main.cpp"), "").unwrap());
        assert!(code == Some(3) && out.ends_with("said 1 \n"), "{out}");
        let (code, _, err) = configured(open_file(&root, &root.join("src/cart.cpp"), "").unwrap());
        assert!(code == Some(1) && err.ends_with("No program of the project is built from src/cart.cpp: add it to one in CMakeLists.txt\n"), "{err}");
        let (code, _, err) = configured(Configuration::new("x", &CMAKE).with("target", text("none")));
        assert!(code == Some(1) && err.ends_with("The project has no program none\n"), "{err}");
        let (code, out, err) = configured(Configuration::new("x", &C_FILE).with("file", text("src/hello.c")).with("compiler_args", Value::List(vec!["-DWHO=\"Ada L\"".into()])));
        assert!(code == Some(0) && out.ends_with("hello Ada L\n"), "{out}\n{err}");
        let (code, out, _) = configured(Configuration::new("x", &C_PROGRAM).with("program", text("build/bin/shop")).with("build", text("echo built > log")));
        assert!(code == Some(3) && out.ends_with("said 1 \n") && root.join("log").is_file(), "{out}");
        // A program that was added since.
        put(&root, "src/new.cpp", "int main() { return 4; }\n");
        let lists = std::fs::read_to_string(root.join("CMakeLists.txt")).unwrap();
        put(&root, "CMakeLists.txt", &format!("{lists}add_executable(new src/new.cpp)\n"));
        assert_eq!(configured(open_file(&root, &root.join("src/new.cpp"), "").unwrap()).0, Some(4));

        let results = |mut plan: crate::test_run::Plan| {
            let file = d.path().join("run.jsonl");
            let _ = std::fs::remove_file(&file);
            (CPP_TEST.tests.unwrap().report)(&mut plan, &Report { cache: cache.clone(), file: file.clone() }).unwrap();
            let mut tapped = test_report::Tapped::new(plan.tap.as_ref().unwrap()).unwrap();
            let (_, out, err) = start(&plan);
            tapped.read(out.as_bytes()).unwrap();
            tapped.end().unwrap();
            let mut reader = test_report::Reader::new(file.clone());
            let _ = reader.poll();
            let events: Vec<serde_json::Value> = std::fs::read_to_string(&file).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
            let done: Vec<String> = events.iter().filter(|e| e["event"] == "example").map(|e| format!("{} {}", e["name"].as_str().unwrap(), e["status"].as_str().unwrap())).collect();
            let mut begun: Vec<String> = events.iter().filter(|e| e["event"] == "begin").map(|e| e["name"].as_str().unwrap().to_owned()).filter(|n| !done.iter().any(|d| d.starts_with(&format!("{n} ")))).map(|n| format!("{n} unfinished")).collect();
            begun.extend(done);
            begun.sort();
            assert!(!begun.is_empty() || out.contains("No tests ran") || out.contains("0 tests"), "{out}\n{err}");
            begun
        };
        let run = |file: &str, selector: Option<Selector>| results((CPP_TEST.tests.unwrap().plan)(&[target(root.join(file), selector)], &root, &Env::default()).unwrap());
        let one = |name: &str| Some(Selector::Method(name.into()));
        assert_eq!(run("tests/cart_test.cpp", None), ["Cart.Adds failed", "Some/Sizes.Small/0 passed", "Some/Sizes.Small/1 failed", "Typed/0.Zero passed", "Typed/1.Zero passed"]);
        assert_eq!(run("tests/cart_test.cpp", one("Cart.Adds")), ["Cart.Adds failed"]);
        assert_eq!(run("tests/cart_test.cpp", one("Cart.DISABLED_Old")), ["Cart.DISABLED_Old passed"]);
        assert_eq!(run("tests/cart_test.cpp", one("Some/Sizes.Small/1")), ["Some/Sizes.Small/1 failed"]);
        assert_eq!(run("tests/cart_test.cpp", Some(Selector::Class("Typed.Zero".into()))), ["Typed/0.Zero passed", "Typed/1.Zero passed"]);
        assert_eq!(run("tests/more_test.cpp", None), ["More.Dies unfinished", "More.Fine passed"]);
        assert_eq!(run("tests/price_test.cpp", None), ["a, [b] \"c\" * failed", "a, [b] passed", "typed - char passed", "typed - int passed"]);
        assert_eq!(run("tests/price_test.cpp", one("a, [b]")), ["a, [b] passed"]);
        assert_eq!(run("tests/price_test.cpp", one("a, [b] \"c\" *")), ["a, [b] \"c\" * failed"]);
        assert_eq!(run("tests/price_test.cpp", one("typed - int")), ["typed - int passed"]);
        assert_eq!(run("tests/price_test.cpp", one("typed")), ["typed - char passed", "typed - int passed"]);
        assert_eq!(run("tests/price_test.cpp", one("slow")), ["slow passed"]);
        assert_eq!(run("tests/price_test.cpp", one("dies")), ["dies error"]);
        // Two files of two programs with two libraries.
        let two = (CPP_TEST.tests.unwrap().plan)(&[target(root.join("tests/cart_test.cpp"), one("Cart.Adds")), target(root.join("tests/price_test.cpp"), one("a, [b]"))], &root, &Env::default()).unwrap();
        assert_eq!(results(two), ["Cart.Adds failed", "a, [b] passed"]);
        let chosen = Configuration::new("x", &CPP_TEST).with("target", text("cart_test")).with("test", text("Cart.*"));
        assert_eq!(results(plan(&chosen, &root, &Env::default(), &cache).unwrap()), ["Cart.Adds failed"]);
        // A configuration names no file: a program that ends in the middle of a test says which.
        let chosen = Configuration::new("x", &CPP_TEST).with("target", text("cart_test")).with("test", text("More.*"));
        assert_eq!(results(plan(&chosen, &root, &Env::default(), &cache).unwrap()), ["More.Dies unfinished", "More.Fine passed"]);
        // New programs: one with tests, one that has only heard of a library, one with Catch2 2's words. The first one ends early.
        put(&root, "tests/extra_test.cpp", "#include <gtest/gtest.h>\nTEST(Extra, New) {}\n");
        put(&root, "tests/tool.cpp", "#include <cstdio>\nint main() { puts(\"a tool\"); return 5; }\n");
        let own = std::fs::read_to_string(root.join("tests/CMakeLists.txt")).unwrap();
        put(&root, "tests/CMakeLists.txt", &format!("{own}add_executable(extra_test extra_test.cpp)\ntarget_link_libraries(extra_test GTest::gtest_main)\nadd_executable(tool tool.cpp)\ntarget_include_directories(tool PRIVATE /gtest/include)\n"));
        let all = || results(plan(&Configuration::new("x", &CPP_TEST).with("test", text("Cart.Adds:More.Dies:Extra.*")), &root, &Env::default(), &cache).unwrap());
        assert_eq!(all(), ["Cart.Adds unfinished", "Extra.New passed", "More.Dies unfinished"]);
        // A program that is gone.
        put(&root, "tests/CMakeLists.txt", &own);
        assert_eq!(all(), ["Cart.Adds unfinished", "More.Dies unfinished"]);
        put(&root, "tests/CMakeLists.txt", &format!("{own}add_executable(tool tool.cpp)\n"));
        let mut tool = (CPP_TEST.tests.unwrap().plan)(&[target(root.join("tests/tool.cpp"), None)], &root, &Env::default()).unwrap();
        (CPP_TEST.tests.unwrap().report)(&mut tool, &Report { cache: cache.clone(), file: d.path().join("tool.jsonl") }).unwrap();
        let (code, out, err) = start(&tool);
        assert!(code == Some(1) && !out.contains("a tool") && err.ends_with("No program of tests/tool.cpp has tests of GoogleTest or Catch2\n"), "{out}\n{err}");
        put(&root, "tests/CMakeLists.txt", &own);
        let (code, out, _) = configured(Configuration::new("x", &CTEST));
        assert!(code != Some(0) && out.contains("0% tests passed"), "{out}");
    }
}
