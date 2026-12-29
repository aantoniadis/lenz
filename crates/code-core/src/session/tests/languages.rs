//! Projects of different languages: what Lenz says in one of a single language, and how two languages run side by side.

use super::*;
use super::{blood_tests, rattle_tests, go_debug::{self, Delve}, go_tests::open_go, java_debug, js_debug, python_debug::{self, Debugpy}, run_debug::{self, at, choices, run_tabs, said, wait}, rust_debug, test_runs::{provider, provider_env}};
use crate::{actions::CommandGroup, navigation::Scope, session::{Choice, DebugCommand, DebugTab, DialogButton, DialogCommand, On, RunScope}};
use serde_json::json;

/// The words that name each language's own tools. ("Go" alone is also an English word.)
const WORDS: [(&str, &[&str]); 10] = [
    ("Ruby", &["Ruby", "Rails", "RSpec", "Minitest", "gem", "Rake", "Bundler", "rdbg", ".rb"]),
    ("Go", &["Go program", "Go file", "Go test", "go test", "go run", "go.mod", "Delve", "dlv", "oroutine", ".go"]),
    ("Python", &["Python", "python", "pytest", "Django", "debugpy", "pip", ".py"]),
    ("Java", &["Java", "java", "JDT", "JDK", "Maven", "mvn", "pom.xml", "Gradle", "gradle", "JUnit", "Spring"]),
    ("JavaScript", &["JavaScript", "TypeScript", "Node", "node ", "npm", "package.json", "Vitest", "Jest", "Bun", "js-debug"]),
    ("Rust", &["Rust", "rust", "Cargo", "cargo", "LLDB", "lldb", ".rs"]),
    ("C, C++", &["C++", "CMake", "cmake", "ctest", "CTest", "GoogleTest", "Catch2", "LLDB", "lldb", ".cpp"]),
    ("Blood", &["Blood", "blood"]),
    ("Shell", &["Bats", "bats", "Shell script", "shell script"]),
    ("Rattle", &["Rattle", "rattle", "Bazel", "bazel", ".rt"]),
];

/// Whether `text` has `word`, which is part of another word in some: `Java` in `JavaScript`, `Bun` in `Bundler`, `go test` in
/// `cargo test`.
fn names(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| !text[..at].ends_with("car") && (!["Java", "java", "Bun"].contains(&word) || !text[at + word.len()..].starts_with(char::is_alphabetic)))
}

/// All that Lenz says on the way through a project.
struct Said(Vec<String>);

impl Said {
    /// Every command of both menus and why it cannot run.
    fn menus(&mut self, s: &Session) {
        for id in CommandId::ALL.iter().copied().filter(|id| [CommandGroup::Run, CommandGroup::Debug].contains(&id.group()) && !s.state().hidden(*id)) {
            self.0.push(s.find_tooltip(id));
            self.0.extend(s.disabled(id).map(str::to_owned));
        }
    }

    /// A project without a program running: its menus on nothing, on `text` and on `code` (a program and its tests), its
    /// choosers, and the form of everything found in it.
    fn project(s: &mut Session, text: &Path, code: [&Path; 2]) -> Self {
        let mut said = Self(Vec::new());
        said.menus(s);
        for (file, line) in [(text, 0), (code[0], 3), (code[1], 3)] {
            open_go(s, file);
            s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
            said.menus(s);
            let tab = s.state().active().unwrap().id();
            for line in 0..6 { said.0.extend(s.state().debug_mark_tooltip(tab, line).into_iter().chain(s.state().test_control_tooltip(tab, line))) }
            // Nothing starts and nothing is written from a text file.
            if line == 0 { s.dispatch(Command::LaunchFile { debug: true }); s.dispatch(Command::CreateTest); }
        }
        for scope in [Scope::Run, Scope::Debug, Scope::Configurations] {
            for r in choices(s, scope) { said.0.extend([r.label, r.detail, r.disabled.unwrap_or_default().to_owned()]) }
            s.dispatch(Command::CloseSearchEverywhere);
        }
        s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
        let choices = s.state().run_dialog().unwrap().choices();
        let here: Vec<Choice> = choices.iter().enumerate().take_while(|(i, c)| *i == 0 || c.heading.is_none()).map(|(_, c)| c.clone()).collect();
        assert!(here.len() >= 2, "{here:?}");
        for c in here.into_iter().chain(choices.iter().rev().take(2).cloned()) {
            said.0.push(c.label());
            s.dispatch(Command::RunDialog(DialogCommand::Add { kind: c.kind, folder: c.folder }));
            for f in s.state().run_dialog().unwrap().fields() {
                said.0.extend([f.label, &*f.placeholder, f.error.unwrap_or_default()].map(str::to_owned));
                s.dispatch(Command::RunDialog(DialogCommand::OpenPicker(f.id)));
                said.0.extend(s.state().run_dialog().unwrap().picker.iter().flat_map(|p| p.shown()).map(|o| o.label));
            }
            let dialog = s.state().run_dialog().unwrap();
            said.0.extend(dialog.command_line().into_iter().chain(dialog.tree().into_iter().map(|r| r.label)));
            said.0.extend(DialogButton::ALL.iter().filter_map(|b| dialog.disabled(*b)).map(|w| w.to_string()));
        }
        s.dispatch(Command::RunDialog(DialogCommand::Press(DialogButton::Cancel)));
        said.window(s);
        said
    }

