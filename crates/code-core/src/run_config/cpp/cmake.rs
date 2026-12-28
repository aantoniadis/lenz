//! What Lenz reads of a CMake project by itself: its programs, from the text of its `CMakeLists.txt`, and its build folder.
//! That is enough to offer them. A run asks CMake (`cpp/lenz-find.cmake`), which also knows those that a macro makes.

use std::{collections::HashMap, path::{Path, PathBuf}};

use crate::run_config::normal;

pub const MANIFEST: &str = "CMakeLists.txt";

/// The most files read of a project, the most of one, and the most programs listed.
const FILES: usize = 300;
const BYTES: u64 = 1 << 20;
const PROGRAMS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    /// It is linked with GoogleTest or Catch2.
    pub tests: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub programs: Vec<Program>,
    /// It has tests for CTest.
    pub ctest: bool,
}

/// The folder of the project that `dir` is in: the outermost with a `CMakeLists.txt`, up to `root`.
pub fn top(dir: &Path, root: &Path) -> Option<PathBuf> {
    dir.ancestors().take_while(|d| d.starts_with(root)).filter(|d| d.join(MANIFEST).is_file()).last().map(Path::to_path_buf)
}

/// The programs of the project in `top`, those of its subfolders included.
pub fn project(top: &Path) -> Project {
    let mut found = Project::default();
    let mut left = vec![(top.to_path_buf(), HashMap::new())];
    let mut linked: Vec<String> = Vec::new();
    for _ in 0..FILES {
        let Some((dir, mut vars)) = left.pop() else { break };
        let Some(text) = read(&dir.join(MANIFEST)) else { continue };
        let mut inner: Vec<(PathBuf, HashMap<String, String>)> = Vec::new();
        // What a function of the project's own makes has no name here.
        let mut inside = 0usize;
        for (command, args) in commands(&text) {
            match command.as_str() { "function" | "macro" => inside += 1, "endfunction" | "endmacro" => inside = inside.saturating_sub(1), _ => {} }
            if inside > 0 { continue }
            let args: Vec<Option<String>> = args.iter().map(|a| filled(a, &vars)).collect();
            let word = |at: usize| args.get(at).cloned().flatten();
            let has = |words: &[&str]| args.iter().flatten().any(|a| words.contains(&a.as_str()));
            match command.as_str() {
                "project" => if let Some(name) = word(0) {
                    vars.entry("CMAKE_PROJECT_NAME".to_owned()).or_insert_with(|| name.clone());
                    vars.insert("PROJECT_NAME".to_owned(), name);
                },
                "set" => if let (Some(name), Some(value)) = (word(0), word(1)) { vars.insert(name, value); },
                "add_executable" => if let Some(name) = word(0).filter(|_| !has(&["IMPORTED", "ALIAS"])) && found.programs.len() < PROGRAMS { found.programs.push(Program { name, tests: false }) },
                "target_link_libraries" => if let Some(name) = word(0) && args.iter().skip(1).flatten().any(|a| library(a)) { linked.push(name) },
                "enable_testing" => found.ctest = true,
                "include" => found.ctest |= word(0).as_deref() == Some("CTest"),
                "add_subdirectory" => if let Some(sub) = word(0).filter(|_| !has(&["EXCLUDE_FROM_ALL"])) {
                    let sub = normal(&dir.join(sub));
                    if sub.starts_with(top) && sub != dir { inner.push((sub, vars.clone())) }
                },
                _ => {}
            }
        }
        inner.reverse();
        left.extend(inner);
    }
    for program in &mut found.programs { program.tests = linked.contains(&program.name) }
    found
}

/// Whether a library of this name is one of those whose tests Lenz runs.
fn library(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["gtest", "gmock", "catch2"].iter().any(|l| name.starts_with(l))
}