    /// The Debug window as it is now, and the menus.
    fn window(&mut self, s: &mut Session) {
        s.dispatch(Command::Debug(DebugCommand::Show));
        for tab in DebugTab::ALL {
            s.dispatch(Command::Debug(DebugCommand::Tab(tab)));
            self.0.extend(s.state().debug_pane().into_iter().map(|r| format!("{r:?}")));
        }
        self.0.extend(s.state().debug_headline().into_iter().flat_map(|(a, b)| [a, b]));
        self.0.extend(s.state().results().into_iter().flat_map(|r| r.hits().iter().map(|h| h.text.to_string()).chain(r.provider.clone())));
        s.dispatch(Command::SearchEverywhere { scope: Scope::Evaluate, query: String::new() });
        self.0.push(s.navigation_status());
        s.dispatch(Command::CloseSearchEverywhere);
        self.menus(s);
    }

    /// None of it, nor what `s` said of itself, has another language's words than `own`'s, whose debugger is `debugger`.
    fn only(mut self, s: &Session, own: &str, debugger: &str) {
        self.0.extend(s.state().messages.iter().cloned());
        assert!(self.0.iter().any(|t| t.contains(debugger)) && self.0.len() > 200, "{}", self.0.len());
        // Rust and C++ have the same debugger.
        let its = WORDS.iter().find(|(language, _)| *language == own).map_or(&[][..], |(_, words)| words);
        for (_, words) in WORDS.iter().filter(|(language, _)| *language != own) {
            let named: Vec<_> = self.0.iter().filter(|t| words.iter().any(|w| !its.contains(w) && names(t, w) && (own != "Blood" || !w.eq_ignore_ascii_case("LLDB")))).collect();
            assert!(named.is_empty(), "{words:?}: {named:#?}");
        }
    }
}

#[test]
fn a_go_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_debug::debug_project(&root, &[("api/broken/broken_test.go", "package broken\n\nfunc TestIt(t *testing.T) {}\n"), ("api/README.md", "# API\n")]);
    let main = root.join("api/cmd/shop/main.go");
    let mut all = Said::project(&mut s, &root.join("api/README.md"), [&main, &root.join("api/store/cart_test.go")]);
    let delve = go_debug::debug(&mut s, "api: shop");
    all.window(&mut s);
    delve.says("stopped", json!({"reason": "exception", "description": "panic", "text": "\"boom\"", "threadId": 1, "file": main, "line": 4}));
    wait(&mut s, "the stop", |s| at(s, &main, 4));
    all.window(&mut s);
    delve.exits(2);
    wait(&mut s, "its end", go_debug::over);
    all.window(&mut s);
    // What is refused: several packages, no Delve, no Go.
    s.dispatch(Command::Launch { name: "api: go test".into(), debug: true });
    let none = root.join("none");
    provider_env(&mut s, &root, "gopls", json!({"PATH": none, "GOBIN": none, "GOPATH": none, "HOME": none}));
    for debug in [true, false] { s.dispatch(Command::Launch { name: "api: shop".into(), debug }) ; s.dispatch(Command::RunTests(RunScope::Line(3))); }
    all.only(&s, "Go", "Delve");
}

#[test]
fn a_python_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_debug::debug_project(&root, &[("api/README.md", "# API\n")]);
    // The project's own file of another language.
    std::fs::remove_file(root.join("x.rb")).unwrap();
    s.rescan();
    wait(&mut s, "the files", |s| s.state().hidden(CommandId::AttachToDebugger));
    let seed = root.join("api/seed.py");
    let mut all = Said::project(&mut s, &root.join("api/README.md"), [&seed, &root.join("api/tests/shop/test_cart.py")]);
    let debugpy = python_debug::debug(&mut s, &root, "seed");
    all.window(&mut s);
    debugpy.event("stopped", json!({"reason": "exception", "description": "boom", "text": "ValueError       (note: full exception trace is shown but execution is paused at: main)", "threadId": 1}));
    wait(&mut s, "the stop", |s| at(s, &seed, 4));
    all.window(&mut s);
    debugpy.exits(1);
    wait(&mut s, "its end", go_debug::over);
    all.window(&mut s);
    // What is refused: no debugpy, no Python.
    std::fs::write(root.join("broken"), "No module named 'debugpy'\n").unwrap();
    s.dispatch(Command::Launch { name: "seed".into(), debug: true });
    wait(&mut s, "the refusal", |s| said(s).contains("debugpy"));
    std::fs::remove_dir_all(root.join("api/.venv")).unwrap();
    let none = root.join("none");
    provider_env(&mut s, &root, "pyright", json!({"PATH": none, "HOME": none}));
    for debug in [true, false] { s.dispatch(Command::Launch { name: "seed".into(), debug }); s.dispatch(Command::RunTests(RunScope::File)); }
    all.only(&s, "Python", "debugpy");
}

#[test]
fn a_ruby_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("spec")).unwrap();
    for (file, text) in [("README.md", "# API\n"), ("spec/a_spec.rb", "describe 'a' do\n  it 'b' do\n  end\nend\n")] { std::fs::write(root.join(file), text).unwrap() }
    let mut s = run_debug::project_debugging(&root);
    let file = root.join("app/x.rb");
    let mut all = Said::project(&mut s, &root.join("README.md"), [&file, &root.join("spec/a_spec.rb")]);
    let rdbg = run_debug::debug(&mut s, "A", &file, true);
    all.window(&mut s);
    rdbg.stops.send(2).unwrap();
    wait(&mut s, "the stop", |s| at(s, &file, 2));
    all.window(&mut s);
    s.dispatch(Command::StopLaunch(On::Focus));
    all.window(&mut s);
    provider_env(&mut s, &root, "ruby-lsp", json!({"PATH": root.join("none")}));
    for debug in [true, false] { s.dispatch(Command::LaunchFile { debug }); s.dispatch(Command::RunTests(RunScope::File)); }
    all.only(&s, "Ruby", "debug gem");
}

#[test]
fn a_java_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (mut s, api, _) = java_debug::debug_project(&root, &[("api/README.md", "# API\n")]);
    // The project's own file of another language.
    std::fs::remove_file(root.join("x.rb")).unwrap();
    s.rescan();
    wait(&mut s, "the files", |s| s.state().hidden(CommandId::AttachToDebugger));
    let page = root.join("api/app/src/main/java/web/Page.java");
    let mut all = Said::project(&mut s, &root.join("api/README.md"), [&page, &root.join("api/core/src/test/java/shop/CartTest.java")]);
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    all.window(&mut s);
    let java = api.opens(&root, 0, 40001);
    java.comes(&mut s);
    all.window(&mut s);
    java.stops(1, &page, 5);
    wait(&mut s, "the stop", |s| at(s, &page, 5));
    all.window(&mut s);
    java.ends();
    std::fs::remove_file(root.join("wait")).unwrap();
    wait(&mut s, "its end", go_debug::over);
    all.window(&mut s);
    // What is refused: no debugger, no Java.
    java_debug::java_debug_set(&mut s, &root, json!(null));
    s.dispatch(Command::Launch { name: "Web".into(), debug: true });
    all.0.push(said(&s).to_owned());
    let none = root.join("none");
    provider_env(&mut s, &root, "jdtls", json!({"PATH": none, "HOME": none, "JAVA_HOME": ""}));
    for debug in [true, false] { s.dispatch(Command::LaunchFile { debug }); s.dispatch(Command::Launch { name: "Jobs".into(), debug }); s.dispatch(Command::RunTests(RunScope::File)); }
    all.only(&s, "Java", "java-debug");
}

#[test]
fn a_javascript_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = js_debug::debug_project(&root);
    std::fs::write(root.join("web/README.md"), "# Web\n").unwrap();
    // The project's own file of another language.
    std::fs::remove_file(root.join("x.rs")).unwrap();
    s.rescan();
    wait(&mut s, "the files", |s| !s.state().found.configurations.is_empty() && !s.state().found.has(&crate::run_config::rust::GROUP));
    let main = root.join("web/main.ts");
    let mut all = Said::project(&mut s, &root.join("web/README.md"), [&main, &root.join("web/src/cart.test.ts")]);
    for name in ["main", "bun"] {
        let adapter = python_debug::debug(&mut s, &root, name);
        all.window(&mut s);
        adapter.event("stopped", json!({"reason": "exception", "threadId": 1}));
        wait(&mut s, "the stop", |s| s.state().debug_headline().is_some_and(|(title, _)| title.starts_with("Paused")));
        all.window(&mut s);
        adapter.exits(1);
        wait(&mut s, "its end", go_debug::over);
        all.window(&mut s);
        python_debug::all_go(&mut s, &root);
    }
    // What is refused: an old Node, no js-debug, no Node, a runner of another's.
    std::fs::write(root.join("broken"), "js-debug needs Node 20 or newer, and this is Node 18.20.8\n").unwrap();
    s.dispatch(Command::Launch { name: "main".into(), debug: true });
    wait(&mut s, "the refusal", |s| said(s).contains("Node 18"));
    js_debug::js_debug_set(&mut s, &root, json!(null));
    s.dispatch(Command::Launch { name: "main".into(), debug: true });
    all.0.push(said(&s).to_owned());
    let none = root.join("none");
    provider_env(&mut s, &root, "typescript-language-server", json!({"PATH": none, "HOME": none}));
    for file in ["web/main.ts", "web/src/cart.test.ts", "jobs/run.test.ts", "lib/sum.test.js", "e2e/shop.spec.ts"] {
        open_go(&mut s, &root.join(file));
        for debug in [true, false] { s.dispatch(Command::LaunchFile { debug }); s.dispatch(Command::RunTests(RunScope::File)); }
    }
    all.only(&s, "JavaScript", "js-debug");
}