fn read(file: &Path) -> Option<String> {
    let bytes = file.metadata().ok().filter(|m| m.len() <= BYTES).and_then(|_| std::fs::read(file).ok())?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `arg` with the variables in it, `None` when one is not known.
fn filled(arg: &str, vars: &HashMap<String, String>) -> Option<String> {
    let mut parts = arg.split("${");
    let mut out = parts.next()?.to_owned();
    for part in parts {
        let (name, rest) = part.split_once('}')?;
        out.push_str(vars.get(name)?);
        out.push_str(rest);
    }
    // A generator expression is for the build to say.
    (!out.contains("$<")).then_some(out)
}

/// The commands of a CMake file, by their names in small letters, with their arguments as written.
fn commands(text: &str) -> Vec<(String, Vec<String>)> {
    let mut all: Vec<(String, Vec<String>)> = Vec::new();
    let (mut name, mut word, mut args) = (String::new(), String::new(), Vec::new());
    let (mut depth, mut chars) = (0usize, text.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            // `#[[ … ]]`, or up to the line's end.
            '#' => {
                let long = chars.next_if_eq(&'[').is_some() && chars.next_if_eq(&'[').is_some();
                let mut before = ' ';
                for c in chars.by_ref() {
                    if long && (before, c) == (']', ']') || !long && c == '\n' { break }
                    before = c;
                }
                if !word.is_empty() && depth > 0 { args.push(std::mem::take(&mut word)) }
            }
            '"' if depth > 0 => {
                let mut quoted = std::mem::take(&mut word);
                while let Some(c) = chars.next() {
                    match c { '"' => break, '\\' => quoted.extend(chars.next()), c => quoted.push(c) }
                }
                args.push(quoted);
            }
            '(' if depth == 0 => { name = std::mem::take(&mut word).to_ascii_lowercase(); depth = 1 }
            '(' => depth += 1,
            ')' if depth > 0 => {
                depth -= 1;
                if !word.is_empty() { args.push(std::mem::take(&mut word)) }
                if depth == 0 { all.push((std::mem::take(&mut name), std::mem::take(&mut args))) }
            }
            c if c.is_whitespace() || c == ';' => if depth > 0 && !word.is_empty() { args.push(std::mem::take(&mut word)) } else if depth == 0 && chars.peek().is_some_and(|c| *c != '(' && !c.is_whitespace()) { word.clear() },
            c => word.push(c),
        }
    }
    all
}