#[test]
fn a_rust_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rust_debug::debug_project(&root);
    std::fs::write(root.join("shop/README.md"), "# Shop\n").unwrap();
    let (main, cart) = (root.join("shop/crates/web/src/main.rs"), root.join("shop/crates/store/src/cart.rs"));
    let mut all = Said::project(&mut s, &root.join("shop/README.md"), [&main, &cart]);
    let lldb = Debugpy::serve(&root);
    rust_debug::debug(&mut s, &root);
    all.window(&mut s);
    rust_debug::built(&root, "0");
    wait(&mut s, "the program", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    all.window(&mut s);
    lldb.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "the stop", |s| s.state().debug_headline().is_some_and(|(title, _)| title.starts_with("Paused")));
    all.window(&mut s);
    lldb.exits(1);
    wait(&mut s, "its end", go_debug::over);
    all.window(&mut s);
    python_debug::all_go(&mut s, &root);
    // What is refused: several test programs, a library's file, a file of no package, no LLDB, no Cargo.
    s.dispatch(Command::Launch { name: "all".into(), debug: true });
    all.0.push(said(&s).to_owned());
    std::fs::remove_file(root.join("tools/lldb-dap")).unwrap();
    s.dispatch(Command::Launch { name: "web".into(), debug: true });
    all.0.push(said(&s).to_owned());
    let none = root.join("none");
    provider_env(&mut s, &root, "rust-analyzer", json!({"PATH": none, "HOME": none, "CARGO_HOME": none}));
    for file in [&main, &cart, &root.join("x.rs"), &root.join("shop/crates/store/tests/api.rs")] {
        open_go(&mut s, file);
        for debug in [true, false] { s.dispatch(Command::LaunchFile { debug }); s.dispatch(Command::RunTests(RunScope::File)); all.0.push(said(&s).to_owned()); }
    }
    all.only(&s, "Rust", "LLDB");
}

#[test]
fn a_c_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let files = [("README.md", "# Shop\n"), ("CMakeLists.txt", "project(shop)\nadd_executable(shop src/main.cpp)\nfind_package(GTest REQUIRED)\nadd_executable(cart_test tests/cart_test.cpp)\ntarget_link_libraries(cart_test GTest::gtest_main)\n"),
        ("src/main.cpp", "#include <cstdio>\nint main() {\n    int x = 1;\n    std::printf(\"%d\", x);\n}\n"), ("tests/cart_test.cpp", "#include <gtest/gtest.h>\n\nTEST(Cart, Total) {\n    EXPECT_EQ(1, 1);\n}\n"), ("tool.c", "int main(void) {\n    int x = 1;\n    x++;\n    return x;\n}\n")];
    let mut s = project_with(&root, &files, "README.md");
    let (main, test) = (root.join("src/main.cpp"), root.join("tests/cart_test.cpp"));
    let mut all = Said::project(&mut s, &root.join("README.md"), [&main, &test]);
    // Without any of its tools.
    let none = root.join("none");
    provider_env(&mut s, &root, "cpp", json!({"PATH": none, "HOME": none}));
    for file in [&main, &test, &root.join("tool.c")] {
        open_go(&mut s, file);
        for debug in [true, false] { s.dispatch(Command::LaunchFile { debug }); s.dispatch(Command::RunTests(RunScope::File)); all.0.push(said(&s).to_owned()); }
    }
    all.only(&s, "C, C++", "CMake");
}