/// The folder that the project in `top` is built in: one that CMake was run in for it, one for debugging before others; else
/// the one to make.
pub fn build_folder(top: &Path) -> PathBuf {
    let sub = |dir: &str| -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = std::fs::read_dir(top.join(dir)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(FILES).collect();
        all.sort();
        all
    };
    let named = |p: &PathBuf| p.file_name().is_some_and(|n| { let n = n.to_string_lossy().to_ascii_lowercase(); n.contains("build") });
    let folders = std::iter::once(top.join("build")).chain(sub("").into_iter().filter(named)).chain(sub("build")).chain(sub("out/build")).chain(sub("builds"));
    let real = top.canonicalize().unwrap_or_else(|_| top.to_path_buf());
    let mut first = None;
    for folder in folders {
        let Some(cache) = read(&folder.join("CMakeCache.txt")) else { continue };
        let value = |name: &str| cache.lines().find_map(|l| l.strip_prefix(name)?.split_once('=').map(|(_, v)| v.trim()));
        // A project inside this one has a build of its own.
        if !value("CMAKE_HOME_DIRECTORY:").is_some_and(|home| Path::new(home) == top || Path::new(home).canonicalize().is_ok_and(|h| h == real)) { continue }
        if value("CMAKE_BUILD_TYPE:").is_some_and(|kind| kind.eq_ignore_ascii_case("debug")) { return folder }
        first = first.or(Some(folder));
    }
    // A folder `build` may hold something of the project's own.
    let taken = std::fs::read_dir(top.join("build")).is_ok_and(|mut d| d.next().is_some());
    first.unwrap_or_else(|| top.join(if taken { "cmake-build-debug" } else { "build" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_config::javascript::fixture::put;

    fn names(project: &Project) -> Vec<(&str, bool)> {
        project.programs.iter().map(|p| (p.name.as_str(), p.tests)).collect()
    }

    #[test]
    fn programs_are_read_from_the_projects_files() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "CMakeLists.txt", r#"
cmake_minimum_required(VERSION 3.20)
project(shop CXX) # add_executable(no a.c)
#[[ add_executable(neither a.c)
]]
set(TOOL "seed tool")
SET(PREFIX my)
ADD_EXECUTABLE (${PROJECT_NAME} src/main.cpp
    src/cart.cpp)
add_executable(${PREFIX}_seed seed.cpp)
add_executable(${UNKNOWN} x.cpp)
add_executable(there IMPORTED)
add_executable(shop::app ALIAS shop)
function(tool name)
  add_executable(${name} ${name}.cpp)
endfunction()
tool(made)
if(BUILD_TESTING AND (NOT WIN32))
  enable_testing()
  add_subdirectory(tests)
endif()
add_subdirectory(third_party/lib EXCLUDE_FROM_ALL)
add_subdirectory(../outside)
add_subdirectory("apps/api")
add_executable(last a.cpp)
"#);
        put(d.path(), "tests/CMakeLists.txt", "add_executable(cart_test cart_test.cpp)\ntarget_link_libraries(cart_test PRIVATE cart GTest::gtest_main)\nadd_executable(price_test p.cpp)\ntarget_link_libraries(price_test\n  PRIVATE \"Catch2::Catch2WithMain\")\nadd_executable(bench b.cpp)\ntarget_link_libraries(bench cart)\n");
        put(d.path(), "apps/api/CMakeLists.txt", "project(api)\nadd_executable(${PROJECT_NAME} a.cpp)\nadd_executable(${CMAKE_PROJECT_NAME}_api a.cpp)\n");
        put(d.path(), "third_party/lib/CMakeLists.txt", "add_executable(lib_demo a.cpp)\n");
        let found = project(d.path());
        assert_eq!(names(&found), [("shop", false), ("my_seed", false), ("last", false), ("cart_test", true), ("price_test", true), ("bench", false), ("api", false), ("shop_api", false)]);
        assert!(found.ctest);
        assert_eq!(project(&d.path().join("apps/api")), Project { programs: vec![Program { name: "api".into(), tests: false }, Program { name: "api_api".into(), tests: false }], ctest: false });
        assert_eq!(project(&d.path().join("none")), Project::default());
        // What is not finished, or is no CMake at all, is read as far as it goes.
        for text in ["add_executable(a", "add_executable(\"a", "#[[", ")))(((", "${", "add_subdirectory(.)", "a b c (d)"] { put(d.path(), "odd/CMakeLists.txt", text); assert_eq!(project(&d.path().join("odd")).programs, [], "{text}") }
    }

    #[test]
    fn the_outermost_folder_is_the_project() {
        let d = tempfile::tempdir().unwrap();
        for file in ["shop/CMakeLists.txt", "shop/src/CMakeLists.txt", "shop/src/deep/a.cpp", "b/a.cpp"] { put(d.path(), file, "") }
        assert_eq!(top(&d.path().join("shop/src/deep"), d.path()), Some(d.path().join("shop")));
        assert_eq!(top(&d.path().join("shop/src/deep"), &d.path().join("shop/src")), Some(d.path().join("shop/src")));
        assert_eq!(top(&d.path().join("b"), d.path()), None);
    }

    #[test]
    fn the_build_folder_is_the_projects_own() {
        let d = tempfile::tempdir().unwrap();
        let is = |dir: &str| assert_eq!(build_folder(d.path()), d.path().join(dir));
        let cache = |dir: &str, home: &Path, kind: &str| put(d.path(), &format!("{dir}/CMakeCache.txt"), &format!("# x\nCMAKE_BUILD_TYPE:STRING={kind}\nCMAKE_HOME_DIRECTORY:INTERNAL={}\n", home.display()));
        is("build");
        put(d.path(), "build/scripts.sh", "");
        is("cmake-build-debug");
        cache("out/build/x64", d.path(), "Release");
        is("out/build/x64");
        cache("build-other", &d.path().join("sub"), "Debug");
        is("out/build/x64");
        cache("build/dev", d.path(), "Debug");
        is("build/dev");
        cache("build", d.path(), "RelWithDebInfo");
        is("build/dev");
        cache("build", d.path(), "Debug");
        is("build");
    }
}