#[test]
fn a_blood_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = blood_tests::blood_project(&root);
    // The project's own file of another language.
    std::fs::remove_file(root.join("x.rs")).unwrap();
    s.rescan();
    wait(&mut s, "the files", |s| !s.state().found.configurations.is_empty() && !s.state().found.has(&crate::run_config::rust::GROUP));
    let (main, cart) = (root.join("shop/main.blood"), root.join("shop/src/cart.blood"));
    let mut all = Said::project(&mut s, &root.join("shop/README.md"), [&main, &cart]);
    let lldb = Debugpy::serve(&root);
    blood_tests::debug(&mut s, &root);
    all.window(&mut s);
    std::fs::write(root.join("built"), "0").unwrap();
    wait(&mut s, "the program", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    lldb.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "the stop", |s| s.state().debug_headline().is_some_and(|(title, _)| title.starts_with("Paused")));
    all.window(&mut s);
    lldb.exits(1);
    wait(&mut s, "its end", go_debug::over);
    all.window(&mut s);
    // What is refused: tests, a file without a program, no LLDB, no Blood.
    std::fs::remove_file(root.join("tools/lldb-dap")).unwrap();
    s.dispatch(Command::Launch { name: "shop".into(), debug: true });
    all.0.push(said(&s).to_owned());
    let none = root.join("none");
    for step in 0..2 {
        if step == 1 { provider_env(&mut s, &root, "blood", json!({"PATH": none, "HOME": none})) }
        for file in [&main, &cart] {
            open_go(&mut s, file);
            for debug in [true, false] { s.dispatch(Command::LaunchFile { debug }); s.dispatch(Command::RunTests(RunScope::File)); s.dispatch(Command::DebugTests(RunScope::File)); all.0.push(said(&s).to_owned()); }
        }
    }
    all.only(&s, "Blood", "LLDB");
}

#[test]
fn a_rattle_project_says_nothing_of_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rattle_tests::rattle_project(&root);
    // The project's own file of another language.
    std::fs::remove_file(root.join("x.rs")).unwrap();
    s.rescan();
    wait(&mut s, "the files", |s| !s.state().found.configurations.is_empty() && !s.state().found.has(&crate::run_config::rust::GROUP));
    let mut all = Said::project(&mut s, &root.join("cart/README.md"), [&root.join("cart/src/main.rt"), &root.join("cart/src/total.rt")]);
    for debug in [true, false] { for name in ["Tests", "Cart"] { s.dispatch(Command::Launch { name: name.into(), debug }); wait(&mut s, "its end", |s| !s.state().test_results().running()); all.0.push(said(&s).to_owned()); } }
    all.only(&s, "Rattle", "no debugger can stop in them");
}

/// A Rust workspace and a front end whose `dev` is Vite's.
#[test]
fn a_rust_service_and_its_front_end_side_by_side() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    // Each debugger's stand-in has a folder of its own for what it is asked and says.
    let (node, lldb) = (root.join("tools/web"), root.join("tools/api"));
    for folder in [&node, &lldb] { std::fs::create_dir_all(folder).unwrap() }
    for tool in ["node", "npm"] { python_debug::stands_in(&node, &root.join("tools").join(tool), "--cwd=*|*/lenz-*-debug.*js", "*") }
    python_debug::stands_in(&lldb, &root.join("tools/lldb-dap"), "''", "--comm-file");
    // Its adapter names the launcher by that folder.
    std::fs::create_dir(lldb.join("tools")).unwrap();
    std::os::unix::fs::symlink(root.join("tools/lldb-dap"), lldb.join("tools/lldb-dap")).unwrap();
    rust_debug::stands_for_cargo(&root);
    for (file, text) in [("starts", "shop"), ("built", "0"), ("tools/dapDebugServer.js", "")] { std::fs::write(root.join(file), text).unwrap() }
    let run = "[[configuration]]\nname = \"Api\"\nkind = \"cargo\"\ncwd = \"api\"\npackage = \"shop\"\n
[[configuration]]\nname = \"Web\"\nkind = \"package-script\"\ncwd = \"web\"\nscript = \"dev\"\n
[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Api\", \"Web\"]\n";
    let mut s = project_with(&root, &[("x.rs", "fn x() {}\n"), (".gitignore", "tools\n"), (crate::run_config::FILE, run), ("api/Cargo.toml", "[workspace]\nmembers = [\"shop\"]\n"),
        ("api/shop/Cargo.toml", "[package]\nname = \"shop\"\n"), ("api/shop/src/main.rs", "fn main() {\n    let port = 80;\n    println!(\"{port}\");\n}\n"),
        ("web/package.json", "{\"scripts\": {\"dev\": \"vite\"}}"), ("web/vite.config.ts", "import { defineConfig } from 'vite';\n\nconst port = 5173;\nexport default defineConfig({ server: { port } });\n")], "x.rs");
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    for id in ["rust-analyzer", "typescript-language-server"] { provider_env(&mut s, &root, id, json!({"PATH": path})) }
    provider(&mut s, &root, "typescript-language-server", "debugger", json!(root.join("tools/dapDebugServer.js")));
    wait(&mut s, "the programs", |s| s.state().runs.has("web: dev") && s.state().runs.has("api: shop"));
    let listed: Vec<String> = choices(&mut s, Scope::Configurations).into_iter().map(|r| r.label).collect();
    for name in ["Api", "Web", "Both", "api: shop", "api: cargo test", "web: dev"] { assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}") }
    s.dispatch(Command::CloseSearchEverywhere);
    let (config, main) = (root.join("web/vite.config.ts"), root.join("api/shop/src/main.rs"));
    for (file, line) in [(&config, 2), (&main, 1)] {
        open_go(&mut s, file);
        s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
    }

    // One command starts both, and one stops both.
    s.dispatch(Command::Launch { name: "Both".into(), debug: false });
    wait(&mut s, "both", |s| run_tabs(s).len() == 2);
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2 && !s.terminal_awaiting(t.0)));

    // Debugged, each has its own debugger with its own breakpoints.
    let (js, rust) = (Debugpy::serve(&node), Debugpy::serve(&lldb));
    s.dispatch(Command::Launch { name: "Both".into(), debug: true });
    let titled = |s: &Session, title: &str| s.state().debug_sessions().iter().filter(|r| r.title.starts_with(title)).count();
    wait(&mut s, "both run", |s| titled(s, "Running") == 2);
    js.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    rust.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "both paused", |s| titled(s, "Paused") == 2);
    let sent = |a: &Debugpy| a.asked("setBreakpoints").iter().map(|a| a["source"]["path"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!((sent(&js), sent(&rust)), (vec![config.to_string_lossy().into_owned()], vec![main.to_string_lossy().into_owned()]));

    // The picker shows each where it is, and Stop on the compound ends both.
    for (label, id) in s.state().debug_sessions().into_iter().map(|r| (r.label, r.id)).collect::<Vec<_>>() {
        s.dispatch(Command::Debug(DebugCommand::ShowSession(id)));
        let (file, line) = if label == "Web" { (&config, 3) } else { (&main, 2) };
        wait(&mut s, &label, |s| at(s, file, line));
    }
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2) && s.state().debug_sessions().iter().all(|r| r.running.is_none()));
    js_debug::all_gone(&mut s, &root);
}

/// A Rails backend and a front end whose `dev` is Vite's.
#[test]
fn a_rails_app_and_its_front_end_side_by_side() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    for (file, text) in [("web/package.json", "{\"scripts\": {\"dev\": \"vite\"}}"), ("web/vite.config.ts", "import { defineConfig } from 'vite';\n\nconst port = 5173;\nexport default defineConfig({ server: { port } });\n"), ("dapDebugServer.js", "")] {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), text).unwrap();
    }
    let mut s = run_debug::project_debugging(&root);
    for tool in ["node", "npm"] { python_debug::stands_in(&root, &root.join("bin").join(tool), "--cwd=*|*/lenz-*-debug.*js", "*") }
    js_debug::js_debug_set(&mut s, &root, json!(root.join("dapDebugServer.js")));
    let run = root.join(crate::run_config::FILE);
    let path = format!("env = {{ PATH = \"{}:{}\" }}", root.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    let web = format!("{}\n[[configuration]]\nname = \"Web\"\nkind = \"package-script\"\ncwd = \"web\"\nscript = \"dev\"\n{path}\n\n[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Web\", \"A\"]\n", std::fs::read_to_string(&run).unwrap());
    std::fs::write(&run, web).unwrap();
    s.rescan();
    // The first search can have read the file as it was before.
    wait(&mut s, "the programs", |s| s.state().runs.has("web: dev") && s.state().runs.has("Both"));
    let listed: Vec<String> = choices(&mut s, Scope::Configurations).into_iter().map(|r| r.label).collect();
    for name in ["A", "Web", "Both", "web: dev"] { assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}") }
    s.dispatch(Command::CloseSearchEverywhere);
    let (config, ruby) = (root.join("web/vite.config.ts"), root.join("app/x.rb"));
    for (file, line) in [(&config, 2), (&ruby, 1)] {
        open_go(&mut s, file);
        s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
    }

    // One command starts both, and one stops both.
    s.dispatch(Command::Launch { name: "Both".into(), debug: false });
    wait(&mut s, "both", |s| run_tabs(s).len() == 2);
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2 && !s.terminal_awaiting(t.0)));

    // Debugged, each has its own debugger with its own breakpoints.
    let node = Debugpy::serve(&root);
    s.dispatch(Command::Launch { name: "Both".into(), debug: true });
    let socket = |s: &Session| s.state().terminal().tabs().iter().filter_map(|t| t.program()).find_map(|p| p.args.iter().find_map(|a| a.to_str()?.strip_prefix("--sock-path=").map(PathBuf::from)));
    wait(&mut s, "Ruby's start", |s| socket(s).is_some());
    let rdbg = run_debug::AutoAdapter::serve(socket(&s).unwrap(), ruby.clone(), true);
    let running = |s: &Session| s.state().debug_sessions().iter().filter(|r| r.title.starts_with("Running")).count();
    wait(&mut s, "both run", |s| running(s) == 2);
    node.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "Node's stop", |s| at(s, &config, 3));
    rdbg.stops.send(2).unwrap();
    wait(&mut s, "both paused", |s| s.state().debug_sessions().iter().all(|r| r.title.starts_with("Paused")));
    let sent: Vec<_> = node.asked("setBreakpoints").iter().map(|a| a["source"]["path"].as_str().unwrap().to_owned()).collect();
    assert_eq!(sent, [config.to_string_lossy()], "Ruby's breakpoint is not Node's");

    // The picker shows each where it is, and Stop on the compound ends both.
    let ids: Vec<(String, u64)> = s.state().debug_sessions().into_iter().map(|r| (r.label, r.id)).collect();
    assert_eq!(ids.len(), 2);
    for (label, id) in &ids {
        s.dispatch(Command::Debug(DebugCommand::ShowSession(*id)));
        let (file, line) = if label == "Web" { (&config, 3) } else { (&ruby, 2) };
        wait(&mut s, label, |s| at(s, file, line));
    }
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both debuggers' ends", |s| s.state().debug_sessions().iter().all(|r| r.running.is_none() || r.title.starts_with("Ended")));
    // The stand-in debug gem has let go of its program without ending it: Stop again ends that too.
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2) && s.state().debug_sessions().iter().all(|r| r.running.is_none()));
    wait(&mut s, "the adapter's end", |_| !python_debug::left(&root));
}

#[test]
fn a_spring_app_and_a_go_service_side_by_side() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    go_debug::dlv(&root);
    go_debug::tool(&root.join("tools/go"), "exit 1");
    let run = "[[configuration]]\nname = \"Stock\"\nkind = \"go\"\ncwd = \"stock\"\npackage = \"./cmd/stock\"\n\n[[configuration]]\nname = \"Web\"\nkind = \"maven\"\ncwd = \"api/app\"\ngoals = [\"spring-boot:run\"]\n\n[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Web\", \"Stock\"]\n";
    let app = "package web;\n\n@SpringBootApplication\npublic class Shop {\n    public static void main(String[] args) {\n        SpringApplication.run(Shop.class, args);\n    }\n}\n";
    let (mut s, api, _) = java_debug::debug_project(&root, &[(crate::run_config::FILE, run), ("api/app/pom.xml", "<project><artifactId>spring-boot-starter-web</artifactId></project>"), ("api/app/src/main/java/web/Shop.java", app), ("stock/go.mod", "module example.com/stock\n"), ("stock/cmd/stock/main.go", "package main\n\nfunc main() {\n\tprintln(1)\n}\n")]);
    provider_env(&mut s, &root, "gopls", json!({"PATH": format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default())}));
    wait(&mut s, "the programs", |s| s.state().runs.has("stock"));
    let (page, main) = (root.join("api/app/src/main/java/web/Page.java"), root.join("stock/cmd/stock/main.go"));
    let listed: Vec<String> = choices(&mut s, Scope::Configurations).into_iter().map(|r| r.label).collect();
    for name in ["Stock", "Web", "Both", "stock", "api/app: Spring Boot: Shop"] { assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}") }
    s.dispatch(Command::CloseSearchEverywhere);
    for (file, line) in [(&page, 4), (&main, 3)] {
        open_go(&mut s, file);
        s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
    }

    // One command starts both, and one stops both.
    s.dispatch(Command::Launch { name: "Both".into(), debug: false });
    wait(&mut s, "both", |s| run_tabs(s).len() == 2);
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2 && !s.terminal_awaiting(t.0)));

    // Debugged, each has its own debugger with its own breakpoints.
    s.dispatch(Command::Launch { name: "Both".into(), debug: true });
    assert!(said(&s).starts_with("debugging Web · debugging Stock (Go "), "{}", said(&s));
    let java = api.opens(&root, 0, 40001);
    let socket = |s: &Session| s.state().terminal().tabs().iter().filter_map(|t| t.program()).find_map(|p| p.args.iter().find_map(|a| a.to_str()?.strip_prefix("--listen=unix:").map(PathBuf::from)));
    wait(&mut s, "Delve's start", |s| socket(s).is_some());
    let delve = Delve::at(socket(&s).unwrap());
    java.comes(&mut s);
    let running = |s: &Session| s.state().debug_sessions().iter().filter(|r| r.title.starts_with("Running")).count();
    wait(&mut s, "both run", |s| running(s) == 2);
    java.stops(1, &page, 5);
    wait(&mut s, "Java's stop", |s| at(s, &page, 5));
    delve.says("stopped", json!({"reason": "breakpoint", "threadId": 1, "file": main, "line": 4}));
    wait(&mut s, "both paused", |s| s.state().debug_sessions().iter().all(|r| r.title.starts_with("Paused")));
    let sent: Vec<_> = java.asked("setBreakpoints").iter().map(|a| a["source"]["path"].as_str().unwrap().to_owned()).collect();
    assert_eq!((sent, delve.breakpoint_files(&root)), (vec![page.to_string_lossy().into_owned()], vec!["stock/cmd/stock/main.go".to_owned()]));

    // The picker shows each where it is, and Stop on the compound ends both.
    let ids: Vec<(String, u64)> = s.state().debug_sessions().into_iter().map(|r| (r.label, r.id)).collect();
    assert_eq!(ids.len(), 2);
    for (label, id) in &ids {
        s.dispatch(Command::Debug(DebugCommand::ShowSession(*id)));
        let (file, line) = if label.contains("Stock") { (&main, 4) } else { (&page, 5) };
        wait(&mut s, label, |s| at(s, file, line));
    }
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2) && s.state().debug_sessions().iter().all(|r| r.running.is_none()));
    assert!(!delve.left());
}

#[test]
fn a_django_app_and_a_go_service_side_by_side() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    super::python_tests::venv(&root, "backend/.venv");
    python_debug::stand_in(&root, &root.join("backend/.venv/bin/python"));
    let run = "[[configuration]]\nname = \"Shop\"\nkind = \"go\"\ncwd = \"api\"\npackage = \"./cmd/shop\"\n\n[[configuration]]\nname = \"Web\"\nkind = \"python\"\ncwd = \"backend\"\nscript = \"manage.py\"\nargs = [\"runserver\"]\n\n[[configuration]]\nname = \"Both\"\nkind = \"compound\"\nconfigurations = [\"Web\", \"Shop\"]\n";
    let mut s = go_debug::debug_project(&root, &[(crate::run_config::FILE, run), (".gitignore", ".venv\n"), ("backend/manage.py", "import django\n"), ("backend/shop/views.py", "def home(request):\n    word = 1\n    return word\n")]);
    let (views, main) = (root.join("backend/shop/views.py"), root.join("api/cmd/shop/main.go"));
    let listed: Vec<String> = choices(&mut s, Scope::Configurations).into_iter().map(|r| r.label).collect();
    for name in ["Shop", "Web", "Both", "api: shop", "backend: Django server"] { assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}") }
    s.dispatch(Command::CloseSearchEverywhere);
    for (file, line) in [(&views, 1), (&main, 3)] {
        open_go(&mut s, file);
        s.dispatch(Command::ToggleBreakpoint { line: Some(line) });
    }

    // One command starts both, and one stops both.
    s.dispatch(Command::Launch { name: "Both".into(), debug: false });
    wait(&mut s, "both", |s| run_tabs(s).len() == 2);
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2 && !s.terminal_awaiting(t.0)));

    // Debugged, each has its own debugger with its own breakpoints.
    let debugpy = Debugpy::serve(&root);
    s.dispatch(Command::Launch { name: "Both".into(), debug: true });
    assert!(said(&s).starts_with("debugging Web (Python: backend/.venv/bin/python) · debugging Shop (Go "), "{}", said(&s));
    let socket = |s: &Session| s.state().terminal().tabs().iter().filter_map(|t| t.program()).find_map(|p| p.args.iter().find_map(|a| a.to_str()?.strip_prefix("--listen=unix:").map(PathBuf::from)));
    wait(&mut s, "Delve's start", |s| socket(s).is_some());
    let delve = Delve::at(socket(&s).unwrap());
    let running = |s: &Session| s.state().debug_sessions().iter().filter(|r| r.title.starts_with("Running")).count();
    wait(&mut s, "both run", |s| running(s) == 2);
    debugpy.event("stopped", json!({"reason": "breakpoint", "threadId": 1}));
    wait(&mut s, "Python's stop", |s| at(s, &views, 2));
    delve.says("stopped", json!({"reason": "breakpoint", "threadId": 1, "file": main, "line": 4}));
    wait(&mut s, "both paused", |s| s.state().debug_sessions().iter().all(|r| r.title.starts_with("Paused")));
    let python: Vec<_> = debugpy.asked("setBreakpoints").iter().map(|a| a["source"]["path"].as_str().unwrap().to_owned()).collect();
    assert_eq!((python, delve.breakpoint_files(&root)), (vec![views.to_string_lossy().into_owned()], vec!["api/cmd/shop/main.go".to_owned()]));

    // The picker shows each where it is, and Stop on the compound ends both.
    let ids: Vec<(String, u64)> = s.state().debug_sessions().into_iter().map(|r| (r.label, r.id)).collect();
    assert_eq!(ids.len(), 2);
    for (label, id) in &ids {
        s.dispatch(Command::Debug(DebugCommand::ShowSession(*id)));
        let (file, line) = if label.contains("Shop") { (&main, 4) } else { (&views, 2) };
        wait(&mut s, label, |s| at(s, file, line));
    }
    s.dispatch(Command::StopLaunch(On::Chosen));
    wait(&mut s, "both ends", |s| run_tabs(s).iter().all(|t| !t.2) && s.state().debug_sessions().iter().all(|r| r.running.is_none()));
    assert!(!delve.left());
    wait(&mut s, "the adapter's end", |_| !python_debug::left(&root));
}
